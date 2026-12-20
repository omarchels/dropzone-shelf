use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use chrono::Utc;
use image::ImageEncoder;
use lopdf::{Dictionary, Document, Object, ObjectId};
use tauri::{AppHandle, State};
use uuid::Uuid;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::{AppError, AppResult};
use crate::outbound_drag::materialize_item_path;
use crate::state::{emit_shelf_updated, emit_toast, AppState, ShelfItem, ShelfItemKind};
use crate::thumbnails;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageOutputFormat {
    Webp,
    Jpeg,
}

impl ImageOutputFormat {
    pub fn parse(raw: &str) -> AppResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "webp" => Ok(Self::Webp),
            "jpeg" | "jpg" => Ok(Self::Jpeg),
            other => Err(AppError::InvalidInput(format!(
                "Неподдерживаемый формат изображения: {other}"
            ))),
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Webp => "webp",
            Self::Jpeg => "jpg",
        }
    }
}

fn select_target_items(state: &AppState, item_ids: &[String]) -> Vec<ShelfItem> {
    let all = state.get_items();
    if item_ids.is_empty() {
        return all;
    }
    let id_set: HashSet<&str> = item_ids.iter().map(String::as_str).collect();
    all.into_iter()
        .filter(|item| id_set.contains(item.id.as_str()))
        .collect()
}

fn unique_child_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let candidate = dir.join(format!("{stem}.{ext}"));
    if !candidate.exists() {
        return candidate;
    }
    for n in 2..10_000 {
        let next = dir.join(format!("{stem}_{n}.{ext}"));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}_{}.{}", &Uuid::new_v4().to_string()[..6], ext))
}

fn unique_entry_name(used: &mut HashSet<String>, base_name: &str, is_dir: bool) -> String {
    if used.insert(base_name.to_string()) {
        return base_name.to_string();
    }

    let (stem, ext) = if is_dir {
        (base_name, "")
    } else if let Some((s, e)) = base_name.rsplit_once('.') {
        (s, e)
    } else {
        (base_name, "")
    };

    for idx in 2..10_000 {
        let candidate = if ext.is_empty() {
            format!("{stem}_{idx}")
        } else {
            format!("{stem}_{idx}.{ext}")
        };
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    base_name.to_string()
}

pub fn zip_items_core(
    temp_dir: &Path,
    sources: Vec<PathBuf>,
    prefix: &str,
) -> AppResult<PathBuf> {
    if sources.is_empty() {
        return Err(AppError::InvalidInput(
            "Нет элементов для упаковки в ZIP".into(),
        ));
    }

    fs::create_dir_all(temp_dir)?;
    let out_name = format!(
        "{}_{}_{}.zip",
        prefix,
        Utc::now().format("%Y%m%d_%H%M%S"),
        &Uuid::new_v4().to_string()[..4]
    );
    let out_path = temp_dir.join(out_name);

    let file = File::create(&out_path)?;
    let mut writer = ZipWriter::new(BufWriter::new(file));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut used_roots = HashSet::new();

    for src in sources {
        if !src.exists() {
            continue;
        }
        let raw_name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "item".to_string());

        let is_dir = src.is_dir();
        let root_name = unique_entry_name(&mut used_roots, &raw_name, is_dir);

        if is_dir {
            writer.add_directory(&format!("{root_name}/"), options)?;
            for entry in WalkDir::new(&src).min_depth(1) {
                let entry = entry.map_err(|e| {
                    AppError::Io(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        e.to_string(),
                    ))
                })?;
                let rel = entry.path().strip_prefix(&src).map_err(|e| {
                    AppError::Internal(format!("Ошибка пути в архиве: {e}"))
                })?;
                let rel_slash = rel.to_string_lossy().replace('\\', "/");
                let archive_path = format!("{root_name}/{rel_slash}");

                if entry.file_type().is_dir() {
                    writer.add_directory(&format!("{archive_path}/"), options)?;
                } else if entry.file_type().is_file() {
                    writer.start_file(&archive_path, options)?;
                    let mut src_file = File::open(entry.path())?;
                    std::io::copy(&mut src_file, &mut writer)?;
                }
            }
        } else {
            writer.start_file(&root_name, options)?;
            let mut src_file = File::open(&src)?;
            std::io::copy(&mut src_file, &mut writer)?;
        }
    }

    writer.finish()?;
    Ok(out_path)
}

