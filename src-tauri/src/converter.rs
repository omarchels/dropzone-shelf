use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Utc;
use image::ImageEncoder;
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};
use tauri::{AppHandle, State};
use uuid::Uuid;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::{AppError, AppResult};
use crate::ocr::ComMtaGuard;
use crate::state::{emit_shelf_updated, emit_toast, AppState, ShelfItem, ShelfItemKind};
use crate::thumbnails;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_PDF_RENDER_PAGES: u32 = 30;
const MAX_IMAGE_PDF_PT: f32 = 842.0;

fn select_items(state: &AppState, item_ids: &[String]) -> Vec<ShelfItem> {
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

pub fn images_to_pdf_core(temp_dir: &Path, sources: Vec<PathBuf>) -> AppResult<(PathBuf, usize)> {
    if sources.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите хотя бы одно изображение".into(),
        ));
    }

    let out_dir = temp_dir.join("converted");
    fs::create_dir_all(&out_dir)?;

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut page_ids = Vec::new();

    for src in sources {
        if !src.exists() {
            continue;
        }
        let img = image::open(&src)?;
        let rgb = img.to_rgb8();
        let width = rgb.width();
        let height = rgb.height();
        if width == 0 || height == 0 {
            continue;
        }

        let mut jpeg_bytes = Vec::new();
        {
            let mut cursor = BufWriter::new(&mut jpeg_bytes);
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, 92);
            encoder.write_image(
                rgb.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgb8,
            )?;
        }

        // Convert pixels at 96 dpi to PDF points (72/96 = 0.75) and fit proportionally within A4 height
        let mut w_pt = width as f32 * 0.75;
        let mut h_pt = height as f32 * 0.75;
        let max_dim = w_pt.max(h_pt);
        if max_dim > MAX_IMAGE_PDF_PT {
            let scale = MAX_IMAGE_PDF_PT / max_dim;
            w_pt *= scale;
            h_pt *= scale;
        }

        let img_stream = Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => width as i64,
                "Height" => height as i64,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
                "Filter" => "DCTDecode",
            },
            jpeg_bytes,
        );
        let img_id = doc.add_object(img_stream);

        let content = Content {
            operations: vec![
                Operation::new("q", vec![]),
                Operation::new(
                    "cm",
                    vec![
                        w_pt.into(),
                        0.into(),
                        0.into(),
                        h_pt.into(),
                        0.into(),
                        0.into(),
                    ],
                ),
                Operation::new("Do", vec![Object::Name(b"Im0".to_vec())]),
                Operation::new("Q", vec![]),
            ],
        };
        let content_bytes = content
            .encode()
            .map_err(|e| AppError::Internal(format!("Ошибка кодирования страницы PDF: {e}")))?;
        let content_id = doc.add_object(Stream::new(dictionary! {}, content_bytes));

        let resources_id = doc.add_object(dictionary! {
            "XObject" => dictionary! {
                "Im0" => img_id,
            },
        });

        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), w_pt.into(), h_pt.into()],
            "Resources" => resources_id,
            "Contents" => content_id,
        });
        page_ids.push(Object::Reference(page_id));
    }

    if page_ids.is_empty() {
        return Err(AppError::InvalidInput(
            "Не удалось обработать выбранные изображения".into(),
        ));
    }

    let page_count = page_ids.len();
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => page_ids,
            "Count" => page_count as i64,
        }),
    );

    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);

    let out_name = format!(
        "Images_{}_{}.pdf",
        Utc::now().format("%Y%m%d_%H%M%S"),
        &Uuid::new_v4().to_string()[..4]
    );
    let out_path = out_dir.join(out_name);
    doc.save(&out_path)?;

    Ok((out_path, page_count))
}

