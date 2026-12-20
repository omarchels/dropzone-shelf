use std::io::Cursor;
use std::path::Path;
use std::thread;
use std::time::Duration;

use image::ImageFormat;
use tauri::{AppHandle, State};
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

use crate::error::{AppError, AppResult};
use crate::state::{emit_shelf_updated, emit_toast, AppState, ShelfItem, ShelfItemKind};

const CF_UNICODETEXT_ID: u32 = 13;

pub struct ComMtaGuard(bool);

impl ComMtaGuard {
    pub fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct ClipboardOpenGuard;

impl Drop for ClipboardOpenGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub fn recognize_image_text(path: &Path) -> AppResult<String> {
    let _com = ComMtaGuard::init();

    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    let image_bytes = if ext == "webp" {
        encode_image_as_png_bytes(path)?
    } else {
        std::fs::read(path)?
    };

    match run_winrt_ocr(&image_bytes) {
        Ok(text) => Ok(text),
        Err(first_err) if ext != "webp" => {
            // Fallback: re-encode through `image` crate into PNG for WIC compatibility
            let png_bytes = encode_image_as_png_bytes(path).map_err(|_| first_err)?;
            run_winrt_ocr(&png_bytes)
        }
        Err(err) => Err(err),
    }
}

fn encode_image_as_png_bytes(path: &Path) -> AppResult<Vec<u8>> {
    let img = image::open(path)?;
    let mut cursor = Cursor::new(Vec::new());
    img.write_to(&mut cursor, ImageFormat::Png)?;
    Ok(cursor.into_inner())
}

fn run_winrt_ocr(bytes: &[u8]) -> AppResult<String> {
    let stream = InMemoryRandomAccessStream::new()
        .map_err(|e| AppError::Windows(format!("Ошибка потока OCR: {e}")))?;

    let writer = DataWriter::CreateDataWriter(&stream)
        .map_err(|e| AppError::Windows(format!("Ошибка записи OCR-буфера: {e}")))?;
    writer
        .WriteBytes(bytes)
        .map_err(|e| AppError::Windows(format!("Ошибка передачи байтов в OCR: {e}")))?;
    writer
        .StoreAsync()
        .map_err(|e| AppError::Windows(format!("Ошибка StoreAsync OCR: {e}")))?
        .get()
        .map_err(|e| AppError::Windows(format!("Ошибка ожидания StoreAsync OCR: {e}")))?;
    writer
        .FlushAsync()
        .map_err(|e| AppError::Windows(format!("Ошибка FlushAsync OCR: {e}")))?
        .get()
        .map_err(|e| AppError::Windows(format!("Ошибка ожидания FlushAsync OCR: {e}")))?;
    let _ = writer.DetachStream();

    stream
        .Seek(0)
        .map_err(|e| AppError::Windows(format!("Ошибка перемотки OCR-потока: {e}")))?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| AppError::Windows(format!("Не удалось декодировать изображение: {e}")))?
        .get()
        .map_err(|e| AppError::Windows(format!("Ошибка чтения изображения: {e}")))?;

    let bitmap = decoder
        .GetSoftwareBitmapAsync()
        .map_err(|e| AppError::Windows(format!("Ошибка подготовки битмапа OCR: {e}")))?
        .get()
        .map_err(|e| AppError::Windows(format!("Ошибка ожидания битмапа OCR: {e}")))?;

    let engine = create_ocr_engine()?;

    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| AppError::Windows(format!("Ошибка запуска OCR: {e}")))?
        .get()
        .map_err(|e| AppError::Windows(format!("Ошибка распознавания текста: {e}")))?;

    let mut lines_out = Vec::new();
    if let Ok(lines) = result.Lines() {
        for line in lines {
            if let Ok(t) = line.Text() {
                let s = t.to_string();
                if !s.trim().is_empty() {
                    lines_out.push(s);
                }
            }
        }
    }

    let final_text = if !lines_out.is_empty() {
        lines_out.join("\r\n")
    } else {
        result
            .Text()
            .map(|t| t.to_string())
            .unwrap_or_default()
    };

    let trimmed = final_text.trim().to_string();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "Текст на изображении не обнаружен".into(),
        ));
    }

    Ok(trimmed)
}

