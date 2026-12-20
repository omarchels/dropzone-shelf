use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use image::ImageFormat;
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::error::{AppError, AppResult};
use crate::state::{emit_shelf_updated, AppState, ShelfItem, ShelfItemKind};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboundDragPayload {
    pub paths: Vec<String>,
    pub icon: String,
}

pub fn materialize_item_path(state: &AppState, item_id: &str) -> AppResult<PathBuf> {
    let item = {
        let items = state
            .items
            .read()
            .map_err(|_| AppError::Internal("Не удалось прочитать состояние полки".into()))?;
        items
            .iter()
            .find(|i| i.id == item_id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("Элемент {item_id} не найден")))?
    };

    if let Some(existing) = &item.path {
        if existing.exists() {
            return Ok(existing.clone());
        }
    }

    if item.kind == ShelfItemKind::TextSnippet {
        let text = item.full_text.as_deref().unwrap_or_default();
        let snippets_dir = state.ensure_temp_subdir("snippets")?;
        let short_id: String = item.id.chars().take(8).collect();
        let file_path = snippets_dir.join(format!("snippet_{short_id}.txt"));
        fs::write(&file_path, text.as_bytes())?;

        if let Ok(mut items) = state.items.write() {
            if let Some(target) = items.iter_mut().find(|i| i.id == item_id) {
                target.path = Some(file_path.clone());
                target.is_temp = true;
            }
        }
        return Ok(file_path);
    }

    Err(AppError::NotFound(format!(
        "Файл «{}» недоступен на диске",
        item.name
    )))
}

pub fn prepare_outbound_drag(
    app: &AppHandle,
    state: &AppState,
    item_ids: Vec<String>,
) -> AppResult<OutboundDragPayload> {
    if item_ids.is_empty() {
        return Err(AppError::InvalidInput(
            "Не выбраны элементы для перетаскивания".into(),
        ));
    }

    let id_set: HashSet<String> = item_ids.into_iter().collect();
    let ordered_items: Vec<ShelfItem> = state
        .get_items()
        .into_iter()
        .filter(|i| id_set.contains(&i.id))
        .collect();

    if ordered_items.is_empty() {
        return Err(AppError::NotFound(
            "Выбранные элементы отсутствуют на полке".into(),
        ));
    }

    let had_unmaterialized = ordered_items.iter().any(|i| i.path.is_none());
    let mut paths = Vec::new();
    let mut single_image_path: Option<PathBuf> = None;

    for item in &ordered_items {
        if let Ok(path) = materialize_item_path(state, &item.id) {
            if path.exists() {
                if ordered_items.len() == 1 && item.kind == ShelfItemKind::Image {
                    single_image_path = Some(path.clone());
                }
                paths.push(path.to_string_lossy().to_string());
            }
        }
    }

    if paths.is_empty() {
        return Err(AppError::InvalidInput(
            "Нет доступных файлов для перетаскивания".into(),
        ));
    }

    if had_unmaterialized {
        emit_shelf_updated(app, &state.get_items());
    }

    let icon_path = build_drag_icon(state, single_image_path.as_ref())?;
    state.outbound_drag_active.store(true, Ordering::Relaxed);

    Ok(OutboundDragPayload {
        paths,
        icon: icon_path.to_string_lossy().to_string(),
    })
}

pub fn finish_outbound_drag(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(220)).await;
        let state = app.state::<AppState>();
        state.outbound_drag_active.store(false, Ordering::Relaxed);
    });
}

fn build_drag_icon(state: &AppState, single_image: Option<&PathBuf>) -> AppResult<PathBuf> {
    if let Some(img_path) = single_image {
        let preview_path = state.temp_dir.join("drag-preview.png");
        if let Ok(img) = image::open(img_path) {
            let thumb = img.thumbnail(96, 96);
            if thumb.save_with_format(&preview_path, ImageFormat::Png).is_ok() {
                return Ok(preview_path);
            }
        }
    }

    let fallback_path = state.temp_dir.join("drag-icon.png");
    if !fallback_path.exists() {
        let bytes = include_bytes!("../icons/128x128.png");
        fs::write(&fallback_path, bytes)?;
    }
    Ok(fallback_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn materialize_snippet_creates_temp_file_and_clear_removes_it() {
        let base = std::env::temp_dir().join(format!("dz_drag_test_{}", Uuid::new_v4()));
        let state = AppState::with_temp_dir(base.join("DropZoneShelf"));

        let snippet = state
            .add_text_snippet_item("Привет, DropZone!".to_string())
            .expect("snippet created");
        assert!(snippet.path.is_none());
        assert!(snippet.is_temp);

        let materialized = materialize_item_path(&state, &snippet.id).expect("materialized");
        assert!(materialized.exists());
        assert!(materialized.starts_with(state.temp_dir.join("snippets")));
        assert_eq!(fs::read_to_string(&materialized).unwrap(), "Привет, DropZone!");

        let items = state.get_items();
        assert_eq!(items[0].path.as_ref(), Some(&materialized));
        assert!(items[0].is_temp);

        state.clear_shelf();
        assert!(!materialized.exists(), "materialized snippet must be deleted on clear_shelf");

        let _ = fs::remove_dir_all(&base);
    }
}