pub fn pdf_to_images_core(
    temp_dir: &Path,
    sources: Vec<PathBuf>,
) -> AppResult<(Vec<PathBuf>, bool)> {
    let _com = ComMtaGuard::init();

    if sources.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите хотя бы один PDF-файл".into(),
        ));
    }

    let out_dir = temp_dir.join("converted");
    fs::create_dir_all(&out_dir)?;

    let mut outputs = Vec::new();
    let mut truncated = false;

    for src in sources {
        if !src.exists() {
            continue;
        }
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "page".to_string());

        let pdf_bytes = fs::read(&src)?;
        let input_stream = InMemoryRandomAccessStream::new()
            .map_err(|e| AppError::Windows(format!("Ошибка потока PDF: {e}")))?;
        let writer = DataWriter::CreateDataWriter(&input_stream)
            .map_err(|e| AppError::Windows(format!("Ошибка записи PDF в поток: {e}")))?;
        writer
            .WriteBytes(&pdf_bytes)
            .map_err(|e| AppError::Windows(format!("Ошибка записи байтов PDF: {e}")))?;
        writer
            .StoreAsync()
            .map_err(|e| AppError::Windows(format!("Ошибка StoreAsync PDF: {e}")))?
            .get()
            .map_err(|e| AppError::Windows(format!("Ошибка ожидания StoreAsync PDF: {e}")))?;
        writer
            .FlushAsync()
            .map_err(|e| AppError::Windows(format!("Ошибка FlushAsync PDF: {e}")))?
            .get()
            .map_err(|e| AppError::Windows(format!("Ошибка ожидания FlushAsync PDF: {e}")))?;
        let _ = writer.DetachStream();
        input_stream
            .Seek(0)
            .map_err(|e| AppError::Windows(format!("Ошибка перемотки PDF-потока: {e}")))?;

        let pdf_doc = PdfDocument::LoadFromStreamAsync(&input_stream)
            .map_err(|e| AppError::Windows(format!("Не удалось открыть PDF в Windows: {e}")))?
            .get()
            .map_err(|e| AppError::Windows(format!("Ошибка загрузки PDF: {e}")))?;

        let total_pages = pdf_doc
            .PageCount()
            .map_err(|e| AppError::Windows(format!("Не удалось узнать число страниц PDF: {e}")))?;

        if total_pages > MAX_PDF_RENDER_PAGES {
            truncated = true;
        }
        let render_count = total_pages.min(MAX_PDF_RENDER_PAGES);

        for idx in 0..render_count {
            let page = pdf_doc
                .GetPage(idx)
                .map_err(|e| AppError::Windows(format!("Ошибка доступа к странице {}: {e}", idx + 1)))?;

            let sz = page.Size().map_err(|e| {
                AppError::Windows(format!("Ошибка размера страницы {}: {e}", idx + 1))
            })?;

            let mut target_w = (sz.Width * 2.0).max(1.0);
            let mut target_h = (sz.Height * 2.0).max(1.0);
            let max_side = target_w.max(target_h);
            if max_side > 2200.0 {
                let s = 2200.0 / max_side;
                target_w *= s;
                target_h *= s;
            }

            let opts = PdfPageRenderOptions::new()
                .map_err(|e| AppError::Windows(format!("Ошибка опций рендера PDF: {e}")))?;
            let _ = opts.SetDestinationWidth(target_w.round() as u32);
            let _ = opts.SetDestinationHeight(target_h.round() as u32);

            let out_stream = InMemoryRandomAccessStream::new()
                .map_err(|e| AppError::Windows(format!("Ошибка выходного потока PNG: {e}")))?;
            page.RenderWithOptionsToStreamAsync(&out_stream, &opts)
                .map_err(|e| AppError::Windows(format!("Ошибка рендера страницы {}: {e}", idx + 1)))?
                .get()
                .map_err(|e| AppError::Windows(format!("Ошибка ожидания рендера PDF: {e}")))?;

            let size_u64 = out_stream
                .Size()
                .map_err(|e| AppError::Windows(format!("Ошибка размера PNG-потока: {e}")))?;
            if size_u64 == 0 || size_u64 > u32::MAX as u64 {
                continue;
            }

            let in_stream = out_stream
                .GetInputStreamAt(0)
                .map_err(|e| AppError::Windows(format!("Ошибка чтения PNG-потока: {e}")))?;
            let reader = DataReader::CreateDataReader(&in_stream)
                .map_err(|e| AppError::Windows(format!("Ошибка DataReader PNG: {e}")))?;
            reader
                .LoadAsync(size_u64 as u32)
                .map_err(|e| AppError::Windows(format!("Ошибка LoadAsync PNG: {e}")))?
                .get()
                .map_err(|e| AppError::Windows(format!("Ошибка ожидания LoadAsync PNG: {e}")))?;
            let mut png_bytes = vec![0u8; size_u64 as usize];
            reader
                .ReadBytes(&mut png_bytes)
                .map_err(|e| AppError::Windows(format!("Ошибка ReadBytes PNG: {e}")))?;
            let _ = reader.DetachStream();

            let out_path = unique_child_path(&out_dir, &format!("{stem}_p{:02}", idx + 1), "png");
            fs::write(&out_path, &png_bytes)?;
            outputs.push(out_path);
        }
    }

    if outputs.is_empty() {
        return Err(AppError::InvalidInput(
            "Не удалось извлечь страницы из PDF".into(),
        ));
    }

    Ok((outputs, truncated))
}

