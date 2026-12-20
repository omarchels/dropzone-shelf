use std::io::Cursor;
use std::path::PathBuf;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use image::{ColorType, ImageFormat};
use tauri::{AppHandle, Manager};

use crate::state::{emit_shelf_updated, AppState, ShelfItem, ShelfItemKind};

pub const MAX_THUMBNAIL_BYTES: u64 = 25 * 1024 * 1024;

pub fn is_within_thumbnail_limit(size_bytes: u64) -> bool {
    size_bytes > 0 && size_bytes <= MAX_THUMBNAIL_BYTES
}

pub fn spawn_thumbnails_for_items(app: &AppHandle, items: &[ShelfItem]) {
    for item in items {
        if item.kind == ShelfItemKind::Image
            && item.thumbnail_data_url.is_none()
            && is_within_thumbnail_limit(item.size_bytes)
        {
            if let Some(path) = item.path.clone() {
                spawn_thumbnail_generation(app.clone(), item.id.clone(), path);
            }
        }
    }
}

pub fn spawn_thumbnail_generation(app: AppHandle, item_id: String, path: PathBuf) {
    tauri::async_runtime::spawn(async move {
        let result = tokio::task::spawn_blocking(move || generate_thumbnail_data_url(&path)).await;
        if let Ok(Some(data_url)) = result {
            let state = app.state::<AppState>();
            if state.set_thumbnail(&item_id, data_url) {
                let updated = state.get_items();
                emit_shelf_updated(&app, &updated);
            }
        }
    });
}

fn generate_thumbnail_data_url(path: &PathBuf) -> Option<String> {
    let size_bytes = std::fs::metadata(path).ok()?.len();
    if !is_within_thumbnail_limit(size_bytes) {
        return None;
    }

    let img = image::open(path).ok()?;
    let thumb = img.thumbnail(144, 144);

    let has_alpha = matches!(
        thumb.color(),
        ColorType::Rgba8 | ColorType::La8 | ColorType::Rgba16 | ColorType::La16 | ColorType::Rgba32F
    );

    let mut buf = Cursor::new(Vec::new());
    let mime = if has_alpha {
        thumb.write_to(&mut buf, ImageFormat::Png).ok()?;
        "image/png"
    } else {
        thumb
            .to_rgb8()
            .write_to(&mut buf, ImageFormat::Jpeg)
            .ok()?;
        "image/jpeg"
    };

    let encoded = BASE64.encode(buf.into_inner());
    Some(format!("data:{};base64,{}", mime, encoded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_thumbnail_size_limit_25mb() {
        assert!(!is_within_thumbnail_limit(0));
        assert!(is_within_thumbnail_limit(1024));
        assert!(is_within_thumbnail_limit(MAX_THUMBNAIL_BYTES));
        assert!(!is_within_thumbnail_limit(MAX_THUMBNAIL_BYTES + 1));
    }
}
