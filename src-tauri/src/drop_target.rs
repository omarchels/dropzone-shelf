use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::Utc;
use image::ImageFormat;
use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;
use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::{BOOL, HGLOBAL, HWND, LPARAM, LRESULT, POINTL, WPARAM};
use windows::Win32::System::Com::{
    CoTaskMemFree, IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
    RevokeDragDrop, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    DefSubclassProc, DragAcceptFiles, DragFinish, DragQueryFileW, IShellItemArray, IsUserAnAdmin,
    SHCreateShellItemArrayFromDataObject, SetWindowSubclass, HDROP, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, EnumChildWindows, GetWindowThreadProcessId, IsWindow,
    MSGFLT_ALLOW, WM_DROPFILES,
};

use crate::error::{AppError, AppResult};
use crate::state::{
    emit_add_paths_feedback, emit_drag_hover, emit_shelf_updated, emit_toast, AppState,
    MAX_SHELF_ITEMS,
};
use crate::thumbnails;
use crate::window_manager;

const CF_DIB_ID: u16 = 8;
const CF_UNICODETEXT_ID: u16 = 13;
const CF_HDROP_ID: u16 = 15;
const WM_COPYGLOBALDATA_ID: u32 = 0x0049;
const WM_COPYDATA_ID: u32 = 0x004A;
const DROPFILES_SUBCLASS_ID: usize = 0x445A_5348; // "DZSH"
const DROP_DEDUP_WINDOW: Duration = Duration::from_millis(250);

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static IS_ELEVATED: OnceLock<bool> = OnceLock::new();
static LAST_DROP: OnceLock<Mutex<Option<(Instant, Vec<PathBuf>)>>> = OnceLock::new();

thread_local! {
    static PINNED_TARGETS: RefCell<HashMap<isize, IDropTarget>> = RefCell::new(HashMap::new());
    static SUBCLASSED_HWNDS: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
}

struct StgMediumGuard(STGMEDIUM);

impl Drop for StgMediumGuard {
    fn drop(&mut self) {
        unsafe {
            ReleaseStgMedium(&mut self.0);
        }
    }
}

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub fn is_process_elevated() -> bool {
    *IS_ELEVATED.get_or_init(|| unsafe { IsUserAnAdmin().as_bool() })
}

fn canonicalize_drop_key(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut normalized: Vec<PathBuf> = paths
        .iter()
        .map(|p| fs::canonicalize(p).unwrap_or_else(|_| p.clone()))
        .collect();
    normalized.sort();
    normalized
}

fn is_duplicate_drop_batch(
    last: &mut Option<(Instant, Vec<PathBuf>)>,
    canonical_paths: &[PathBuf],
    now: Instant,
) -> bool {
    if let Some((prev_time, prev_paths)) = last.as_ref() {
        if now.duration_since(*prev_time) <= DROP_DEDUP_WINDOW && prev_paths == canonical_paths {
            return true;
        }
    }
    *last = Some((now, canonical_paths.to_vec()));
    false
}

pub fn ingest_dropped_paths(app: &AppHandle, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }

    let state = app.state::<AppState>();
    if state.outbound_drag_active.load(Ordering::Relaxed) {
        return;
    }

    let key = canonicalize_drop_key(&paths);
    let now = Instant::now();
    let dedup = LAST_DROP.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = dedup.lock() {
        if is_duplicate_drop_batch(&mut guard, &key, now) {
            return;
        }
    }

    let outcome = state.add_paths_items_checked(paths, false);
    thumbnails::spawn_thumbnails_for_items(app, &outcome.added);
    emit_shelf_updated(app, &state.get_items());
    emit_add_paths_feedback(app, &outcome);
}

#[implement(IDropTarget)]
struct ShelfDropTarget {
    app: AppHandle,
    html_format_id: u16,
    url_format_id: u16,
}

impl ShelfDropTarget {
    fn new(app: AppHandle) -> Self {
        Self {
            app,
            html_format_id: register_format("HTML Format"),
            url_format_id: register_format("UniformResourceLocatorW"),
        }
    }