#[derive(Debug, Clone, Copy)]
enum OfficeComMode {
    DocxToPdf,
    PdfToDocx,
    PptxToPdf,
}

fn find_libreoffice() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
    ];
    for path in candidates {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }

    let output = Command::new("where.exe")
        .arg("soffice")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn run_ms_office_com(src: &Path, dst: &Path, mode: OfficeComMode) -> AppResult<()> {
    let script = match mode {
        OfficeComMode::DocxToPdf => {
            "$ErrorActionPreference='Stop'; $app=$null; $doc=$null; try { $app=New-Object -ComObject Word.Application; $app.Visible=$false; $app.DisplayAlerts=0; $doc=$app.Documents.Open($env:DZ_SRC, $false, $true); $doc.SaveAs2($env:DZ_DST, 17); } finally { if ($doc) { $doc.Close($false) | Out-Null }; if ($app) { $app.Quit() | Out-Null } }"
        }
        OfficeComMode::PdfToDocx => {
            "$ErrorActionPreference='Stop'; $app=$null; $doc=$null; try { $app=New-Object -ComObject Word.Application; $app.Visible=$false; $app.DisplayAlerts=0; $doc=$app.Documents.Open($env:DZ_SRC, $false, $true); $doc.SaveAs2($env:DZ_DST, 16); } finally { if ($doc) { $doc.Close($false) | Out-Null }; if ($app) { $app.Quit() | Out-Null } }"
        }
        OfficeComMode::PptxToPdf => {
            "$ErrorActionPreference='Stop'; $app=$null; $pres=$null; try { $app=New-Object -ComObject PowerPoint.Application; $pres=$app.Presentations.Open($env:DZ_SRC, -1, 0, 0); $pres.SaveAs($env:DZ_DST, 32); } finally { if ($pres) { $pres.Close() | Out-Null }; if ($app) { $app.Quit() | Out-Null } }"
        }
    };

    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .env("DZ_SRC", src)
        .env("DZ_DST", dst)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| AppError::Internal(format!("Ошибка запуска PowerShell COM: {e}")))?;

    if output.status.success() && dst.exists() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(AppError::Internal(format!(
            "Microsoft Office COM недоступен: {}",
            stderr.trim()
        )))
    }
}

