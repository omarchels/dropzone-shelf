use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::state::AppState;
use crate::window_manager;

const POLL_INTERVAL: Duration = Duration::from_millis(35);
const DRAG_DISTANCE_THRESHOLD_PX: i32 = 12;
const EDGE_MARGIN_PX: i32 = 8;
const EDGE_DWELL_TIME: Duration = Duration::from_millis(120);
const AUTO_HIDE_GRACE_TIME: Duration = Duration::from_millis(1800);

pub fn start_edge_trigger(app: AppHandle) {
    std::thread::Builder::new()
        .name("dropzone-edge-trigger".to_string())
        .spawn(move || {
            let mut lmb_was_down = false;
            let mut press_pos = POINT { x: 0, y: 0 };
            let mut is_dragging = false;
            let mut edge_since: Option<Instant> = None;
            let mut outside_since: Option<Instant> = None;

            loop {
                std::thread::sleep(POLL_INTERVAL);

                let state = app.state::<AppState>();
                if state.outbound_drag_active.load(Ordering::Relaxed) {
                    lmb_was_down = false;
                    is_dragging = false;
                    edge_since = None;
                    outside_since = None;
                    continue;
                }

                let mut pt = POINT { x: 0, y: 0 };
                let got_cursor = unsafe { GetCursorPos(&mut pt).is_ok() };
                if !got_cursor {
                    continue;
                }

                let lmb_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };

                if lmb_down {
                    outside_since = None;
                    if !lmb_was_down {
                        lmb_was_down = true;
                        press_pos = pt;
                        is_dragging = false;
                        edge_since = None;
                    } else if !is_dragging {
                        let dist = (pt.x - press_pos.x).abs() + (pt.y - press_pos.y).abs();
                        if dist >= DRAG_DISTANCE_THRESHOLD_PX {
                            is_dragging = true;
                        }
                    }

                    if is_dragging {
                        let near_right_edge = is_near_monitor_right_edge(pt);
                        if near_right_edge {
                            let started = edge_since.get_or_insert_with(Instant::now);
                            if started.elapsed() >= EDGE_DWELL_TIME {
                                let is_visible = state.shelf_visible.load(Ordering::SeqCst);
                                if !is_visible {
                                    let app_clone = app.clone();
                                    let _ = app.run_on_main_thread(move || {
                                        window_manager::show_shelf(&app_clone, true);
                                    });
                                }
                            }
                        } else {
                            edge_since = None;
                        }
                    }
                } else {
                    lmb_was_down = false;
                    is_dragging = false;
                    edge_since = None;

                    let should_consider_autohide = state.opened_by_edge.load(Ordering::Relaxed)
                        && !state.pinned.load(Ordering::Relaxed)
                        && !state.auto_hide_paused.load(Ordering::Relaxed);

                    if should_consider_autohide {
                        if let Some(window) = app.get_webview_window("main") {
                            let visible = state.shelf_visible.load(Ordering::SeqCst);
                            let focused = window.is_focused().unwrap_or(false);
                            if visible && !focused && !window_manager::is_cursor_inside_shelf(&window, pt) {
                                let started = outside_since.get_or_insert_with(Instant::now);
                                if started.elapsed() >= AUTO_HIDE_GRACE_TIME {
                                    outside_since = None;
                                    let app_clone = app.clone();
                                    let _ = app.run_on_main_thread(move || {
                                        window_manager::hide_shelf(&app_clone);
                                    });
                                }
                            } else {
                                outside_since = None;
                            }
                        }
                    } else {
                        outside_since = None;
                    }
                }
            }
        })
        .ok();
}

fn is_near_monitor_right_edge(pt: POINT) -> bool {
    unsafe {
        let hmonitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmonitor, &mut info).as_bool() {
            return pt.x >= info.rcMonitor.right - EDGE_MARGIN_PX
                && pt.x <= info.rcMonitor.right + 2;
        }
    }
    false
}