pub fn compress_images_core(
    temp_dir: &Path,
    sources: Vec<PathBuf>,
    format: ImageOutputFormat,
    quality: u8,
) -> AppResult<Vec<(PathBuf, u64, u64)>> {
    if sources.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите хотя бы одно изображение".into(),
        ));
    }

    let clamped_q = quality.clamp(1, 100);
    let out_dir = temp_dir.join("compressed");
    fs::create_dir_all(&out_dir)?;

    let mut results = Vec::new();
    for src in sources {
        if !src.exists() {
            continue;
        }
        let before_bytes = fs::metadata(&src)?.len();
        let img = image::open(&src)?;
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "image".to_string());
        let out_stem = format!("{stem}_q{clamped_q}");
        let out_path = unique_child_path(&out_dir, &out_stem, format.extension());

        match format {
            ImageOutputFormat::Webp => {
                let encoded = if img.color().has_alpha() {
                    let rgba = img.to_rgba8();
                    webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height())
                        .encode(clamped_q as f32)
                } else {
                    let rgb = img.to_rgb8();
                    webp::Encoder::from_rgb(rgb.as_raw(), rgb.width(), rgb.height())
                        .encode(clamped_q as f32)
                };
                fs::write(&out_path, &*encoded)?;
            }
            ImageOutputFormat::Jpeg => {
                let rgb = img.to_rgb8();
                let file = File::create(&out_path)?;
                let mut writer = BufWriter::new(file);
                let encoder =
                    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, clamped_q);
                encoder.write_image(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )?;
            }
        }

        let after_bytes = fs::metadata(&out_path)?.len();
        results.push((out_path, before_bytes, after_bytes));
    }

    if results.is_empty() {
        return Err(AppError::NotFound(
            "Изображения не найдены на диске".into(),
        ));
    }

    Ok(results)
}

pub fn merge_pdfs_core(temp_dir: &Path, sources: Vec<PathBuf>) -> AppResult<(PathBuf, usize)> {
    if sources.len() < 2 {
        return Err(AppError::InvalidInput(
            "Для склейки выберите минимум 2 PDF-файла".into(),
        ));
    }

    fs::create_dir_all(temp_dir)?;

    let mut max_id: u32 = 1;
    let mut collected_pages: Vec<(ObjectId, Dictionary)> = Vec::new();
    let mut merged_objects: BTreeMap<ObjectId, Object> = BTreeMap::new();

    for path in sources {
        let mut doc = Document::load(&path)?;
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;

        let pages = doc.get_pages();
        for (_page_num, page_id) in pages {
            let Ok(page_dict) = doc.get_dictionary(page_id).cloned() else {
                continue;
            };
            let mut updated_dict = page_dict;
            for key in [b"Resources".as_slice(), b"MediaBox", b"CropBox", b"Rotate"] {
                if !updated_dict.has(key) {
                    if let Some(inherited) = find_inherited_attr(&doc, page_id, key) {
                        updated_dict.set(key.to_vec(), inherited);
                    }
                }
            }
            collected_pages.push((page_id, updated_dict));
        }

        for (obj_id, obj) in doc.objects {
            if is_catalog_or_pages(&obj) {
                continue;
            }
            merged_objects.insert(obj_id, obj);
        }
    }

    if collected_pages.is_empty() {
        return Err(AppError::InvalidInput(
            "Выбранные PDF-файлы не содержат страниц".into(),
        ));
    }

    let mut result_doc = Document::with_version("1.5");
    result_doc.max_id = max_id;

    let catalog_id = result_doc.new_object_id();
    let pages_id = result_doc.new_object_id();

    result_doc.objects.extend(merged_objects);

    let mut kids = Vec::with_capacity(collected_pages.len());
    for (page_id, mut page_dict) in collected_pages {
        page_dict.set("Parent", Object::Reference(pages_id));
        result_doc
            .objects
            .insert(page_id, Object::Dictionary(page_dict));
        kids.push(Object::Reference(page_id));
    }

    let page_count = kids.len();
    let mut pages_dict = Dictionary::new();
    pages_dict.set("Type", Object::Name(b"Pages".to_vec()));
    pages_dict.set("Kids", Object::Array(kids));
    pages_dict.set("Count", Object::Integer(page_count as i64));
    result_doc
        .objects
        .insert(pages_id, Object::Dictionary(pages_dict));

    let mut catalog_dict = Dictionary::new();
    catalog_dict.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog_dict.set("Pages", Object::Reference(pages_id));
    result_doc
        .objects
        .insert(catalog_id, Object::Dictionary(catalog_dict));

    result_doc
        .trailer
        .set("Root", Object::Reference(catalog_id));

    let out_name = format!(
        "Merged_{}_{}.pdf",
        Utc::now().format("%Y%m%d_%H%M%S"),
        &Uuid::new_v4().to_string()[..4]
    );
    let out_path = temp_dir.join(out_name);
    result_doc.save(&out_path)?;

    Ok((out_path, page_count))
}