    fn supports_data(&self, data_obj: Option<&IDataObject>) -> bool {
        let Some(obj) = data_obj else {
            return false;
        };
        let state = self.app.state::<AppState>();
        if state.outbound_drag_active.load(Ordering::Relaxed) {
            return false;
        }
        has_format(obj, CF_HDROP_ID)
            || has_shell_item_array(obj)
            || has_format(obj, self.html_format_id)
            || has_format(obj, self.url_format_id)
            || has_format(obj, CF_DIB_ID)
            || has_format(obj, CF_UNICODETEXT_ID)
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for ShelfDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let accepted = self.supports_data(pdataobj);
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if accepted {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
        if accepted {
            emit_drag_hover(&self.app, true);
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let state = self.app.state::<AppState>();
        let blocked = state.outbound_drag_active.load(Ordering::Relaxed);
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if blocked {
                    DROPEFFECT_NONE
                } else {
                    DROPEFFECT_COPY
                };
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        emit_drag_hover(&self.app, false);
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        emit_drag_hover(&self.app, false);

        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = DROPEFFECT_NONE;
            }
        }

        let Some(data_obj) = pdataobj else {
            return Ok(());
        };

        let state = self.app.state::<AppState>();
        if state.outbound_drag_active.load(Ordering::Relaxed) {
            return Ok(());
        }

        // 1. Files & directories from Windows Explorer (CF_HDROP or IShellItemArray)
        let paths = read_hdrop_paths(data_obj).unwrap_or_default();
        let paths = if paths.is_empty() {
            read_shell_item_paths(data_obj)
        } else {
            paths
        };

        if !paths.is_empty() {
            ingest_dropped_paths(&self.app, paths);
            if !pdweffect.is_null() {
                unsafe {
                    *pdweffect = DROPEFFECT_COPY;
                }
            }
            return Ok(());
        }

        // 2. Images from browser (HTML <img src>, data:image, CF_DIB, direct image URL)
        if handle_browser_image_drop(
            &self.app,
            data_obj,
            self.html_format_id,
            self.url_format_id,
        ) {
            if !pdweffect.is_null() {
                unsafe {
                    *pdweffect = DROPEFFECT_COPY;
                }
            }
            return Ok(());
        }

        // 3. Text snippets (CF_UNICODETEXT)
        if let Some(text) = read_unicode_text(data_obj, CF_UNICODETEXT_ID) {
            if state.add_text_snippet_item(text).is_some() {
                emit_shelf_updated(&self.app, &state.get_items());
                emit_toast(&self.app, "info", "Текстовый сниппет добавлен");
                if !pdweffect.is_null() {
                    unsafe {
                        *pdweffect = DROPEFFECT_COPY;
                    }
                }
                return Ok(());
            }
        }

        Ok(())
    }
}

pub fn sync_window_drop_targets(window: &WebviewWindow, force_rebind: bool) {
    let app = window.app_handle().clone();
    let _ = APP_HANDLE.set(app.clone());

    let Some(main_hwnd) = window_manager::get_hwnd(window) else {
        return;
    };

    let same_process_hwnds = collect_same_process_hwnds(main_hwnd);
    prune_dead_hwnds();

    if is_process_elevated() {
        // Under Administrator elevation, Windows UIPI blocks OLE DoDragDrop from Medium-integrity
        // Explorer. Revoke all OLE drop targets so Explorer falls back to WM_DROPFILES.
        for hwnd in same_process_hwnds {
            unsafe {
                let _ = RevokeDragDrop(hwnd);
            }
            install_wm_dropfiles_hook(hwnd);
        }
        PINNED_TARGETS.with(|map| map.borrow_mut().clear());
        return;
    }

    unsafe {
        let _ = OleInitialize(None);
    }

    PINNED_TARGETS.with(|map| {
        let mut pinned = map.borrow_mut();
        for hwnd in same_process_hwnds {
            let key = hwnd.0 as isize;
            if force_rebind || !pinned.contains_key(&key) {
                let target: IDropTarget = ShelfDropTarget::new(app.clone()).into();
                unsafe {
                    let _ = RevokeDragDrop(hwnd);
                    if RegisterDragDrop(hwnd, &target).is_ok() {
                        pinned.insert(key, target);
                    }
                }
            }
            install_wm_dropfiles_hook(hwnd);
        }
    });
}

