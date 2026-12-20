use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize};
use std::sync::{Arc, Mutex, RwLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;
use uuid::Uuid;

pub const MAX_SHELF_ITEMS: usize = 50;

#[derive(Debug, Default)]
pub struct AddPathsOutcome {
    pub added: Vec<ShelfItem>,
    pub skipped_duplicates: usize,
    pub skipped_limit: usize,
    pub skipped_temp_root: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ShelfItemKind {
    File,
    Directory,
    Image,
    Pdf,
    Archive,
    TextSnippet,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfItem {
    pub id: String,
    pub name: String,
    pub path: Option<PathBuf>,
    pub is_temp: bool,
    pub kind: ShelfItemKind,
    pub size_bytes: u64,
    pub extension: Option<String>,
    pub mime_type: String,
    pub thumbnail_data_url: Option<String>,
    pub text_preview: Option<String>,
    pub full_text: Option<String>,
    pub added_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DragHoverPayload {
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToastPayload {
    pub kind: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDropInfo {
    pub running: bool,
    pub url: Option<String>,
    pub qr_svg: Option<String>,
    pub expires_at: Option<i64>,
    pub uploaded_count: usize,
    pub https_enabled: bool,
    pub pin_enabled: bool,
    pub burn_after_download: bool,
    pub device_locked: bool,
}

impl LocalDropInfo {
    pub fn stopped() -> Self {
        Self {
            running: false,
            url: None,
            qr_svg: None,
            expires_at: None,
            uploaded_count: 0,
            https_enabled: false,
            pin_enabled: false,
            burn_after_download: false,
            device_locked: false,
        }
    }
}

pub struct LocalDropRuntime {
    pub session_id: u64,
    pub url: String,
    pub qr_svg: String,
    pub expires_at: Arc<AtomicI64>,
    pub uploaded_count: Arc<AtomicUsize>,
    pub https_enabled: bool,
    pub pin_enabled: bool,
    pub burn_after_download: bool,
    pub device_locked: Arc<AtomicBool>,
    pub shutdown_tx: Option<oneshot::Sender<()>>,
}

impl LocalDropRuntime {
    pub fn snapshot(&self) -> LocalDropInfo {
        LocalDropInfo {
            running: true,
            url: Some(self.url.clone()),
            qr_svg: Some(self.qr_svg.clone()),
            expires_at: Some(self.expires_at.load(std::sync::atomic::Ordering::Relaxed)),
            uploaded_count: self
                .uploaded_count
                .load(std::sync::atomic::Ordering::Relaxed),
            https_enabled: self.https_enabled,
            pin_enabled: self.pin_enabled,
            burn_after_download: self.burn_after_download,
            device_locked: self
                .device_locked
                .load(std::sync::atomic::Ordering::Relaxed),
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub items: Arc<RwLock<Vec<ShelfItem>>>,
    pub pinned: Arc<AtomicBool>,
    pub opened_by_edge: Arc<AtomicBool>,
    pub auto_hide_paused: Arc<AtomicBool>,
    pub outbound_drag_active: Arc<AtomicBool>,
    pub shelf_visible: Arc<AtomicBool>,
    pub warming_up: Arc<AtomicBool>,
    pub last_hotkey_ms: Arc<AtomicI64>,
    pub local_drop: Arc<Mutex<Option<LocalDropRuntime>>>,
    pub temp_dir: PathBuf,
}

impl AppState {
    pub fn new() -> Self {
        let temp_dir = std::env::temp_dir().join("DropZoneShelf");
        Self::with_temp_dir(temp_dir)
    }

    pub fn with_temp_dir(temp_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&temp_dir);
        let canonical_temp = fs::canonicalize(&temp_dir).unwrap_or(temp_dir);
        Self {
            items: Arc::new(RwLock::new(Vec::new())),
            pinned: Arc::new(AtomicBool::new(false)),
            opened_by_edge: Arc::new(AtomicBool::new(false)),
            auto_hide_paused: Arc::new(AtomicBool::new(false)),
            outbound_drag_active: Arc::new(AtomicBool::new(false)),
            shelf_visible: Arc::new(AtomicBool::new(false)),
            warming_up: Arc::new(AtomicBool::new(true)),
            last_hotkey_ms: Arc::new(AtomicI64::new(0)),
            local_drop: Arc::new(Mutex::new(None)),
            temp_dir: canonical_temp,
        }
    }

    pub fn ensure_temp_subdir(&self, subdir: &str) -> std::io::Result<PathBuf> {
        let dir = self.temp_dir.join(subdir);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    pub fn get_items(&self) -> Vec<ShelfItem> {
        self.items
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn is_safe_temp_path(&self, path: &Path) -> bool {
        let Ok(base) = fs::canonicalize(&self.temp_dir) else {
            return false;
        };

        let normalized = if path.exists() {
            match fs::canonicalize(path) {
                Ok(p) => p,
                Err(_) => return false,
            }
        } else if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
            match fs::canonicalize(parent) {
                Ok(p) => p.join(name),
                Err(_) => return false,
            }
        } else {
            return false;
        };

        normalized.starts_with(&base) && normalized != base
    }

    pub fn cleanup_temp_item(&self, item: &ShelfItem) {
        if !item.is_temp {
            return;
        }
        let Some(path) = &item.path else {
            return;
        };
        self.remove_safe_temp_path(path);
    }

    pub fn cleanup_all_temp_on_exit(&self) {
        let items_snapshot = self.get_items();
        for item in &items_snapshot {
            self.cleanup_temp_item(item);
        }

        if let Ok(entries) = fs::read_dir(&self.temp_dir) {
            for entry in entries.flatten() {
                self.remove_safe_temp_path(&entry.path());
            }
        }
    }

    fn remove_safe_temp_path(&self, path: &Path) {
        let Ok(sym_meta) = fs::symlink_metadata(path) else {
            return;
        };
        // Never recursively traverse symlinks or NTFS junctions
        if sym_meta.file_type().is_symlink() {
            return;
        }
        if !self.is_safe_temp_path(path) {
            return;
        }
        if sym_meta.is_dir() {
            let _ = fs::remove_dir_all(path);
        } else {
            let _ = fs::remove_file(path);
        }
    }

    pub fn add_paths_items(&self, paths: Vec<PathBuf>, is_temp: bool) -> Vec<ShelfItem> {
        self.add_paths_items_checked(paths, is_temp).added
    }

    pub fn add_paths_items_checked(&self, paths: Vec<PathBuf>, is_temp: bool) -> AddPathsOutcome {
        let mut outcome = AddPathsOutcome::default();
        let Ok(mut items) = self.items.write() else {
            return outcome;
        };

        let canonical_temp = canonical_or_raw(&self.temp_dir);

        for raw_path in paths {
            if !raw_path.exists() {
                continue;
            }
            let normalized_new = canonical_or_raw(&raw_path);

            // Guard against recursion: never allow adding %TEMP%\DropZoneShelf itself
            // (or user-dropped files from inside the managed temp folder).
            if normalized_new == canonical_temp
                || (!is_temp && normalized_new.starts_with(&canonical_temp))
            {
                outcome.skipped_temp_root += 1;
                continue;
            }

            let already_present = items.iter().any(|existing| {
                existing
                    .path
                    .as_ref()
                    .map(|p| canonical_or_raw(p) == normalized_new)
                    .unwrap_or(false)
            });
            if already_present {
                outcome.skipped_duplicates += 1;
                continue;
            }

            if items.len() >= MAX_SHELF_ITEMS {
                outcome.skipped_limit += 1;
                continue;
            }

            if let Some(item) = build_item_from_path(raw_path, is_temp) {
                outcome.added.push(item.clone());
                items.push(item);
            }
        }

        outcome
    }

    pub fn add_text_snippet_item(&self, text: String) -> Option<ShelfItem> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }

        let single_line: String = trimmed
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let title_excerpt: String = single_line.chars().take(28).collect();
        let suffix = if single_line.chars().count() > 28 {
            "…"
        } else {
            ""
        };
        let preview: String = single_line.chars().take(160).collect();

        let item = ShelfItem {
            id: Uuid::new_v4().to_string(),
            name: format!("Сниппет — {}{}", title_excerpt, suffix),
            path: None,
            is_temp: true,
            kind: ShelfItemKind::TextSnippet,
            size_bytes: text.len() as u64,
            extension: Some("txt".to_string()),
            mime_type: "text/plain".to_string(),
            thumbnail_data_url: None,
            text_preview: Some(preview),
            full_text: Some(text),
            added_at: Utc::now().timestamp_millis(),
        };

        if let Ok(mut items) = self.items.write() {
            if items.len() >= MAX_SHELF_ITEMS {
                return None;
            }
            items.push(item.clone());
            Some(item)
        } else {
            None
        }
    }

    pub fn set_thumbnail(&self, item_id: &str, data_url: String) -> bool {
        if let Ok(mut items) = self.items.write() {
            if let Some(item) = items.iter_mut().find(|i| i.id == item_id) {
                item.thumbnail_data_url = Some(data_url);
                return true;
            }
        }
        false
    }

    pub fn remove_items(&self, ids: &[String]) -> Vec<ShelfItem> {
        let mut removed = Vec::new();
        let current = if let Ok(mut items) = self.items.write() {
            let mut idx = 0;
            while idx < items.len() {
                if ids.iter().any(|id| id == &items[idx].id) {
                    removed.push(items.remove(idx));
                } else {
                    idx += 1;
                }
            }
            items.clone()
        } else {
            return Vec::new();
        };

        for item in &removed {
            self.cleanup_temp_item(item);
        }
        current
    }

    pub fn clear_shelf(&self) -> Vec<ShelfItem> {
        let drained = if let Ok(mut items) = self.items.write() {
            std::mem::take(&mut *items)
        } else {
            Vec::new()
        };

        for item in &drained {
            self.cleanup_temp_item(item);
        }
        Vec::new()
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

fn canonical_or_raw(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn build_item_from_path(path: PathBuf, is_temp: bool) -> Option<ShelfItem> {
    let meta = fs::metadata(&path).ok()?;
    let is_dir = meta.is_dir();

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().to_string());

    let extension = if is_dir {
        None
    } else {
        path.extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .filter(|e| !e.is_empty())
    };

    let kind = if is_dir {
        ShelfItemKind::Directory
    } else {
        match extension.as_deref() {
            Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "tif" | "tiff") => {
                ShelfItemKind::Image
            }
            Some("pdf") => ShelfItemKind::Pdf,
            Some("zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz") => ShelfItemKind::Archive,
            _ => ShelfItemKind::File,
        }
    };

    let mime_type = if is_dir {
        "inode/directory".to_string()
    } else {
        mime_guess::from_path(&path)
            .first_or_octet_stream()
            .essence_str()
            .to_string()
    };

    let size_bytes = if is_dir { 0 } else { meta.len() };

    Some(ShelfItem {
        id: Uuid::new_v4().to_string(),
        name,
        path: Some(path),
        is_temp,
        kind,
        size_bytes,
        extension,
        mime_type,
        thumbnail_data_url: None,
        text_preview: None,
        full_text: None,
        added_at: Utc::now().timestamp_millis(),
    })
}

pub fn emit_shelf_updated(app: &AppHandle, items: &[ShelfItem]) {
    let _ = app.emit("shelf:updated", items);
}

pub fn emit_drag_hover(app: &AppHandle, active: bool) {
    let _ = app.emit("shelf:drag-hover", DragHoverPayload { active });
}

pub fn emit_add_paths_feedback(app: &AppHandle, outcome: &AddPathsOutcome) {
    if outcome.skipped_limit > 0 {
        emit_toast(app, "info", "Максимум 50 элементов на полке");
    } else if outcome.added.is_empty() && outcome.skipped_temp_root > 0 {
        emit_toast(app, "error", "Нельзя добавить системную папку DropZoneShelf");
    } else if outcome.added.is_empty() && outcome.skipped_duplicates > 0 {
        let msg = if outcome.skipped_duplicates == 1 {
            "Файл уже на полке"
        } else {
            "Эти файлы уже на полке"
        };
        emit_toast(app, "info", msg);
    } else if !outcome.added.is_empty() {
        let msg = if outcome.skipped_duplicates > 0 {
            format!(
                "Добавлено: {} (дубликаты пропущены)",
                outcome.added.len()
            )
        } else {
            format!("Добавлено элементов: {}", outcome.added.len())
        };
        emit_toast(app, "success", msg);
    }
}

pub fn emit_toast(app: &AppHandle, kind: &str, message: impl Into<String>) {
    let _ = app.emit(
        "shelf:toast",
        ToastPayload {
            kind: kind.to_string(),
            message: message.into(),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_and_exit_delete_only_temp_files() {
        let base = std::env::temp_dir().join(format!("dz_test_{}", Uuid::new_v4()));
        let temp_dir = base.join("DropZoneShelf");
        let user_dir = base.join("UserDocs");
        fs::create_dir_all(&temp_dir).unwrap();
        fs::create_dir_all(&user_dir).unwrap();

        let state = AppState::with_temp_dir(temp_dir.clone());

        let user_file = user_dir.join("important_user_doc.txt");
        fs::write(&user_file, b"keep me safe").unwrap();

        let temp_sub = state.ensure_temp_subdir("web-images").unwrap();
        let temp_file = temp_sub.join("cached.png");
        fs::write(&temp_file, b"temp bytes").unwrap();

        // Add one user file (is_temp = false) and one temp file (is_temp = true)
        state.add_paths_items(vec![user_file.clone()], false);
        state.add_paths_items(vec![temp_file.clone()], true);

        // Also verify path traversal / non-temp safeguard: even if a synthetic item has is_temp = true
        // pointing outside temp_dir, cleanup must refuse to delete it.
        let synthetic_outside = ShelfItem {
            id: "fake".to_string(),
            name: "important_user_doc.txt".to_string(),
            path: Some(user_file.clone()),
            is_temp: true,
            kind: ShelfItemKind::File,
            size_bytes: 12,
            extension: Some("txt".to_string()),
            mime_type: "text/plain".to_string(),
            thumbnail_data_url: None,
            text_preview: None,
            full_text: None,
            added_at: 0,
        };
        state.cleanup_temp_item(&synthetic_outside);
        assert!(user_file.exists(), "user file outside temp_dir must never be deleted");

        // Clear shelf: temp file deleted, user file preserved
        let remaining = state.clear_shelf();
        assert!(remaining.is_empty());
        assert!(!temp_file.exists(), "temp file must be deleted on clear_shelf");
        assert!(user_file.exists(), "user file must be preserved on clear_shelf");

        // Exit cleanup: temp subdir removed, user file still preserved
        let extra_temp = state.temp_dir.join("stale.zip");
        fs::write(&extra_temp, b"zip").unwrap();
        state.cleanup_all_temp_on_exit();
        assert!(!extra_temp.exists(), "extra temp file must be deleted on exit");
        assert!(user_file.exists(), "user file must be preserved on exit");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_shelf_guardrails_limit_dedup_and_temp_recursion() {
        let base = std::env::temp_dir().join(format!("dz_guard_{}", Uuid::new_v4()));
        let temp_dir = base.join("DropZoneShelf");
        let user_dir = base.join("UserFiles");
        fs::create_dir_all(&temp_dir).unwrap();
        fs::create_dir_all(&user_dir).unwrap();

        let state = AppState::with_temp_dir(temp_dir.clone());

        // 1. Recursion guard: temp_dir itself and user drops inside temp_dir must be rejected
        let temp_outcome = state.add_paths_items_checked(vec![temp_dir.clone()], false);
        assert!(temp_outcome.added.is_empty());
        assert_eq!(temp_outcome.skipped_temp_root, 1);

        let inside_temp = temp_dir.join("nested.txt");
        fs::write(&inside_temp, b"temp").unwrap();
        let nested_outcome = state.add_paths_items_checked(vec![inside_temp.clone()], false);
        assert!(nested_outcome.added.is_empty());
        assert_eq!(nested_outcome.skipped_temp_root, 1);

        // Internal temp additions (is_temp = true) inside temp_dir still work
        let internal_ok = state.add_paths_items_checked(vec![inside_temp], true);
        assert_eq!(internal_ok.added.len(), 1);
        state.clear_shelf();

        // 2. Duplicate guard + 50-item cap
        let mut paths = Vec::new();
        for i in 0..55 {
            let p = user_dir.join(format!("file_{i:02}.txt"));
            fs::write(&p, b"data").unwrap();
            paths.push(p);
        }
        let first_path = paths[0].clone();
        let outcome = state.add_paths_items_checked(paths, false);
        assert_eq!(outcome.added.len(), MAX_SHELF_ITEMS);
        assert_eq!(outcome.skipped_limit, 5);
        assert_eq!(state.get_items().len(), MAX_SHELF_ITEMS);

        // Re-adding existing item reports duplicate
        let dup_outcome = state.add_paths_items_checked(vec![first_path], false);
        assert!(dup_outcome.added.is_empty());
        assert_eq!(dup_outcome.skipped_duplicates, 1);

        // Text snippet also respects 50-item cap
        assert!(state.add_text_snippet_item("overflow snippet".into()).is_none());

        let _ = fs::remove_dir_all(&base);
    }
}
