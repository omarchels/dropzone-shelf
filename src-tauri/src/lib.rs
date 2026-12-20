mod converter;
mod drop_target;
mod edge_trigger;
mod error;
mod local_drop;
mod ocr;
mod outbound_drag;
mod quick_actions;
mod state;
mod thumbnails;
mod tray;
mod window_manager;

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering;

use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, ShortcutState};

use crate::error::{AppError, AppResult};
use crate::outbound_drag::OutboundDragPayload;
use crate::state::{
    emit_add_paths_feedback, emit_drag_hover, emit_shelf_updated, emit_toast, AppState, ShelfItem,
    MAX_SHELF_ITEMS,
};

#[tauri::command]
fn get_shelf_items(state: State<AppState>) -> Vec<ShelfItem> {
    state.get_items()
}

#[tauri::command]
fn add_paths(app: AppHandle, state: State<AppState>, paths: Vec<String>) -> Vec<ShelfItem> {
    let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let outcome = state.add_paths_items_checked(path_bufs, false);
    thumbnails::spawn_thumbnails_for_items(&app, &outcome.added);
    let updated = state.get_items();
    emit_shelf_updated(&app, &updated);
    emit_add_paths_feedback(&app, &outcome);
    updated
}

#[tauri::command]
fn add_text_snippet(app: AppHandle, state: State<AppState>, text: String) -> Vec<ShelfItem> {
    if state.add_text_snippet_item(text).is_some() {
        let updated = state.get_items();
        emit_shelf_updated(&app, &updated);
        emit_toast(&app, "info", "Текстовый сниппет добавлен");
        return updated;
    }
    let current = state.get_items();
    if current.len() >= MAX_SHELF_ITEMS {
        emit_toast(&app, "info", "Максимум 50 элементов на полке");
    }
    current
}

#[tauri::command]
fn paste_from_clipboard(app: AppHandle) -> AppResult<Vec<ShelfItem>> {
    drop_target::paste_from_clipboard(&app)
}

#[tauri::command]
async fn pick_files(app: AppHandle, state: State<'_, AppState>) -> AppResult<Vec<ShelfItem>> {
    state.auto_hide_paused.store(true, Ordering::Relaxed);
    let picked = tokio::task::spawn_blocking(open_windows_file_picker)
        .await
        .map_err(|e| AppError::Internal(format!("Сбой диалога выбора файлов: {e}")))?;
    state.auto_hide_paused.store(false, Ordering::Relaxed);

    let paths = picked?;
    if !paths.is_empty() {
        drop_target::ingest_dropped_paths(&app, paths);
    }
    Ok(state.get_items())
}

fn open_windows_file_picker() -> AppResult<Vec<PathBuf>> {
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST,
        FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH,
    };

    unsafe {
        let com_inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| -> AppResult<Vec<PathBuf>> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(|e| {
                    AppError::Windows(format!("Не удалось открыть диалог выбора файлов: {e}"))
                })?;

            if let Ok(opts) = dialog.GetOptions() {
                let _ = dialog.SetOptions(
                    opts | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM,
                );
            }

            if let Err(err) = dialog.Show(HWND::default()) {
                if err.code() == ERROR_CANCELLED.to_hresult() {
                    return Ok(Vec::new());
                }
                return Err(AppError::Windows(format!(
                    "Ошибка диалога выбора файлов: {err}"
                )));
            }

            let items = dialog.GetResults().map_err(|e| {
                AppError::Windows(format!("Не удалось получить выбранные файлы: {e}"))
            })?;
            let count = items.GetCount().unwrap_or(0);
            let mut paths = Vec::with_capacity(count as usize);
            for i in 0..count {
                if let Ok(item) = items.GetItemAt(i) {
                    if let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                        if let Ok(path_str) = pwstr.to_string() {
                            if !path_str.is_empty() {
                                paths.push(PathBuf::from(path_str));
                            }
                        }
                        CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
                    }
                }
            }
            Ok(paths)
        })();

        if com_inited {
            CoUninitialize();
        }
        result
    }
}

#[tauri::command]
fn remove_items(app: AppHandle, state: State<AppState>, item_ids: Vec<String>) -> Vec<ShelfItem> {
    let updated = state.remove_items(&item_ids);
    emit_shelf_updated(&app, &updated);
    updated
}

#[tauri::command]
fn clear_shelf(app: AppHandle, state: State<AppState>) -> Vec<ShelfItem> {
    let updated = state.clear_shelf();
    emit_shelf_updated(&app, &updated);
    emit_toast(&app, "info", "Полка очищена");
    updated
}