fn collect_same_process_hwnds(main_hwnd: HWND) -> Vec<HWND> {
    let mut main_pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(main_hwnd, Some(&mut main_pid));
    }

    let mut all_hwnds = vec![main_hwnd];
    unsafe {
        let ptr = &mut all_hwnds as *mut Vec<HWND>;
        let _ = EnumChildWindows(main_hwnd, Some(collect_child_hwnd), LPARAM(ptr as isize));
    }

    all_hwnds
        .into_iter()
        .filter(|&h| unsafe {
            if !IsWindow(h).as_bool() {
                return false;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            pid == main_pid
        })
        .collect()
}

fn prune_dead_hwnds() {
    PINNED_TARGETS.with(|map| {
        map.borrow_mut()
            .retain(|&raw, _| unsafe { IsWindow(HWND(raw as *mut core::ffi::c_void)).as_bool() });
    });
    SUBCLASSED_HWNDS.with(|set| {
        set.borrow_mut()
            .retain(|&raw| unsafe { IsWindow(HWND(raw as *mut core::ffi::c_void)).as_bool() });
    });
}

fn install_wm_dropfiles_hook(hwnd: HWND) {
    let key = hwnd.0 as isize;
    let should_install = SUBCLASSED_HWNDS.with(|set| set.borrow_mut().insert(key));
    if !should_install {
        return;
    }

    unsafe {
        let _ = ChangeWindowMessageFilterEx(hwnd, WM_DROPFILES, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYGLOBALDATA_ID, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA_ID, MSGFLT_ALLOW, None);
        DragAcceptFiles(hwnd, BOOL(1));
        let _ = SetWindowSubclass(
            hwnd,
            Some(dropfiles_subclass_proc),
            DROPFILES_SUBCLASS_ID,
            0,
        );
    }
}

unsafe extern "system" fn dropfiles_subclass_proc(
    hwnd: HWND,
    umsg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uidsubclass: usize,
    _dwrefdata: usize,
) -> LRESULT {
    if umsg == WM_DROPFILES {
        let hdrop = HDROP(wparam.0 as *mut core::ffi::c_void);
        let paths = extract_hdrop_paths(hdrop);
        DragFinish(hdrop);
        if let Some(app) = APP_HANDLE.get() {
            ingest_dropped_paths(app, paths);
        }
        return LRESULT(0);
    }

    DefSubclassProc(hwnd, umsg, wparam, lparam)
}

unsafe extern "system" fn collect_child_hwnd(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let vec_ptr = lparam.0 as *mut Vec<HWND>;
    if !vec_ptr.is_null() {
        (*vec_ptr).push(hwnd);
    }
    BOOL(1)
}

fn register_format(name: &str) -> u16 {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) as u16 }
}

fn make_formatetc(cf: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn has_format(data_obj: &IDataObject, cf: u16) -> bool {
    if cf == 0 {
        return false;
    }
    let fmt = make_formatetc(cf);
    unsafe { data_obj.QueryGetData(&fmt).is_ok() }
}

fn has_shell_item_array(data_obj: &IDataObject) -> bool {
    unsafe { SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(data_obj).is_ok() }
}

fn read_shell_item_paths(data_obj: &IDataObject) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    unsafe {
        let Ok(items) = SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(data_obj) else {
            return paths;
        };
        let count = items.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(item) = items.GetItemAt(i) else {
                continue;
            };
            let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH) else {
                continue;
            };
            if let Ok(path_str) = pwstr.to_string() {
                if !path_str.is_empty() {
                    paths.push(PathBuf::from(path_str));
                }
            }
            CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
        }
    }
    paths
}

fn read_hglobal_bytes(data_obj: &IDataObject, cf: u16) -> Option<Vec<u8>> {
    if cf == 0 {
        return None;
    }
    let fmt = make_formatetc(cf);
    let medium = unsafe { data_obj.GetData(&fmt).ok()? };
    let guard = StgMediumGuard(medium);

    if guard.0.tymed != TYMED_HGLOBAL.0 as u32 {
        return None;
    }
    let hglobal = unsafe { guard.0.u.hGlobal };
    copy_hglobal_bytes(hglobal)
}