fn find_inherited_attr(doc: &Document, start_page_id: ObjectId, key: &[u8]) -> Option<Object> {
    let mut current_id = start_page_id;
    for _ in 0..32 {
        let dict = doc.get_dictionary(current_id).ok()?;
        if let Ok(val) = dict.get(key) {
            return Some(val.clone());
        }
        let parent_ref = dict.get(b"Parent").ok()?;
        current_id = parent_ref.as_reference().ok()?;
    }
    None
}

fn is_catalog_or_pages(obj: &Object) -> bool {
    let Ok(dict) = obj.as_dict() else {
        return false;
    };
    let Ok(type_name) = dict.get(b"Type").and_then(|o| o.as_name()) else {
        return false;
    };
    type_name == b"Catalog" || type_name == b"Pages"
}

#[tauri::command]
pub async fn quick_zip(
    app: AppHandle,
    state: State<'_, AppState>,
    item_ids: Vec<String>,
) -> AppResult<ShelfItem> {
    let targets = select_target_items(&state, &item_ids);
    if targets.is_empty() {
        return Err(AppError::InvalidInput(
            "На полке нет элементов для упаковки".into(),
        ));
    }

    let had_unmaterialized = targets.iter().any(|i| i.path.is_none());
    let mut sources = Vec::new();
    for item in &targets {
        if let Ok(path) = materialize_item_path(&state, &item.id) {
            if path.exists() {
                sources.push(path);
            }
        }
    }

    if sources.is_empty() {
        return Err(AppError::NotFound(
            "Нет доступных файлов для упаковки в ZIP".into(),
        ));
    }

    let temp_dir = state.temp_dir.clone();
    let zip_path =
        tokio::task::spawn_blocking(move || zip_items_core(&temp_dir, sources, "DropZone"))
            .await
            .map_err(|e| AppError::Internal(format!("Сбой фоновой задачи: {e}")))??;

    let added = state.add_paths_items(vec![zip_path], true);
    let created = added
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Internal("Не удалось добавить ZIP на полку".into()))?;

    if had_unmaterialized || !created.id.is_empty() {
        emit_shelf_updated(&app, &state.get_items());
    }
    emit_toast(
        &app,
        "success",
        format!("ZIP создан: {}", created.name),
    );
    Ok(created)
}

#[tauri::command]
pub async fn quick_compress_images(
    app: AppHandle,
    state: State<'_, AppState>,
    item_ids: Vec<String>,
    format: String,
    quality: u8,
) -> AppResult<Vec<ShelfItem>> {
    let out_fmt = ImageOutputFormat::parse(&format)?;
    let targets = select_target_items(&state, &item_ids);
    let image_paths: Vec<PathBuf> = targets
        .into_iter()
        .filter(|i| i.kind == ShelfItemKind::Image)
        .filter_map(|i| i.path)
        .filter(|p| p.exists())
        .collect();

    if image_paths.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите хотя бы одно изображение на полке".into(),
        ));
    }

    let temp_dir = state.temp_dir.clone();
    let compressed = tokio::task::spawn_blocking(move || {
        compress_images_core(&temp_dir, image_paths, out_fmt, quality)
    })
    .await
    .map_err(|e| AppError::Internal(format!("Сбой фоновой задачи: {e}")))??;

    let total_before: u64 = compressed.iter().map(|(_, b, _)| *b).sum();
    let total_after: u64 = compressed.iter().map(|(_, _, a)| *a).sum();
    let out_paths: Vec<PathBuf> = compressed.into_iter().map(|(p, _, _)| p).collect();

    let added = state.add_paths_items(out_paths, true);
    thumbnails::spawn_thumbnails_for_items(&app, &added);
    emit_shelf_updated(&app, &state.get_items());

    let msg = if total_before > 0 && total_after < total_before {
        let saved_pct = ((total_before - total_after) as f64 / total_before as f64 * 100.0).round() as u64;
        format!(
            "Сжато изображений: {} (−{}%)",
            added.len(),
            saved_pct
        )
    } else {
        format!("Сжато изображений: {}", added.len())
    };
    emit_toast(&app, "success", msg);

    Ok(added)
}

