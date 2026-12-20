use std::sync::atomic::Ordering;
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tauri::{AppHandle, Manager, WebviewWindow};
use windows::Win32::Foundation::{BOOL, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, UpdateWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetWindowRect, IsWindowVisible, SetWindowPos, ShowWindow,
    HWND_TOPMOST, SWP_NOACTIVATE, SW_HIDE,
};

use crate::state::AppState;

const SHELF_WIDTH_DP: f64 = 356.0;
const SHELF_HEIGHT_DP: f64 = 640.0;
const SHELF_MARGIN_DP: f64 = 12.0;

pub fn get_hwnd(window: &WebviewWindow) -> Option<HWND> {
    let handle = window.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(HWND(win32.hwnd.get() as *mut core::ffi::c_void)),
        _ => None,
    }
}

pub fn apply_window_styling(window: &WebviewWindow) {
    let _ = window.set_background_color(Some(tauri::webview::Color(0, 0, 0, 0)));
}

fn force_webview_redraw(window: &WebviewWindow) {
    if let Some(hwnd) = get_hwnd(window) {
        unsafe {
            let _ = InvalidateRect(hwnd, None, BOOL(1));
            let _ = UpdateWindow(hwnd);
        }
    }
}

fn measure_frame_delta(hwnd: HWND) -> (i32, i32) {
    let mut win_rect = RECT::default();
    let mut cli_rect = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut win_rect).is_ok()
            && GetClientRect(hwnd, &mut cli_rect).is_ok()
        {
            let win_w = win_rect.right - win_rect.left;
            let win_h = win_rect.bottom - win_rect.top;
            let cli_w = cli_rect.right - cli_rect.left;
            let cli_h = cli_rect.bottom - cli_rect.top;
            let extra_w = (win_w - cli_w).clamp(0, 32);
            let extra_h = (win_h - cli_h).clamp(0, 32);
            return (extra_w, extra_h);
        }
    }
    (0, 0)
}

pub fn position_at_right_edge(window: &WebviewWindow, cursor_override: Option<(i32, i32)>) {
    let Some(hwnd) = get_hwnd(window) else {
        return;
    };

    unsafe {
        let pt = match cursor_override {
            Some((x, y)) => POINT { x, y },
            None => {
                let mut cursor = POINT { x: 0, y: 0 };
                let _ = GetCursorPos(&mut cursor);
                cursor
            }
        };

        let hmonitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut monitor_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };

        if GetMonitorInfoW(hmonitor, &mut monitor_info).as_bool() {
            let work = monitor_info.rcWork;
            let scale = window.scale_factor().unwrap_or(1.0);
            let (extra_w, extra_h) = measure_frame_delta(hwnd);

            let client_width = (SHELF_WIDTH_DP * scale).round() as i32;
            let work_height = (work.bottom - work.top).max(320);
            let max_client_height = (work_height - (24.0 * scale).round() as i32).max(280);
            let client_height = ((SHELF_HEIGHT_DP * scale).round() as i32).min(max_client_height);
            let outer_width = client_width + extra_w;
            let outer_height = client_height + extra_h;
            let margin = (SHELF_MARGIN_DP * scale).round() as i32;

            let x = work.right - outer_width - margin;
            let y = work.top + ((work_height - outer_height) / 2);

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                outer_width,
                outer_height,
                SWP_NOACTIVATE,
            );
        }
    }
}

pub fn show_shelf(app: &AppHandle, from_edge: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let state = app.state::<AppState>();
    let was_visible = state.shelf_visible.load(Ordering::SeqCst);
    state.warming_up.store(false, Ordering::SeqCst);
    state.shelf_visible.store(true, Ordering::SeqCst);

    if from_edge {
        if !was_visible {
            state.opened_by_edge.store(true, Ordering::SeqCst);
        }
    } else {
        state.opened_by_edge.store(false, Ordering::SeqCst);
    }

    position_at_right_edge(&window, None);
    apply_window_styling(&window);
    let _ = window.show();
    // Never revoke already-registered drop targets mid-drag during edge trigger.
    crate::drop_target::sync_window_drop_targets(&window, false);
    force_webview_redraw(&window);

    if !from_edge {
        let _ = window.set_focus();
    }
}

pub fn warmup_webview(app: AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let state = app.state::<AppState>();
    state.warming_up.store(true, Ordering::SeqCst);
    state.shelf_visible.store(false, Ordering::SeqCst);

    if let Some(hwnd) = get_hwnd(&window) {
        let scale = window.scale_factor().unwrap_or(1.0);
        let (extra_w, extra_h) = measure_frame_delta(hwnd);
        let width = (SHELF_WIDTH_DP * scale).round() as i32 + extra_w;
        let height = (SHELF_HEIGHT_DP * scale).round() as i32 + extra_h;
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                -32000,
                -32000,
                width,
                height,
                SWP_NOACTIVATE,
            );
        }
    }

    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        if app.state::<AppState>().warming_up.load(Ordering::SeqCst) {
            let app_clone = app.clone();
            let _ = app.run_on_main_thread(move || {
                finish_warmup(&app_clone);
            });
        }
    });
}

pub fn finish_warmup(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state
        .warming_up
        .compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    state.shelf_visible.store(false, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window("main") {
        crate::drop_target::sync_window_drop_targets(&win, false);
        let _ = win.hide();
        if let Some(hwnd) = get_hwnd(&win) {
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
        position_at_right_edge(&win, None);
    }

    // Re-scan shortly after WebView2 finishes mounting late child HWNDs.
    let app_delayed = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let app_main = app_delayed.clone();
        let _ = app_delayed.run_on_main_thread(move || {
            if let Some(win) = app_main.get_webview_window("main") {
                crate::drop_target::sync_window_drop_targets(&win, false);
            }
        });
    });
}

pub fn hide_shelf(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.warming_up.store(false, Ordering::SeqCst);
    state.opened_by_edge.store(false, Ordering::SeqCst);
    state.shelf_visible.store(false, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        if let Some(hwnd) = get_hwnd(&window) {
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }
}

pub fn toggle_shelf(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.shelf_visible.load(Ordering::SeqCst) {
        hide_shelf(app);
    } else {
        show_shelf(app, false);
    }
}

pub fn is_cursor_inside_shelf(window: &WebviewWindow, pt: POINT) -> bool {
    let Some(hwnd) = get_hwnd(window) else {
        return false;
    };
    let mut rect = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            return pt.x >= rect.left
                && pt.x <= rect.right
                && pt.y >= rect.top
                && pt.y <= rect.bottom;
        }
    }
    false
}
