use tauri::menu::{CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, Manager};
use tauri_plugin_autostart::ManagerExt;

use crate::state::{emit_shelf_updated, emit_toast, AppState};
use crate::window_manager;

pub fn setup_tray(app: &App) -> tauri::Result<()> {
    let open_item = MenuItemBuilder::with_id("open", "Открыть полку").build(app)?;
    let clear_item = MenuItemBuilder::with_id("clear", "Очистить полку").build(app)?;
    let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let autostart_item = CheckMenuItemBuilder::with_id("autostart", "Запускать вместе с Windows")
        .checked(autostart_enabled)
        .build(app)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItemBuilder::with_id("quit", "Выход").build(app)?;

    let menu = MenuBuilder::new(app)
        .items(&[&open_item, &clear_item, &autostart_item, &separator, &quit_item])
        .build()?;

    let autostart_handle = autostart_item.clone();

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("DropZone Shelf (Alt + S)")
        .show_menu_on_left_click(false);

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "open" => {
                window_manager::show_shelf(app, false);
            }
            "clear" => {
                let state = app.state::<AppState>();
                let updated = state.clear_shelf();
                emit_shelf_updated(app, &updated);
                emit_toast(app, "info", "Полка очищена");
            }
            "autostart" => {
                let manager = app.autolaunch();
                let currently = manager.is_enabled().unwrap_or(false);
                let result = if currently {
                    manager.disable()
                } else {
                    manager.enable()
                };
                match result {
                    Ok(()) => {
                        let now_enabled = !currently;
                        let _ = autostart_handle.set_checked(now_enabled);
                        let msg = if now_enabled {
                            "Автозапуск с Windows включён"
                        } else {
                            "Автозапуск с Windows отключён"
                        };
                        emit_toast(app, "info", msg);
                    }
                    Err(err) => {
                        let _ = autostart_handle.set_checked(currently);
                        emit_toast(app, "error", format!("Ошибка автозапуска: {err}"));
                    }
                }
            }
            "quit" => {
                let state = app.state::<AppState>();
                crate::local_drop::stop_local_drop_on_exit(&state);
                state.cleanup_all_temp_on_exit();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window_manager::toggle_shelf(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}