pub fn strip_metadata_core(temp_dir: &Path, sources: Vec<PathBuf>) -> AppResult<Vec<PathBuf>> {
    if sources.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите хотя бы одно изображение или PDF".into(),
        ));
    }

    let out_dir = temp_dir.join("clean");
    fs::create_dir_all(&out_dir)?;

    let mut outputs = Vec::new();
    for src in sources {
        if !src.exists() {
            continue;
        }
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "file".to_string());
        let ext = src
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();

        match ext.as_str() {
            "pdf" => {
                let mut doc = Document::load(&src)?;
                if let Ok(Object::Reference(info_id)) = doc.trailer.get(b"Info").cloned() {
                    doc.objects.remove(&info_id);
                }
                doc.trailer.remove(b"Info");

                if let Ok(root_id) = doc.trailer.get(b"Root").and_then(|o| o.as_reference()) {
                    let meta_ref = doc
                        .get_dictionary(root_id)
                        .ok()
                        .and_then(|d| d.get(b"Metadata").ok())
                        .and_then(|o| o.as_reference().ok());
                    if let Some(meta_id) = meta_ref {
                        doc.objects.remove(&meta_id);
                    }
                    if let Ok(catalog) = doc.get_dictionary_mut(root_id) {
                        catalog.remove(b"Metadata");
                    }
                }

                let out_path = unique_child_path(&out_dir, &format!("{stem}_clean"), "pdf");
                doc.save(&out_path)?;
                outputs.push(out_path);
            }
            "jpg" | "jpeg" => {
                let img = image::open(&src)?;
                let rgb = img.to_rgb8();
                let out_path = unique_child_path(&out_dir, &format!("{stem}_clean"), "jpg");
                let file = File::create(&out_path)?;
                let mut writer = BufWriter::new(file);
                let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 95);
                encoder.write_image(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )?;
                outputs.push(out_path);
            }
            "webp" => {
                let img = image::open(&src)?;
                let out_path = unique_child_path(&out_dir, &format!("{stem}_clean"), "webp");
                let encoded = if img.color().has_alpha() {
                    let rgba = img.to_rgba8();
                    webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height())
                        .encode(95.0)
                } else {
                    let rgb = img.to_rgb8();
                    webp::Encoder::from_rgb(rgb.as_raw(), rgb.width(), rgb.height()).encode(95.0)
                };
                fs::write(&out_path, &*encoded)?;
                outputs.push(out_path);
            }
            "png" | "bmp" | "gif" | "tif" | "tiff" => {
                let img = image::open(&src)?;
                let out_path = unique_child_path(&out_dir, &format!("{stem}_clean"), "png");
                let file = File::create(&out_path)?;
                let writer = BufWriter::new(file);
                let encoder = image::codecs::png::PngEncoder::new(writer);
                if img.color().has_alpha() {
                    let rgba = img.to_rgba8();
                    encoder.write_image(
                        rgba.as_raw(),
                        rgba.width(),
                        rgba.height(),
                        image::ExtendedColorType::Rgba8,
                    )?;
                } else {
                    let rgb = img.to_rgb8();
                    encoder.write_image(
                        rgb.as_raw(),
                        rgb.width(),
                        rgb.height(),
                        image::ExtendedColorType::Rgb8,
                    )?;
                }
                outputs.push(out_path);
            }
            _ => continue,
        }
    }

    if outputs.is_empty() {
        return Err(AppError::InvalidInput(
            "Поддерживаются только изображения (JPEG/PNG/WebP) и PDF".into(),
        ));
    }

    Ok(outputs)
}