fn run_libreoffice_convert(
    soffice: &Path,
    src: &Path,
    out_dir: &Path,
    target_ext: &str,
    infilter: Option<&str>,
) -> AppResult<PathBuf> {
    let profile_dir = out_dir.join(format!("lo_profile_{}", &Uuid::new_v4().to_string()[..8]));
    let _ = fs::create_dir_all(&profile_dir);
    let profile_url = format!(
        "file:///{}",
        profile_dir.to_string_lossy().replace('\\', "/")
    );

    let mut cmd = Command::new(soffice);
    cmd.arg(format!("-env:UserInstallation={profile_url}"));
    cmd.arg("--headless");
    if let Some(filter) = infilter {
        cmd.arg(format!("--infilter={filter}"));
    }
    cmd.args(["--convert-to", target_ext, "--outdir"]);
    cmd.arg(out_dir);
    cmd.arg(src);
    cmd.creation_flags(CREATE_NO_WINDOW);

    let status = cmd
        .status()
        .map_err(|e| AppError::Internal(format!("Ошибка запуска LibreOffice: {e}")))?;
    let _ = fs::remove_dir_all(&profile_dir);

    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "converted".to_string());
    let expected = out_dir.join(format!("{stem}.{target_ext}"));

    if status.success() && expected.exists() {
        Ok(expected)
    } else {
        Err(AppError::Internal(
            "LibreOffice не смог сконвертировать файл".into(),
        ))
    }
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && !matches!(c, '\n' | '\r' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

pub fn pdf_to_docx_fallback_core(src: &Path, dst: &Path) -> AppResult<()> {
    let doc = Document::load(src)?;
    let pages = doc.get_pages();
    if pages.is_empty() {
        return Err(AppError::InvalidInput("PDF не содержит страниц".into()));
    }

    let mut body_xml = String::new();
    let total = pages.len();
    for (idx, (&page_num, _)) in pages.iter().enumerate() {
        let raw_text = doc.extract_text(&[page_num]).unwrap_or_default();
        let lines: Vec<&str> = raw_text.lines().collect();
        if lines.is_empty() {
            body_xml.push_str("<w:p><w:r><w:t></w:t></w:r></w:p>");
        } else {
            for line in lines {
                let escaped = xml_escape(line);
                body_xml.push_str("<w:p><w:r><w:t xml:space=\"preserve\">");
                body_xml.push_str(&escaped);
                body_xml.push_str("</w:t></w:r></w:p>");
            }
        }
        if idx + 1 < total {
            body_xml.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
        }
    }

    let document_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:body>{body_xml}<w:sectPr/></w:body></w:document>"
    );

    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
</Types>";

    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
</Relationships>";

    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }

    let file = File::create(dst)?;
    let mut writer = ZipWriter::new(BufWriter::new(file));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    writer.start_file("[Content_Types].xml", opts)?;
    writer.write_all(content_types.as_bytes())?;

    writer.start_file("_rels/.rels", opts)?;
    writer.write_all(root_rels.as_bytes())?;

    writer.start_file("word/document.xml", opts)?;
    writer.write_all(document_xml.as_bytes())?;

    writer.finish()?;
    Ok(())
}

pub fn convert_office_core(
    temp_dir: &Path,
    sources: Vec<PathBuf>,
    target_format: &str,
) -> AppResult<(Vec<PathBuf>, bool)> {
    let target = target_format.trim().to_ascii_lowercase();
    if target != "pdf" && target != "docx" {
        return Err(AppError::InvalidInput(format!(
            "Неподдерживаемый целевой формат: {target_format}"
        )));
    }

    let out_dir = temp_dir.join("converted");
    fs::create_dir_all(&out_dir)?;

    let libreoffice = find_libreoffice();
    let mut outputs = Vec::new();
    let mut used_fallback = false;

    for src in sources {
        if !src.exists() {
            continue;
        }
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "document".to_string());
        let ext = src
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();

        match (ext.as_str(), target.as_str()) {
            ("docx" | "doc", "pdf") => {
                let dst = unique_child_path(&out_dir, &stem, "pdf");
                if run_ms_office_com(&src, &dst, OfficeComMode::DocxToPdf).is_ok() {
                    outputs.push(dst);
                } else if let Some(ref soffice) = libreoffice {
                    let lo_dir = out_dir.join(format!("lo_{}", &Uuid::new_v4().to_string()[..6]));
                    fs::create_dir_all(&lo_dir)?;
                    let converted = run_libreoffice_convert(soffice, &src, &lo_dir, "pdf", None)?;
                    fs::rename(&converted, &dst).or_else(|_| fs::copy(&converted, &dst).map(|_| ()))?;
                    let _ = fs::remove_dir_all(&lo_dir);
                    outputs.push(dst);
                } else {
                    return Err(AppError::InvalidInput(
                        "Для конвертации DOCX → PDF установите Microsoft Office или LibreOffice"
                            .into(),
                    ));
                }
            }
            ("pptx" | "ppt", "pdf") => {
                let dst = unique_child_path(&out_dir, &stem, "pdf");
                if run_ms_office_com(&src, &dst, OfficeComMode::PptxToPdf).is_ok() {
                    outputs.push(dst);
                } else if let Some(ref soffice) = libreoffice {
                    let lo_dir = out_dir.join(format!("lo_{}", &Uuid::new_v4().to_string()[..6]));
                    fs::create_dir_all(&lo_dir)?;
                    let converted = run_libreoffice_convert(soffice, &src, &lo_dir, "pdf", None)?;
                    fs::rename(&converted, &dst).or_else(|_| fs::copy(&converted, &dst).map(|_| ()))?;
                    let _ = fs::remove_dir_all(&lo_dir);
                    outputs.push(dst);
                } else {
                    return Err(AppError::InvalidInput(
                        "Для конвертации PPTX → PDF установите Microsoft Office или LibreOffice"
                            .into(),
                    ));
                }
            }
            ("pdf", "docx") => {
                let dst = unique_child_path(&out_dir, &stem, "docx");
                if run_ms_office_com(&src, &dst, OfficeComMode::PdfToDocx).is_ok() {
                    outputs.push(dst);
                } else if let Some(ref soffice) = libreoffice {
                    let lo_dir = out_dir.join(format!("lo_{}", &Uuid::new_v4().to_string()[..6]));
                    fs::create_dir_all(&lo_dir)?;
                    match run_libreoffice_convert(
                        soffice,
                        &src,
                        &lo_dir,
                        "docx",
                        Some("writer_pdf_import"),
                    ) {
                        Ok(converted) => {
                            fs::rename(&converted, &dst)
                                .or_else(|_| fs::copy(&converted, &dst).map(|_| ()))?;
                            let _ = fs::remove_dir_all(&lo_dir);
                            outputs.push(dst);
                        }
                        Err(_) => {
                            let _ = fs::remove_dir_all(&lo_dir);
                            pdf_to_docx_fallback_core(&src, &dst)?;
                            used_fallback = true;
                            outputs.push(dst);
                        }
                    }
                } else {
                    pdf_to_docx_fallback_core(&src, &dst)?;
                    used_fallback = true;
                    outputs.push(dst);
                }
            }
            _ => continue,
        }
    }

    if outputs.is_empty() {
        return Err(AppError::InvalidInput(
            "Нет подходящих файлов для выбранной конвертации".into(),
        ));
    }

    Ok((outputs, used_fallback))
}