fn create_ocr_engine() -> AppResult<OcrEngine> {
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }

    let langs = OcrEngine::AvailableRecognizerLanguages().map_err(|e| {
        AppError::Windows(format!(
            "Не удалось получить список языковых пакетов OCR: {e}"
        ))
    })?;

    let mut fallback_lang = None;
    for lang in langs {
        let tag = lang
            .LanguageTag()
            .map(|s| s.to_string().to_ascii_lowercase())
            .unwrap_or_default();
        if tag.starts_with("ru") || tag.starts_with("en") {
            if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                return Ok(engine);
            }
        }
        if fallback_lang.is_none() {
            fallback_lang = Some(lang);
        }
    }

    if let Some(lang) = fallback_lang {
        if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
            return Ok(engine);
        }
    }

    Err(AppError::Windows(
        "В Windows не установлены языковые пакеты OCR".into(),
    ))
}

pub fn copy_unicode_text_to_clipboard(text: &str) -> AppResult<()> {
    let mut utf16: Vec<u16> = text.encode_utf16().collect();
    utf16.push(0);
    let byte_len = utf16.len() * std::mem::size_of::<u16>();

    unsafe {
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(HWND(std::ptr::null_mut())).is_ok() {
                opened = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        if !opened {
            return Err(AppError::Windows(
                "Не удалось открыть буфер обмена Windows".into(),
            ));
        }
        let _guard = ClipboardOpenGuard;

        if EmptyClipboard().is_err() {
            return Err(AppError::Windows("Не удалось очистить буфер обмена".into()));
        }

        let hglobal: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, byte_len)
            .map_err(|e| AppError::Windows(format!("Ошибка выделения памяти буфера: {e}")))?;

        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            let _ = GlobalFree(hglobal);
            return Err(AppError::Windows(
                "Не удалось заблокировать память буфера обмена".into(),
            ));
        }

        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr as *mut u16, utf16.len());
        let _ = GlobalUnlock(hglobal);

        if SetClipboardData(CF_UNICODETEXT_ID, HANDLE(hglobal.0)).is_err() {
            let _ = GlobalFree(hglobal);
            return Err(AppError::Windows(
                "Не удалось записать текст в буфер обмена".into(),
            ));
        }
    }

    Ok(())
}

#[tauri::command]
pub async fn quick_ocr_image(
    app: AppHandle,
    state: State<'_, AppState>,
    item_id: String,
) -> AppResult<ShelfItem> {
    let target = state
        .get_items()
        .into_iter()
        .find(|i| i.id == item_id && i.kind == ShelfItemKind::Image)
        .ok_or_else(|| AppError::InvalidInput("Выберите изображение для OCR".into()))?;

    let path = target
        .path
        .filter(|p| p.exists())
        .ok_or_else(|| AppError::NotFound("Файл изображения не найден на диске".into()))?;

    let recognized = tokio::task::spawn_blocking(move || -> AppResult<(String, bool)> {
        let text = recognize_image_text(&path)?;
        let copied = copy_unicode_text_to_clipboard(&text).is_ok();
        Ok((text, copied))
    })
    .await
    .map_err(|e| AppError::Internal(format!("Сбой фоновой задачи OCR: {e}")))??;

    let (text, copied) = recognized;
    let snippet = state
        .add_text_snippet_item(text)
        .ok_or_else(|| AppError::Internal("Не удалось добавить сниппет с текстом".into()))?;

    emit_shelf_updated(&app, &state.get_items());
    let msg = if copied {
        "Текст распознан и скопирован в буфер"
    } else {
        "Текст распознан и добавлен сниппетом"
    };
    emit_toast(&app, "success", msg);

    Ok(snippet)
}