fn copy_hglobal_bytes(hglobal: HGLOBAL) -> Option<Vec<u8>> {
    if hglobal.is_invalid() {
        return None;
    }
    unsafe {
        let size = GlobalSize(hglobal);
        if size == 0 {
            return None;
        }
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return None;
        }
        let slice = std::slice::from_raw_parts(ptr as *const u8, size);
        let bytes = slice.to_vec();
        let _ = GlobalUnlock(hglobal);
        Some(bytes)
    }
}

fn read_hdrop_paths(data_obj: &IDataObject) -> Option<Vec<PathBuf>> {
    let fmt = make_formatetc(CF_HDROP_ID);
    let medium = unsafe { data_obj.GetData(&fmt).ok()? };
    let guard = StgMediumGuard(medium);
    if guard.0.tymed != TYMED_HGLOBAL.0 as u32 {
        return None;
    }
    let hdrop = unsafe { HDROP(guard.0.u.hGlobal.0) };
    Some(extract_hdrop_paths(hdrop))
}

fn extract_hdrop_paths(hdrop: HDROP) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    unsafe {
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let written = DragQueryFileW(hdrop, i, Some(&mut buf));
            if written > 0 {
                let s = String::from_utf16_lossy(&buf[..written as usize]);
                if !s.is_empty() {
                    paths.push(PathBuf::from(s));
                }
            }
        }
    }
    paths
}

fn read_unicode_text(data_obj: &IDataObject, cf: u16) -> Option<String> {
    let bytes = read_hglobal_bytes(data_obj, cf)?;
    decode_utf16_bytes(&bytes)
}