#[tauri::command]
pub async fn quick_strip_metadata(
    app: AppHandle,
    state: State<'_, AppState>,
    item_ids: Vec<String>,
) -> AppResult<Vec<ShelfItem>> {
    let targets = select_target_items(&state, &item_ids);
    let paths: Vec<PathBuf> = targets
        .into_iter()
        .filter(|i| matches!(i.kind, ShelfItemKind::Image | ShelfItemKind::Pdf))
        .filter_map(|i| i.path)
        .filter(|p| p.exists())
        .collect();

    if paths.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите изображения или PDF для очистки метаданных".into(),
        ));
    }

    let temp_dir = state.temp_dir.clone();
    let cleaned_paths =
        tokio::task::spawn_blocking(move || strip_metadata_core(&temp_dir, paths))
            .await
            .map_err(|e| AppError::Internal(format!("Сбой фоновой задачи: {e}")))??;

    let added = state.add_paths_items(cleaned_paths, true);
    thumbnails::spawn_thumbnails_for_items(&app, &added);
    emit_shelf_updated(&app, &state.get_items());
    emit_toast(
        &app,
        "success",
        format!("Метаданные очищены: {}", added.len()),
    );
    Ok(added)
}

#[tauri::command]
pub async fn quick_merge_pdfs(
    app: AppHandle,
    state: State<'_, AppState>,
    item_ids: Vec<String>,
) -> AppResult<ShelfItem> {
    let targets = select_target_items(&state, &item_ids);
    let pdf_paths: Vec<PathBuf> = targets
        .into_iter()
        .filter(|i| i.kind == ShelfItemKind::Pdf)
        .filter_map(|i| i.path)
        .filter(|p| p.exists())
        .collect();

    if pdf_paths.len() < 2 {
        return Err(AppError::InvalidInput(
            "Выберите минимум 2 PDF-документа для склейки".into(),
        ));
    }

    let temp_dir = state.temp_dir.clone();
    let (merged_path, page_count) =
        tokio::task::spawn_blocking(move || merge_pdfs_core(&temp_dir, pdf_paths))
            .await
            .map_err(|e| AppError::Internal(format!("Сбой фоновой задачи: {e}")))??;

    let added = state.add_paths_items(vec![merged_path], true);
    let created = added
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Internal("Не удалось добавить PDF на полку".into()))?;

    emit_shelf_updated(&app, &state.get_items());
    emit_toast(
        &app,
        "success",
        format!("PDF склеен ({page_count} стр.)"),
    );

    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};
    use lopdf::content::{Content, Operation};
    use lopdf::{dictionary, Stream};
    use std::io::Read;
    use zip::ZipArchive;

    fn create_sample_pdf(path: &Path, label: &str) {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(lopdf::dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(lopdf::dictionary! {
            "Font" => lopdf::dictionary! {
                "F1" => font_id,
            },
        });
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 18.into()]),
                Operation::new("Td", vec![72.into(), 720.into()]),
                Operation::new("Tj", vec![Object::string_literal(label)]),
                Operation::new("ET", vec![]),
            ],
        };
        let content_id = doc.add_object(Stream::new(
            lopdf::dictionary! {},
            content.encode().unwrap(),
        ));
        let page_id = doc.add_object(lopdf::dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Resources" => resources_id,
            "Contents" => content_id,
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(lopdf::dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(lopdf::dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.save(path).unwrap();
    }

    #[test]
    fn test_zip_files_and_folders() {
        let base = std::env::temp_dir().join(format!("dz_zip_test_{}", Uuid::new_v4()));
        let src_dir = base.join("src");
        let sub_dir = src_dir.join("folder");
        let out_dir = base.join("out");
        fs::create_dir_all(&sub_dir).unwrap();

        let f1 = src_dir.join("note.txt");
        let f2 = sub_dir.join("inner.txt");
        fs::write(&f1, b"hello zip").unwrap();
        fs::write(&f2, b"nested file").unwrap();

        let zip_path = zip_items_core(&out_dir, vec![f1, sub_dir], "Test").unwrap();
        assert!(zip_path.exists());

        let mut archive = ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        let mut names = Vec::new();
        for i in 0..archive.len() {
            names.push(archive.by_index(i).unwrap().name().to_string());
        }
        assert!(names.contains(&"note.txt".to_string()));
        assert!(names.contains(&"folder/inner.txt".to_string()));

        let mut contents = String::new();
        archive
            .by_name("folder/inner.txt")
            .unwrap()
            .read_to_string(&mut contents)
            .unwrap();
        assert_eq!(contents, "nested file");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_compress_images_webp_and_jpeg() {
        let base = std::env::temp_dir().join(format!("dz_img_test_{}", Uuid::new_v4()));
        let out_dir = base.join("out");
        fs::create_dir_all(&out_dir).unwrap();

        let png_path = base.join("sample.png");
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_fn(64, 64, |x, y| {
            Rgba([(x * 4) as u8, (y * 4) as u8, 180, 255])
        });
        img.save(&png_path).unwrap();

        let webp_res = compress_images_core(
            &out_dir,
            vec![png_path.clone()],
            ImageOutputFormat::Webp,
            75,
        )
        .unwrap();
        assert_eq!(webp_res.len(), 1);
        assert!(webp_res[0].0.exists());
        assert_eq!(
            webp_res[0].0.extension().and_then(|e| e.to_str()),
            Some("webp")
        );
        assert!(image::open(&webp_res[0].0).is_ok());

        let jpg_res =
            compress_images_core(&out_dir, vec![png_path], ImageOutputFormat::Jpeg, 80).unwrap();
        assert_eq!(jpg_res.len(), 1);
        assert!(jpg_res[0].0.exists());
        assert_eq!(
            jpg_res[0].0.extension().and_then(|e| e.to_str()),
            Some("jpg")
        );
        assert!(image::open(&jpg_res[0].0).is_ok());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_merge_pdfs() {
        let base = std::env::temp_dir().join(format!("dz_pdf_test_{}", Uuid::new_v4()));
        let out_dir = base.join("out");
        fs::create_dir_all(&out_dir).unwrap();

        let p1 = base.join("doc1.pdf");
        let p2 = base.join("doc2.pdf");
        create_sample_pdf(&p1, "Page One");
        create_sample_pdf(&p2, "Page Two");

        let (merged_path, page_count) = merge_pdfs_core(&out_dir, vec![p1, p2]).unwrap();
        assert_eq!(page_count, 2);
        assert!(merged_path.exists());

        let loaded = Document::load(&merged_path).unwrap();
        assert_eq!(loaded.get_pages().len(), 2);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_strip_metadata_image_and_pdf() {
        let base = std::env::temp_dir().join(format!("dz_clean_test_{}", Uuid::new_v4()));
        let out_dir = base.join("out");
        fs::create_dir_all(&out_dir).unwrap();

        // Create PDF with Info dict and Catalog Metadata stream
        let pdf_path = base.join("with_meta.pdf");
        create_sample_pdf(&pdf_path, "Confidential");
        let mut doc = Document::load(&pdf_path).unwrap();
        let info_id = doc.add_object(dictionary! {
            "Author" => Object::string_literal("Alice"),
            "Creator" => Object::string_literal("Word"),
            "Title" => Object::string_literal("Secret"),
        });
        doc.trailer.set("Info", info_id);
        let xmp_id = doc.add_object(Stream::new(dictionary! { "Type" => "Metadata" }, b"<xmp/>".to_vec()));
        let root_id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        doc.get_dictionary_mut(root_id)
            .unwrap()
            .set("Metadata", xmp_id);
        doc.save(&pdf_path).unwrap();

        // Create sample PNG
        let png_path = base.join("photo.png");
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_fn(24, 24, |x, y| Rgba([x as u8 * 8, y as u8 * 8, 90, 255]));
        img.save(&png_path).unwrap();

        let cleaned = strip_metadata_core(&out_dir, vec![pdf_path.clone(), png_path.clone()]).unwrap();
        assert_eq!(cleaned.len(), 2);

        let clean_pdf = Document::load(&cleaned[0]).unwrap();
        assert!(clean_pdf.trailer.get(b"Info").is_err(), "PDF Info must be removed");
        let clean_root_id = clean_pdf.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let clean_root = clean_pdf.get_dictionary(clean_root_id).unwrap();
        assert!(clean_root.get(b"Metadata").is_err(), "PDF Metadata must be removed");

        assert!(image::open(&cleaned[1]).is_ok(), "cleaned PNG must remain valid");
        assert!(pdf_path.exists() && png_path.exists(), "originals must stay untouched");

        let _ = fs::remove_dir_all(&base);
    }
}