#[tauri::command]
fn open_item_location(state: State<AppState>, path: String) -> AppResult<()> {
    let target = PathBuf::from(&path);
    if !target.exists() {
        return Err(AppError::NotFound("Файл или папка не найдены на диске".into()));
    }

    let canonical_target = std::fs::canonicalize(&target)?;
    let is_on_shelf = state.get_items().into_iter().any(|item| {
        item.path
            .and_then(|p| std::fs::canonicalize(p).ok())
            .map(|cp| cp == canonical_target)
            .unwrap_or(false)
    });
    if !is_on_shelf {
        return Err(AppError::InvalidInput(
            "Открытие произвольных путей вне полки запрещено".into(),
        ));
    }

    if target.is_dir() {
        Command::new("explorer.exe").arg(&target).spawn()?;
    } else {
        Command::new("explorer.exe")
            .arg(format!("/select,{}", target.display()))
            .spawn()?;
    }
    Ok(())
}

#[tauri::command]
fn set_pinned(state: State<AppState>, pinned: bool) -> bool {
    state.pinned.store(pinned, Ordering::Relaxed);
    if pinned {
        state.opened_by_edge.store(false, Ordering::Relaxed);
    }
    pinned
}

#[tauri::command]
fn set_auto_hide_paused(state: State<AppState>, paused: bool) {
    state.auto_hide_paused.store(paused, Ordering::Relaxed);
}

#[tauri::command]
fn get_pinned(state: State<AppState>) -> bool {
    state.pinned.load(Ordering::Relaxed)
}

#[tauri::command]
fn hide_shelf(app: AppHandle) {
    window_manager::hide_shelf(&app);
}

#[tauri::command]
fn webview_ready(app: AppHandle) {
    window_manager::finish_warmup(&app);
}

#[tauri::command]
fn prepare_outbound_drag(
    app: AppHandle,
    state: State<AppState>,
    item_ids: Vec<String>,
) -> AppResult<OutboundDragPayload> {
    outbound_drag::prepare_outbound_drag(&app, &state, item_ids)
}

#[tauri::command]
fn finish_outbound_drag(app: AppHandle) {
    outbound_drag::finish_outbound_drag(app);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    std::env::set_var("WEBVIEW2_DEFAULT_BACKGROUND_COLOR", "0x00000000");
    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--no-proxy-server");

    tauri::Builder::default()
        .manage(AppState::new())
        .plugin(tauri_plugin_drag::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            app.handle().plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(|app, shortcut, event| {
                        if event.state == ShortcutState::Pressed
                            && shortcut.matches(Modifiers::ALT, Code::KeyS)
                        {
                            let state = app.state::<AppState>();
                            let now_ms = chrono::Utc::now().timestamp_millis();
                            let prev_ms = state.last_hotkey_ms.load(Ordering::SeqCst);
                            if now_ms.saturating_sub(prev_ms) < 180 {
                                return;
                            }
                            state.last_hotkey_ms.store(now_ms, Ordering::SeqCst);
                            let app_clone = app.clone();
                            let _ = app.run_on_main_thread(move || {
                                window_manager::toggle_shelf(&app_clone);
                            });
                        }
                    })
                    .build(),
            )?;

            if let Err(err) = app.global_shortcut().register("alt+s") {
                eprintln!("Не удалось зарегистрировать Alt+S: {err}");
            }

            tray::setup_tray(app)?;

            let window = app
                .get_webview_window("main")
                .ok_or_else(|| AppError::Internal("Главное окно не найдено".into()))?;

            window_manager::apply_window_styling(&window);
            drop_target::sync_window_drop_targets(&window, true);

            let app_handle = app.handle().clone();
            window.on_window_event(move |event| match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    window_manager::hide_shelf(&app_handle);
                }
                WindowEvent::DragDrop(drag_event) => {
                    println!("DROP EVENT: {:?}", drag_event);
                    let state = app_handle.state::<AppState>();
                    if state.outbound_drag_active.load(Ordering::Relaxed) {
                        return;
                    }
                    match drag_event {
                        tauri::DragDropEvent::Enter { .. } => {
                            emit_drag_hover(&app_handle, true);
                        }
                        tauri::DragDropEvent::Leave => {
                            emit_drag_hover(&app_handle, false);
                        }
                        tauri::DragDropEvent::Drop { paths, .. } => {
                            emit_drag_hover(&app_handle, false);
                            drop_target::ingest_dropped_paths(&app_handle, paths.clone());
                        }
                        _ => {}
                    }
                }
                _ => {}
            });

            window_manager::warmup_webview(app.handle().clone());
            edge_trigger::start_edge_trigger(app.handle().clone());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_shelf_items,
            add_paths,
            add_text_snippet,
            paste_from_clipboard,
            pick_files,
            remove_items,
            clear_shelf,
            open_item_location,
            set_pinned,
            set_auto_hide_paused,
            get_pinned,
            hide_shelf,
            webview_ready,
            prepare_outbound_drag,
            finish_outbound_drag,
            quick_actions::quick_zip,
            quick_actions::quick_compress_images,
            quick_actions::quick_merge_pdfs,
            quick_actions::quick_strip_metadata,
            ocr::quick_ocr_image,
            converter::quick_images_to_pdf,
            converter::quick_pdf_to_images,
            converter::quick_convert_office,
            local_drop::start_local_drop,
            local_drop::stop_local_drop,
            local_drop::get_local_drop_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DropZone Shelf");
}