fn decode_utf16_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 2 {
        return None;
    }
    let u16_len = bytes.len() / 2;
    let mut units = Vec::with_capacity(u16_len);
    for chunk in bytes.chunks_exact(2) {
        let unit = u16::from_le_bytes([chunk[0], chunk[1]]);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    let text = String::from_utf16_lossy(&units).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn handle_browser_image_drop(
    app: &AppHandle,
    data_obj: &IDataObject,
    html_cf: u16,
    url_cf: u16,
) -> bool {
    // A. HTML Format containing <img src="...">
    if let Some(html_bytes) = read_hglobal_bytes(data_obj, html_cf) {
        let html = String::from_utf8_lossy(&html_bytes);
        if let Some(src) = extract_img_src_from_html(&html) {
            if src.starts_with("data:image/") {
                if save_data_uri_image(app, &src) {
                    return true;
                }
            } else if src.starts_with("http://") || src.starts_with("https://") {
                spawn_download_web_image(app.clone(), src);
                return true;
            }
        }
    }

    // B. Raw DIB bitmap
    if let Some(dib_bytes) = read_hglobal_bytes(data_obj, CF_DIB_ID) {
        if save_dib_image(app, &dib_bytes, "web_image") {
            return true;
        }
    }

    // C. Direct image URL via UniformResourceLocatorW or CF_UNICODETEXT
    if let Some(url) = read_unicode_text(data_obj, url_cf)
        .or_else(|| read_unicode_text(data_obj, CF_UNICODETEXT_ID))
    {
        if is_likely_image_url(&url) {
            spawn_download_web_image(app.clone(), url);
            return true;
        }
    }

    false
}

fn extract_img_src_from_html(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0usize;

    while let Some(rel_idx) = lower[search_from..].find("<img") {
        let img_start = search_from + rel_idx;
        let tag_end = lower[img_start..].find('>')?;
        let tag_orig = &html[img_start..img_start + tag_end + 1];
        let tag_lower = &lower[img_start..img_start + tag_end + 1];

        if let Some(src_attr_pos) = find_attr_value(tag_orig, tag_lower, "src") {
            let cleaned = src_attr_pos.replace("&amp;", "&").trim().to_string();
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
        search_from = img_start + tag_end + 1;
    }
    None
}

fn find_attr_value(orig: &str, lower: &str, attr: &str) -> Option<String> {
    let pattern = format!("{}=", attr);
    let mut pos = 0;
    while let Some(idx) = lower[pos..].find(&pattern) {
        let abs = pos + idx;
        let prev_ok = abs == 0
            || orig[..abs]
                .chars()
                .last()
                .map(|c| c.is_whitespace())
                .unwrap_or(true);
        if prev_ok {
            let after_eq = orig[abs + pattern.len()..].trim_start();
            if let Some(rest) = after_eq.strip_prefix('"') {
                if let Some(end) = rest.find('"') {
                    return Some(rest[..end].to_string());
                }
            } else if let Some(rest) = after_eq.strip_prefix('\'') {
                if let Some(end) = rest.find('\'') {
                    return Some(rest[..end].to_string());
                }
            }
        }
        pos = abs + pattern.len();
    }
    None
}

fn is_likely_image_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    let without_query = lower.split(['?', '#']).next().unwrap_or(&lower);
    matches!(
        without_query.rsplit('.').next(),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp")
    )
}

fn save_data_uri_image(app: &AppHandle, data_uri: &str) -> bool {
    let Some((header, b64_data)) = data_uri.split_once(',') else {
        return false;
    };
    if !header.contains(";base64") {
        return false;
    }
    let ext = if header.contains("image/png") {
        "png"
    } else if header.contains("image/webp") {
        "webp"
    } else if header.contains("image/gif") {
        "gif"
    } else {
        "jpg"
    };

    let Ok(bytes) = BASE64.decode(b64_data.trim()) else {
        return false;
    };

    let state = app.state::<AppState>();
    let Ok(dir) = state.ensure_temp_subdir("web-images") else {
        return false;
    };
    let filename = format!(
        "img_{}_{}.{}",
        Utc::now().format("%H%M%S"),
        &Uuid::new_v4().to_string()[..6],
        ext
    );
    let path = dir.join(filename);
    if fs::write(&path, bytes).is_err() {
        return false;
    }

    let added = state.add_paths_items(vec![path], true);
    thumbnails::spawn_thumbnails_for_items(app, &added);
    emit_shelf_updated(app, &state.get_items());
    emit_toast(app, "success", "Изображение добавлено на полку");
    true
}

fn save_dib_image(app: &AppHandle, dib_bytes: &[u8], prefix: &str) -> bool {
    let Some(bmp_bytes) = dib_to_bmp_bytes(dib_bytes) else {
        return false;
    };
    let Ok(img) = image::load_from_memory_with_format(&bmp_bytes, ImageFormat::Bmp) else {
        return false;
    };

    let state = app.state::<AppState>();
    let Ok(dir) = state.ensure_temp_subdir("web-images") else {
        return false;
    };
    let filename = format!(
        "{}_{}_{}.png",
        prefix,
        Utc::now().format("%Y%m%d_%H%M%S"),
        &Uuid::new_v4().to_string()[..6]
    );
    let path = dir.join(filename);
    if img.save_with_format(&path, ImageFormat::Png).is_err() {
        return false;
    }

    let added = state.add_paths_items(vec![path], true);
    thumbnails::spawn_thumbnails_for_items(app, &added);
    emit_shelf_updated(app, &state.get_items());
    emit_toast(app, "success", "Изображение сохранено на полку");
    true
}

fn dib_to_bmp_bytes(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let bi_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    if bi_size < 40 || (bi_size as usize) > dib.len() {
        return None;
    }
    let bi_bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let bi_compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let bi_clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);

    let palette_entries = if bi_clr_used > 0 {
        bi_clr_used
    } else if bi_bit_count <= 8 {
        1u32 << bi_bit_count
    } else {
        0
    };
    let masks_bytes = if bi_size == 40 && bi_compression == 3 {
        12u32
    } else {
        0
    };

    let pixel_offset = 14u32
        .checked_add(bi_size)?
        .checked_add(masks_bytes)?
        .checked_add(palette_entries.saturating_mul(4))?;
    let total_size = 14u32.checked_add(dib.len() as u32)?;

    let mut bmp = Vec::with_capacity(total_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&total_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

const MAX_WEB_IMAGE_BYTES: usize = 50 * 1024 * 1024;

fn is_disallowed_ssrf_url(parsed: &reqwest::Url) -> bool {
    if !matches!(parsed.scheme(), "http" | "https") {
        return true;
    }
    let Some(host) = parsed.host_str() else {
        return true;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_link_local() || v4.is_unspecified()
            }
            std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
    }
    false
}

fn spawn_download_web_image(app: AppHandle, url: String) {
    tauri::async_runtime::spawn(async move {
        let Ok(parsed) = reqwest::Url::parse(&url) else {
            return;
        };
        if is_disallowed_ssrf_url(&parsed) {
            emit_toast(&app, "error", "Локальные сетевые адреса запрещены");
            return;
        }

        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            if is_disallowed_ssrf_url(attempt.url()) {
                return attempt.error("blocked redirect to local address");
            }
            attempt.follow()
        });

        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(redirect_policy)
            .user_agent("DropZoneShelf/0.1")
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };

        let Ok(mut resp) = client.get(parsed).send().await else {
            emit_toast(&app, "error", "Не удалось скачать изображение из браузера");
            return;
        };

        if !resp.status().is_success() {
            emit_toast(&app, "error", "Сайт запретил скачивание изображения");
            return;
        }

        if let Some(len) = resp.content_length() {
            if len == 0 || len > MAX_WEB_IMAGE_BYTES as u64 {
                emit_toast(&app, "error", "Изображение пустое или превышает 50 МБ");
                return;
            }
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        let ext = ext_from_content_type(&content_type).or_else(|| ext_from_url(&url));
        let Some(ext) = ext else {
            let state = app.state::<AppState>();
            if state.add_text_snippet_item(url).is_some() {
                emit_shelf_updated(&app, &state.get_items());
                emit_toast(&app, "info", "Ссылка добавлена как сниппет");
            }
            return;
        };

        let mut bytes = Vec::new();
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if bytes.len().saturating_add(chunk.len()) > MAX_WEB_IMAGE_BYTES {
                        emit_toast(&app, "error", "Изображение превышает лимит 50 МБ");
                        return;
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(_) => {
                    emit_toast(&app, "error", "Ошибка чтения изображения");
                    return;
                }
            }
        }

        if bytes.is_empty() {
            emit_toast(&app, "error", "Изображение пустое");
            return;
        }

        let state = app.state::<AppState>();
        let Ok(dir) = state.ensure_temp_subdir("web-images") else {
            return;
        };

        let base_name = url
            .split(['?', '#'])
            .next()
            .and_then(|s| s.rsplit('/').next())
            .and_then(|s| s.rsplit_once('.').map(|(stem, _)| stem).or(Some(s)))
            .map(sanitize_stem)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "web_image".to_string());

        let filename = format!(
            "{}_{}.{}",
            base_name,
            &Uuid::new_v4().to_string()[..6],
            ext
        );
        let path = dir.join(filename);
        if fs::write(&path, &bytes).is_err() {
            return;
        }

        let added = state.add_paths_items(vec![path], true);
        thumbnails::spawn_thumbnails_for_items(&app, &added);
        emit_shelf_updated(&app, &state.get_items());
        emit_toast(&app, "success", "Картинка из браузера добавлена");
    });
}