#[tauri::command]
pub async fn quick_images_to_pdf(
    app: AppHandle,
    state: State<'_, AppState>,
    item_ids: Vec<String>,
) -> AppResult<ShelfItem> {
    let targets = select_items(&state, &item_ids);
    let image_paths: Vec<PathBuf> = targets
        .into_iter()
        .filter(|i| i.kind == ShelfItemKind::Image)
        .filter_map(|i| i.path)
        .filter(|p| p.exists())
        .collect();

    if image_paths.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите хотя бы одно изображение".into(),
        ));
    }

    let temp_dir = state.temp_dir.clone();
    let (pdf_path, page_count) =
        tokio::task::spawn_blocking(move || images_to_pdf_core(&temp_dir, image_paths))
            .await
            .map_err(|e| AppError::Internal(format!("Сбой фоновой задачи: {e}")))??;

    let added = state.add_paths_items(vec![pdf_path], true);
    let created = added
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Internal("Не удалось добавить PDF на полку".into()))?;

    emit_shelf_updated(&app, &state.get_items());
    emit_toast(
        &app,
        "success",
        format!("PDF создан из {page_count} изображений"),
    );
    Ok(created)
}

#[tauri::command]
pub async fn quick_pdf_to_images(
    app: AppHandle,
    state: State<'_, AppState>,
    item_ids: Vec<String>,
) -> AppResult<Vec<ShelfItem>> {
    let targets = select_items(&state, &item_ids);
    let pdf_paths: Vec<PathBuf> = targets
        .into_iter()
        .filter(|i| i.kind == ShelfItemKind::Pdf)
        .filter_map(|i| i.path)
        .filter(|p| p.exists())
        .collect();

    if pdf_paths.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите хотя бы один PDF-файл".into(),
        ));
    }

    let temp_dir = state.temp_dir.clone();
    let (png_paths, truncated) =
        tokio::task::spawn_blocking(move || pdf_to_images_core(&temp_dir, pdf_paths))
            .await
            .map_err(|e| AppError::Internal(format!("Сбой фоновой задачи: {e}")))??;

    let added = state.add_paths_items(png_paths, true);
    thumbnails::spawn_thumbnails_for_items(&app, &added);
    emit_shelf_updated(&app, &state.get_items());

    let msg = if truncated {
        format!(
            "Извлечено страниц в PNG: {} (лимит {MAX_PDF_RENDER_PAGES} стр./PDF)",
            added.len()
        )
    } else {
        format!("Извлечено страниц в PNG: {}", added.len())
    };
    emit_toast(&app, "success", msg);
    Ok(added)
}