fn ext_from_content_type(ct: &str) -> Option<&'static str> {
    if ct.contains("image/png") {
        Some("png")
    } else if ct.contains("image/jpeg") || ct.contains("image/jpg") {
        Some("jpg")
    } else if ct.contains("image/webp") {
        Some("webp")
    } else if ct.contains("image/gif") {
        Some("gif")
    } else if ct.contains("image/bmp") {
        Some("bmp")
    } else {
        None
    }
}

fn ext_from_url(url: &str) -> Option<&'static str> {
    let clean = url.split(['?', '#']).next()?.to_ascii_lowercase();
    match clean.rsplit('.').next() {
        Some("png") => Some("png"),
        Some("jpg" | "jpeg") => Some("jpg"),
        Some("webp") => Some("webp"),
        Some("gif") => Some("gif"),
        Some("bmp") => Some("bmp"),
        _ => None,
    }
}

fn sanitize_stem(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(36)
        .collect()
}

pub fn paste_from_clipboard(app: &AppHandle) -> AppResult<Vec<crate::state::ShelfItem>> {
    unsafe {
        if OpenClipboard(HWND(std::ptr::null_mut())).is_err() {
            return Err(AppError::Windows("Не удалось открыть буфер обмена".into()));
        }
        let _guard = ClipboardGuard;

        let state = app.state::<AppState>();

        if let Ok(handle) = GetClipboardData(CF_HDROP_ID as u32) {
            if !handle.is_invalid() {
                let hdrop = HDROP(handle.0);
                let paths = extract_hdrop_paths(hdrop);
                if !paths.is_empty() {
                    let outcome = state.add_paths_items_checked(paths, false);
                    thumbnails::spawn_thumbnails_for_items(app, &outcome.added);
                    let items = state.get_items();
                    emit_shelf_updated(app, &items);
                    emit_add_paths_feedback(app, &outcome);
                    return Ok(items);
                }
            }
        }

        if let Ok(handle) = GetClipboardData(CF_DIB_ID as u32) {
            if !handle.is_invalid() {
                if let Some(dib_bytes) = copy_hglobal_bytes(HGLOBAL(handle.0)) {
                    if save_dib_image(app, &dib_bytes, "clipboard") {
                        return Ok(state.get_items());
                    }
                }
            }
        }

        if let Ok(handle) = GetClipboardData(CF_UNICODETEXT_ID as u32) {
            if !handle.is_invalid() {
                if let Some(bytes) = copy_hglobal_bytes(HGLOBAL(handle.0)) {
                    if let Some(text) = decode_utf16_bytes(&bytes) {
                        if state.add_text_snippet_item(text).is_some() {
                            let items = state.get_items();
                            emit_shelf_updated(app, &items);
                            emit_toast(app, "info", "Текст из буфера добавлен");
                            return Ok(items);
                        }
                        let items = state.get_items();
                        if items.len() >= MAX_SHELF_ITEMS {
                            emit_toast(app, "info", "Максимум 50 элементов на полке");
                            return Ok(items);
                        }
                    }
                }
            }
        }
    }

    emit_toast(app, "info", "В буфере обмена нет файлов, картинок или текста");
    Ok(app.state::<AppState>().get_items())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_img_src_and_image_url() {
        let html = "<!--StartFragment--><img alt=\"x\" src=\"https://example.com/a.png?w=10&amp;h=20\" /><!--EndFragment-->";
        assert_eq!(
            extract_img_src_from_html(html).as_deref(),
            Some("https://example.com/a.png?w=10&h=20")
        );
        assert!(is_likely_image_url("https://example.com/photo.webp?size=lg"));
        assert!(!is_likely_image_url("https://example.com/page.html"));
        assert!(!is_likely_image_url("file:///C:/Windows/win.ini"));
    }

    #[test]
    fn test_ssrf_url_blocking() {
        let blocked = [
            "http://localhost/img.png",
            "http://127.0.0.1/img.png",
            "http://[::1]/img.png",
            "http://169.254.169.254/latest/meta-data/",
            "http://0.0.0.0/img.png",
            "file:///C:/secret.png",
        ];
        for raw in blocked {
            let parsed = reqwest::Url::parse(raw).unwrap();
            assert!(is_disallowed_ssrf_url(&parsed), "must block {raw}");
        }
        let ok = reqwest::Url::parse("https://cdn.example.com/pic.jpg").unwrap();
        assert!(!is_disallowed_ssrf_url(&ok));
    }

    #[test]
    fn test_drop_batch_dedup_window() {
        let mut last = None;
        let t0 = Instant::now();
        let batch = vec![PathBuf::from("C:/a.txt"), PathBuf::from("C:/b.txt")];

        assert!(!is_duplicate_drop_batch(&mut last, &batch, t0));
        assert!(is_duplicate_drop_batch(
            &mut last,
            &batch,
            t0 + Duration::from_millis(100)
        ));
        assert!(!is_duplicate_drop_batch(
            &mut last,
            &batch,
            t0 + Duration::from_millis(400)
        ));
    }
}