#[tauri::command]
pub async fn quick_convert_office(
    app: AppHandle,
    state: State<'_, AppState>,
    item_ids: Vec<String>,
    target_format: String,
) -> AppResult<Vec<ShelfItem>> {
    let targets = select_items(&state, &item_ids);
    let paths: Vec<PathBuf> = targets
        .into_iter()
        .filter_map(|i| i.path)
        .filter(|p| p.exists())
        .collect();

    if paths.is_empty() {
        return Err(AppError::InvalidInput(
            "Выберите файлы для конвертации".into(),
        ));
    }

    let temp_dir = state.temp_dir.clone();
    let fmt_clone = target_format.clone();
    let (out_paths, used_fallback) =
        tokio::task::spawn_blocking(move || convert_office_core(&temp_dir, paths, &fmt_clone))
            .await
            .map_err(|e| AppError::Internal(format!("Сбой фоновой задачи: {e}")))??;

    let added = state.add_paths_items(out_paths, true);
    emit_shelf_updated(&app, &state.get_items());

    let msg = if used_fallback {
        "PDF → DOCX (базовое извлечение текста; для вёрстки нужен Office/LibreOffice)".to_string()
    } else {
        format!(
            "Сконвертировано в {}: {}",
            target_format.to_ascii_uppercase(),
            added.len()
        )
    };
    emit_toast(&app, "success", msg);
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use std::io::Read;
    use zip::ZipArchive;

    #[test]
    fn test_images_to_pdf() {
        let base = std::env::temp_dir().join(format!("dz_img2pdf_{}", Uuid::new_v4()));
        let out_dir = base.join("out");
        fs::create_dir_all(&out_dir).unwrap();

        let p1 = base.join("one.png");
        let p2 = base.join("two.png");
        let img1: ImageBuffer<Rgb<u8>, Vec<u8>> =
            ImageBuffer::from_fn(40, 30, |x, y| Rgb([x as u8 * 5, y as u8 * 6, 120]));
        let img2: ImageBuffer<Rgb<u8>, Vec<u8>> =
            ImageBuffer::from_fn(60, 80, |x, y| Rgb([20, x as u8 * 3, y as u8 * 2]));
        img1.save(&p1).unwrap();
        img2.save(&p2).unwrap();

        let (pdf_path, pages) = images_to_pdf_core(&out_dir, vec![p1, p2]).unwrap();
        assert_eq!(pages, 2);
        assert!(pdf_path.exists());

        let loaded = Document::load(&pdf_path).unwrap();
        assert_eq!(loaded.get_pages().len(), 2);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_pdf_to_docx_fallback() {
        let base = std::env::temp_dir().join(format!("dz_pdf2docx_{}", Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();

        let pdf_path = base.join("sample.pdf");
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 14.into()]),
                Operation::new("Td", vec![72.into(), 720.into()]),
                Operation::new("Tj", vec![Object::string_literal("Hello DropZone")]),
                Operation::new("ET", vec![]),
            ],
        };
        let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Resources" => resources_id,
            "Contents" => content_id,
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.save(&pdf_path).unwrap();

        let docx_path = base.join("sample.docx");
        pdf_to_docx_fallback_core(&pdf_path, &docx_path).unwrap();
        assert!(docx_path.exists());

        let mut zip = ZipArchive::new(File::open(&docx_path).unwrap()).unwrap();
        assert!(zip.by_name("[Content_Types].xml").is_ok());
        assert!(zip.by_name("_rels/.rels").is_ok());
        let mut doc_xml = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut doc_xml)
            .unwrap();
        assert!(doc_xml.contains("Hello DropZone"));

        let _ = fs::remove_dir_all(&base);
    }
}
