use std::net::{IpAddr, TcpListener as StdTcpListener};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use axum::extract::{
    DefaultBodyLimit, Multipart, Path as AxumPath, Query, Request, State as AxumState,
};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_server::tls_rustls::RustlsConfig;
use axum_server::Handle as ServerHandle;
use chrono::Utc;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use qrcode::render::svg;
use qrcode::QrCode;
use rcgen::{CertificateParams, DnType, KeyPair};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tokio::io::AsyncWriteExt;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::outbound_drag::materialize_item_path;
use crate::quick_actions::zip_items_core;
use crate::state::{
    emit_shelf_updated, emit_toast, AppState, LocalDropInfo, LocalDropRuntime, ShelfItemKind,
};
use crate::thumbnails;

const IDLE_TIMEOUT_MS: i64 = 5 * 60 * 1000;
const MAX_UPLOAD_BYTES: usize = 512 * 1024 * 1024;
const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
const DEVICE_COOKIE_NAME: &str = "dz_device";
const MAX_PIN_ATTEMPTS: usize = 10;
const LOCAL_DROP_HTML: &str = include_str!("assets/local_drop.html");
const BLOCKED_DEVICE_HTML: &str = r#"<!doctype html><html lang="ru"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Доступ запрещён</title><style>body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#07100c;color:#ecfdf5;font-family:system-ui,sans-serif;padding:20px;text-align:center}.box{max-width:420px;padding:24px;border-radius:16px;background:rgba(10,26,20,.88);border:1px solid rgba(251,113,133,.4)}</style></head><body><div class="box"><h2>Доступ запрещён</h2><p>Эта сессия Local Drop уже привязана к другому устройству.</p></div></body></html>"#;

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);
static RUSTLS_INIT: Once = Once::new();

#[allow(deprecated)]
fn ensure_rustls_provider() {
    RUSTLS_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

async fn generate_ephemeral_tls_config(ip: &str) -> AppResult<RustlsConfig> {
    ensure_rustls_provider();

    let mut sans = vec!["127.0.0.1".to_string(), "localhost".to_string()];
    if ip != "127.0.0.1" && ip != "localhost" {
        sans.insert(0, ip.to_string());
    }

    let mut params = CertificateParams::new(sans)
        .map_err(|e| AppError::Internal(format!("Ошибка параметров TLS-сертификата: {e}")))?;
    params
        .distinguished_name
        .push(DnType::CommonName, "DropZone Shelf Local Drop");

    let key_pair = KeyPair::generate()
        .map_err(|e| AppError::Internal(format!("Ошибка генерации ключа TLS: {e}")))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| AppError::Internal(format!("Ошибка генерации TLS-сертификата: {e}")))?;

    RustlsConfig::from_pem(
        cert.pem().into_bytes(),
        key_pair.serialize_pem().into_bytes(),
    )
    .await
    .map_err(|e| AppError::Internal(format!("Ошибка инициализации HTTPS: {e}")))
}

#[derive(Clone)]
pub struct LocalDropRouterState {
    pub shelf: AppState,
    pub app: Option<AppHandle>,
    pub token: String,
    pub url: String,
    pub qr_svg: String,
    pub expires_at: Arc<AtomicI64>,
    pub uploaded_count: Arc<AtomicUsize>,
    pub pin: Option<String>,
    pub burn_after_download: bool,
    pub https_enabled: bool,
    pub device_locked: Arc<AtomicBool>,
    pub locked_device_id: Arc<Mutex<Option<String>>>,
    pub failed_pin_attempts: Arc<AtomicUsize>,
}

impl LocalDropRouterState {
    pub fn snapshot(&self) -> LocalDropInfo {
        LocalDropInfo {
            running: true,
            url: Some(self.url.clone()),
            qr_svg: Some(self.qr_svg.clone()),
            expires_at: Some(self.expires_at.load(Ordering::Relaxed)),
            uploaded_count: self.uploaded_count.load(Ordering::Relaxed),
            https_enabled: self.https_enabled,
            pin_enabled: self.pin.is_some(),
            burn_after_download: self.burn_after_download,
            device_locked: self.device_locked.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Deserialize)]
struct TokenQuery {
    t: Option<String>,
}

#[derive(Debug, Deserialize)]
struct VerifyPinPayload {
    pin: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionInfoResponse {
    pin_required: bool,
    unlocked: bool,
    burn_after_download: bool,
    https_enabled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicFileItem {
    id: String,
    name: String,
    kind: ShelfItemKind,
    size_bytes: u64,
    extension: Option<String>,
}

pub fn build_router(ctx: LocalDropRouterState) -> Router {
    Router::new()
        .route("/", get(handle_index))
        .route("/api/session", get(handle_session))
        .route("/api/verify-pin", post(handle_verify_pin))
        .route("/api/files", get(handle_files))
        .route("/api/download/{id}", get(handle_download_item))
        .route("/api/download-all", get(handle_download_all))
        .route("/api/upload", post(handle_upload))
        .route_layer(middleware::from_fn_with_state(
            ctx.clone(),
            require_token_middleware,
        ))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        .with_state(ctx)
}

async fn require_token_middleware(
    AxumState(ctx): AxumState<LocalDropRouterState>,
    Query(query): Query<TokenQuery>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    verify_and_touch(&ctx, query.t.as_deref())?;
    Ok(next.run(req).await)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn verify_and_touch(ctx: &LocalDropRouterState, provided: Option<&str>) -> Result<(), StatusCode> {
    let Some(candidate) = provided else {
        return Err(StatusCode::FORBIDDEN);
    };
    if !constant_time_eq(candidate.as_bytes(), ctx.token.as_bytes()) {
        return Err(StatusCode::FORBIDDEN);
    }
    let next_exp = Utc::now().timestamp_millis() + IDLE_TIMEOUT_MS;
    ctx.expires_at.store(next_exp, Ordering::Relaxed);
    if let Some(app) = &ctx.app {
        emit_local_drop_updated(app, &ctx.snapshot());
    }
    Ok(())
}

fn extract_device_cookie(headers: &HeaderMap) -> Option<String> {
    for val in headers.get_all(header::COOKIE) {
        let Ok(raw) = val.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let trimmed = pair.trim();
            if let Some(value) = trimmed.strip_prefix(&format!("{DEVICE_COOKIE_NAME}=")) {
                let clean = value.trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
    }
    None
}

fn build_device_cookie(device_id: &str, secure: bool) -> Option<HeaderValue> {
    let raw = if secure {
        format!("{DEVICE_COOKIE_NAME}={device_id}; HttpOnly; Secure; SameSite=Lax; Path=/")
    } else {
        format!("{DEVICE_COOKIE_NAME}={device_id}; HttpOnly; SameSite=Lax; Path=/")
    };
    HeaderValue::from_str(&raw).ok()
}

fn claim_device_lock(ctx: &LocalDropRouterState, headers: &HeaderMap) -> Result<Option<HeaderValue>, StatusCode> {
    let cookie = extract_device_cookie(headers);
    let mut guard = ctx
        .locked_device_id
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if let Some(owner) = guard.as_deref() {
        let matches = cookie
            .as_deref()
            .map(|c| constant_time_eq(c.as_bytes(), owner.as_bytes()))
            .unwrap_or(false);
        return if matches {
            Ok(None)
        } else {
            Err(StatusCode::FORBIDDEN)
        };
    }

    let new_id = Uuid::new_v4().simple().to_string();
    *guard = Some(new_id.clone());
    drop(guard);

    ctx.device_locked.store(true, Ordering::Relaxed);
    if let Some(app) = &ctx.app {
        emit_local_drop_updated(app, &ctx.snapshot());
    }
    Ok(build_device_cookie(&new_id, ctx.https_enabled))
}

fn verify_device_access(
    ctx: &LocalDropRouterState,
    headers: &HeaderMap,
) -> Result<Option<HeaderValue>, StatusCode> {
    let cookie = extract_device_cookie(headers);
    let locked_owner = ctx
        .locked_device_id
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .clone();

    if let Some(owner) = locked_owner {
        let matches = cookie
            .as_deref()
            .map(|c| constant_time_eq(c.as_bytes(), owner.as_bytes()))
            .unwrap_or(false);
        return if matches {
            Ok(None)
        } else {
            Err(StatusCode::FORBIDDEN)
        };
    }

    if ctx.pin.is_some() {
        return Err(StatusCode::UNAUTHORIZED);
    }

    claim_device_lock(ctx, headers)
}

fn attach_cookie_if_any(mut response: Response, cookie: Option<HeaderValue>) -> Response {
    if let Some(val) = cookie {
        response.headers_mut().append(header::SET_COOKIE, val);
    }
    response
}

fn blocked_device_response() -> Response {
    (
        StatusCode::FORBIDDEN,
        [
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(BLOCKED_DEVICE_HTML),
    )
        .into_response()
}

async fn handle_index(
    AxumState(ctx): AxumState<LocalDropRouterState>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let mut set_cookie: Option<HeaderValue> = None;

    if ctx.pin.is_none() {
        match claim_device_lock(&ctx, &headers) {
            Ok(cookie) => set_cookie = cookie,
            Err(StatusCode::FORBIDDEN) => return Ok(blocked_device_response()),
            Err(code) => return Err(code),
        }
    } else {
        let cookie = extract_device_cookie(&headers);
        let locked_owner = ctx
            .locked_device_id
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .clone();
        if let Some(owner) = locked_owner {
            let matches = cookie
                .as_deref()
                .map(|c| constant_time_eq(c.as_bytes(), owner.as_bytes()))
                .unwrap_or(false);
            if !matches {
                return Ok(blocked_device_response());
            }
        }
    }

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp_headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    resp_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    let response = (resp_headers, Html(LOCAL_DROP_HTML)).into_response();
    Ok(attach_cookie_if_any(response, set_cookie))
}

async fn handle_session(
    AxumState(ctx): AxumState<LocalDropRouterState>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let cookie = extract_device_cookie(&headers);
    let locked_owner = ctx
        .locked_device_id
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .clone();

    let unlocked = if let Some(owner) = locked_owner {
        let matches = cookie
            .as_deref()
            .map(|c| constant_time_eq(c.as_bytes(), owner.as_bytes()))
            .unwrap_or(false);
        if !matches {
            return Err(StatusCode::FORBIDDEN);
        }
        true
    } else {
        ctx.pin.is_none()
    };

    Ok(Json(SessionInfoResponse {
        pin_required: ctx.pin.is_some(),
        unlocked,
        burn_after_download: ctx.burn_after_download,
        https_enabled: ctx.https_enabled,
    })
    .into_response())
}

async fn handle_verify_pin(
    AxumState(ctx): AxumState<LocalDropRouterState>,
    headers: HeaderMap,
    Json(payload): Json<VerifyPinPayload>,
) -> Result<Response, StatusCode> {
    if ctx.failed_pin_attempts.load(Ordering::Relaxed) >= MAX_PIN_ATTEMPTS {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }

    let cookie = extract_device_cookie(&headers);
    let locked_owner = ctx
        .locked_device_id
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .clone();
    if let Some(owner) = locked_owner {
        let matches = cookie
            .as_deref()
            .map(|c| constant_time_eq(c.as_bytes(), owner.as_bytes()))
            .unwrap_or(false);
        if !matches {
            return Err(StatusCode::FORBIDDEN);
        }
    }

    if let Some(expected) = &ctx.pin {
        let candidate = payload.pin.trim();
        if !constant_time_eq(candidate.as_bytes(), expected.as_bytes()) {
            ctx.failed_pin_attempts.fetch_add(1, Ordering::Relaxed);
            return Err(StatusCode::UNAUTHORIZED);
        }
    }

    let set_cookie = claim_device_lock(&ctx, &headers)?;
    let response = Json(serde_json::json!({ "ok": true })).into_response();
    Ok(attach_cookie_if_any(response, set_cookie))
}

async fn handle_files(
    AxumState(ctx): AxumState<LocalDropRouterState>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let set_cookie = verify_device_access(&ctx, &headers)?;
    let items: Vec<PublicFileItem> = ctx
        .shelf
        .get_items()
        .into_iter()
        .map(|i| PublicFileItem {
            id: i.id,
            name: i.name,
            kind: i.kind,
            size_bytes: i.size_bytes,
            extension: i.extension,
        })
        .collect();
    Ok(attach_cookie_if_any(Json(items).into_response(), set_cookie))
}

async fn handle_download_item(
    AxumState(ctx): AxumState<LocalDropRouterState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let set_cookie = verify_device_access(&ctx, &headers)?;

    let item = ctx
        .shelf
        .get_items()
        .into_iter()
        .find(|i| i.id == id)
        .ok_or(StatusCode::NOT_FOUND)?;

    let (bytes, filename, mime) = if item.kind == ShelfItemKind::Directory {
        let dir_path = item.path.clone().ok_or(StatusCode::NOT_FOUND)?;
        let archives_dir = ctx
            .shelf
            .ensure_temp_subdir("archives")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let zip_path = tokio::task::spawn_blocking(move || {
            zip_items_core(&archives_dir, vec![dir_path], "Folder")
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

        let data = tokio::fs::read(&zip_path)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let _ = tokio::fs::remove_file(&zip_path).await;
        (data, format!("{}.zip", item.name), "application/zip".to_string())
    } else {
        let shelf_clone = ctx.shelf.clone();
        let item_id = item.id.clone();
        let path =
            tokio::task::spawn_blocking(move || materialize_item_path(&shelf_clone, &item_id))
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .map_err(|_| StatusCode::NOT_FOUND)?;

        let data = tokio::fs::read(&path)
            .await
            .map_err(|_| StatusCode::NOT_FOUND)?;
        let dl_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| item.name.clone());
        (data, dl_name, item.mime_type)
    };

    if ctx.burn_after_download {
        let updated = ctx.shelf.remove_items(&[item.id.clone()]);
        if let Some(app) = &ctx.app {
            emit_shelf_updated(app, &updated);
            emit_toast(app, "info", "Файл удалён с полки после скачивания");
        }
    }

    Ok(attach_cookie_if_any(
        build_attachment_response(bytes, &filename, &mime),
        set_cookie,
    ))
}

async fn handle_download_all(
    AxumState(ctx): AxumState<LocalDropRouterState>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let set_cookie = verify_device_access(&ctx, &headers)?;

    let items = ctx.shelf.get_items();
    if items.is_empty() {
        return Err(StatusCode::NOT_FOUND);
    }
    let downloaded_ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();

    let shelf_clone = ctx.shelf.clone();
    let zip_path = tokio::task::spawn_blocking(move || -> AppResult<PathBuf> {
        let mut sources = Vec::new();
        for item in &items {
            if let Ok(p) = materialize_item_path(&shelf_clone, &item.id) {
                if p.exists() {
                    sources.push(p);
                }
            }
        }
        let archives_dir = shelf_clone.ensure_temp_subdir("archives")?;
        zip_items_core(&archives_dir, sources, "DropZone_LocalDrop")
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let bytes = tokio::fs::read(&zip_path)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let _ = tokio::fs::remove_file(&zip_path).await;

    if ctx.burn_after_download {
        let updated = ctx.shelf.remove_items(&downloaded_ids);
        if let Some(app) = &ctx.app {
            emit_shelf_updated(app, &updated);
            emit_toast(app, "info", "Файлы удалены с полки после скачивания");
        }
    }

    Ok(attach_cookie_if_any(
        build_attachment_response(bytes, "DropZone_Shelf.zip", "application/zip"),
        set_cookie,
    ))
}

async fn cleanup_partial_files(paths: &[PathBuf]) {
    for p in paths {
        let _ = tokio::fs::remove_file(p).await;
    }
}

async fn handle_upload(
    AxumState(ctx): AxumState<LocalDropRouterState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Response, StatusCode> {
    let set_cookie = verify_device_access(&ctx, &headers)?;

    let incoming_dir = ctx
        .shelf
        .ensure_temp_subdir("incoming")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut saved_paths: Vec<PathBuf> = Vec::new();
    let mut total_received: usize = 0;

    loop {
        let next_field = match multipart.next_field().await {
            Ok(f) => f,
            Err(_) => {
                cleanup_partial_files(&saved_paths).await;
                return Err(StatusCode::BAD_REQUEST);
            }
        };
        let Some(mut field) = next_field else {
            break;
        };

        let raw_name = field
            .file_name()
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("upload_{}.bin", Utc::now().format("%H%M%S")));
        let safe_name = sanitize_upload_filename(&raw_name);
        let dest_path = unique_incoming_path(&incoming_dir, &safe_name);

        if !ctx.shelf.is_safe_temp_path(&dest_path) {
            cleanup_partial_files(&saved_paths).await;
            return Err(StatusCode::BAD_REQUEST);
        }

        let mut file = match tokio::fs::File::create(&dest_path).await {
            Ok(f) => f,
            Err(_) => {
                cleanup_partial_files(&saved_paths).await;
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        };

        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    total_received = total_received.saturating_add(chunk.len());
                    if total_received > MAX_UPLOAD_BYTES {
                        drop(file);
                        let _ = tokio::fs::remove_file(&dest_path).await;
                        cleanup_partial_files(&saved_paths).await;
                        return Err(StatusCode::PAYLOAD_TOO_LARGE);
                    }
                    if file.write_all(&chunk).await.is_err() {
                        drop(file);
                        let _ = tokio::fs::remove_file(&dest_path).await;
                        cleanup_partial_files(&saved_paths).await;
                        return Err(StatusCode::INTERNAL_SERVER_ERROR);
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    drop(file);
                    let _ = tokio::fs::remove_file(&dest_path).await;
                    cleanup_partial_files(&saved_paths).await;
                    return Err(StatusCode::BAD_REQUEST);
                }
            }
        }

        if file.flush().await.is_err() {
            drop(file);
            let _ = tokio::fs::remove_file(&dest_path).await;
            cleanup_partial_files(&saved_paths).await;
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }

        saved_paths.push(dest_path);
    }

    if saved_paths.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let added = ctx.shelf.add_paths_items(saved_paths, true);
    let added_len = added.len();
    if added_len > 0 {
        ctx.uploaded_count.fetch_add(added_len, Ordering::Relaxed);
        if let Some(app) = &ctx.app {
            thumbnails::spawn_thumbnails_for_items(app, &added);
            emit_shelf_updated(app, &ctx.shelf.get_items());
            emit_local_drop_updated(app, &ctx.snapshot());
            let toast_msg = if added_len == 1 {
                format!("Получено с телефона: {}", added[0].name)
            } else {
                format!("Получено файлов с телефона: {added_len}")
            };
            emit_toast(app, "success", toast_msg);
        }
    }

    let response = Json(serde_json::json!({
        "ok": true,
        "uploaded": added_len,
    }))
    .into_response();
    Ok(attach_cookie_if_any(response, set_cookie))
}

fn build_attachment_response(bytes: Vec<u8>, filename: &str, mime: &str) -> Response {
    let ascii_fallback: String = filename
        .chars()
        .map(|c| {
            if c.is_ascii() && !c.is_ascii_control() && c != '"' && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded_utf8 = utf8_percent_encode(filename, NON_ALPHANUMERIC).to_string();
    let disposition = format!(
        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
        ascii_fallback, encoded_utf8
    );

    let mut headers = HeaderMap::new();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(val) = HeaderValue::from_str(mime) {
        headers.insert(header::CONTENT_TYPE, val);
    }
    if let Ok(val) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, val);
    }

    (StatusCode::OK, headers, bytes).into_response()
}

fn is_windows_reserved_device_name(stem: &str) -> bool {
    let upper = stem.trim().trim_end_matches(['.', ' ']).to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn sanitize_upload_filename(raw: &str) -> String {
    let normalized_sep = raw.replace('\\', "/");
    let leaf = Path::new(&normalized_sep)
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().to_string()),
            _ => None,
        })
        .last()
        .unwrap_or_default();

    let cleaned: String = leaf
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '_'
            } else {
                c
            }
        })
        .collect();

    let trimmed = cleaned.trim_matches(['.', ' ']).to_string();
    if trimmed.is_empty() {
        return format!("phone_file_{}.bin", &Uuid::new_v4().to_string()[..6]);
    }

    let capped: String = trimmed.chars().take(120).collect();
    let stem_before_dot = capped.split('.').next().unwrap_or(&capped);
    if is_windows_reserved_device_name(stem_before_dot) {
        format!("file_{capped}")
    } else {
        capped
    }
}

fn unique_incoming_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match filename.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (filename, None),
    };
    for n in 2..10_000 {
        let name = match ext {
            Some(e) => format!("{stem}_{n}.{e}"),
            None => format!("{stem}_{n}"),
        };
        let next = dir.join(name);
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{}_{}", &Uuid::new_v4().to_string()[..6], filename))
}

fn detect_lan_ipv4() -> String {
    if let Ok(IpAddr::V4(v4)) = local_ip_address::local_ip() {
        if !v4.is_loopback() {
            return v4.to_string();
        }
    }

    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (_name, ip) in ifaces {
            if let IpAddr::V4(v4) = ip {
                if !v4.is_loopback() && v4.is_private() {
                    return v4.to_string();
                }
            }
        }
    }

    "127.0.0.1".to_string()
}

fn generate_qr_svg(url: &str) -> AppResult<String> {
    let code = QrCode::new(url.as_bytes())
        .map_err(|e| AppError::Internal(format!("Не удалось создать QR-код: {e}")))?;
    let rendered = code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .quiet_zone(true)
        .dark_color(svg::Color("#064e3b"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Ok(rendered)
}

fn validate_optional_pin(pin: Option<String>) -> AppResult<Option<String>> {
    let Some(raw) = pin else {
        return Ok(None);
    };
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() != 4 || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::InvalidInput(
            "PIN-код должен состоять ровно из 4 цифр".into(),
        ));
    }
    Ok(Some(trimmed))
}

pub fn emit_local_drop_updated(app: &AppHandle, info: &LocalDropInfo) {
    let _ = app.emit("local-drop:updated", info);
}

#[tauri::command]
pub async fn start_local_drop(
    app: AppHandle,
    state: State<'_, AppState>,
    pin: Option<String>,
    burn_after_download: Option<bool>,
    use_https: Option<bool>,
) -> AppResult<LocalDropInfo> {
    let validated_pin = validate_optional_pin(pin)?;
    let burn = burn_after_download.unwrap_or(false);
    let https = use_https.unwrap_or(true);
    let want_pin = validated_pin.is_some();

    let needs_restart = if let Ok(guard) = state.local_drop.lock() {
        if let Some(existing) = guard.as_ref() {
            if existing.https_enabled == https
                && existing.pin_enabled == want_pin
                && existing.burn_after_download == burn
            {
                return Ok(existing.snapshot());
            }
            true
        } else {
            false
        }
    } else {
        false
    };

    if needs_restart {
        stop_local_drop_on_exit(&state);
        tokio::time::sleep(Duration::from_millis(80)).await;
    }

    let std_listener = StdTcpListener::bind("0.0.0.0:0")?;
    std_listener.set_nonblocking(true)?;
    let port = std_listener.local_addr()?.port();
    let ip = detect_lan_ipv4();
    let tls_config = if https {
        Some(generate_ephemeral_tls_config(&ip).await?)
    } else {
        None
    };

    let token = Uuid::new_v4().simple().to_string();
    let scheme = if https { "https" } else { "http" };
    let url = format!("{scheme}://{ip}:{port}/?t={token}");
    let qr_svg = generate_qr_svg(&url)?;

    let session_id = NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed);
    let expires_at = Arc::new(AtomicI64::new(Utc::now().timestamp_millis() + IDLE_TIMEOUT_MS));
    let uploaded_count = Arc::new(AtomicUsize::new(0));
    let device_locked = Arc::new(AtomicBool::new(false));
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let info = {
        let mut guard = state
            .local_drop
            .lock()
            .map_err(|_| AppError::Internal("Блокировка Local Drop повреждена".into()))?;
        if let Some(existing) = guard.as_ref() {
            if existing.https_enabled == https
                && existing.pin_enabled == want_pin
                && existing.burn_after_download == burn
            {
                return Ok(existing.snapshot());
            }
        }
        let runtime = LocalDropRuntime {
            session_id,
            url: url.clone(),
            qr_svg: qr_svg.clone(),
            expires_at: Arc::clone(&expires_at),
            uploaded_count: Arc::clone(&uploaded_count),
            https_enabled: https,
            pin_enabled: want_pin,
            burn_after_download: burn,
            device_locked: Arc::clone(&device_locked),
            shutdown_tx: Some(shutdown_tx),
        };
        let snap = runtime.snapshot();
        *guard = Some(runtime);
        snap
    };

    state.auto_hide_paused.store(true, Ordering::Relaxed);

    let shelf_clone = state.inner().clone();
    let router_ctx = LocalDropRouterState {
        shelf: shelf_clone.clone(),
        app: Some(app.clone()),
        token,
        url,
        qr_svg,
        expires_at: Arc::clone(&expires_at),
        uploaded_count: Arc::clone(&uploaded_count),
        pin: validated_pin,
        burn_after_download: burn,
        https_enabled: https,
        device_locked: Arc::clone(&device_locked),
        locked_device_id: Arc::new(Mutex::new(None)),
        failed_pin_attempts: Arc::new(AtomicUsize::new(0)),
    };

    let router = build_router(router_ctx);
    let server_handle = ServerHandle::new();
    let watchdog_handle = server_handle.clone();
    let timed_out_flag = Arc::new(AtomicBool::new(false));
    let timed_out_inner = Arc::clone(&timed_out_flag);
    let expires_watchdog = Arc::clone(&expires_at);
    let app_shutdown = app.clone();

    tauri::async_runtime::spawn(async move {
        let watchdog = tokio::spawn(async move {
            tokio::select! {
                _ = shutdown_rx => {}
                _ = async {
                    loop {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        let exp = expires_watchdog.load(Ordering::Relaxed);
                        if Utc::now().timestamp_millis() >= exp {
                            break;
                        }
                    }
                } => {
                    timed_out_inner.store(true, Ordering::Relaxed);
                }
            }
            watchdog_handle.graceful_shutdown(Some(SHUTDOWN_DRAIN_TIMEOUT));
        });

        match tls_config {
            Some(tls) => {
                let _ = axum_server::from_tcp_rustls(std_listener, tls)
                    .handle(server_handle)
                    .serve(router.into_make_service())
                    .await;
            }
            None => {
                let _ = axum_server::from_tcp(std_listener)
                    .handle(server_handle)
                    .serve(router.into_make_service())
                    .await;
            }
        }

        watchdog.abort();

        let mut was_active_session = false;
        if let Ok(mut guard) = shelf_clone.local_drop.lock() {
            if guard.as_ref().map(|rt| rt.session_id) == Some(session_id) {
                *guard = None;
                was_active_session = true;
            }
        }

        if was_active_session {
            shelf_clone.auto_hide_paused.store(false, Ordering::Relaxed);
            emit_local_drop_updated(&app_shutdown, &LocalDropInfo::stopped());

            if timed_out_flag.load(Ordering::Relaxed) {
                emit_toast(
                    &app_shutdown,
                    "info",
                    "Local Drop отключён после 5 мин бездействия",
                );
            }
        }
    });

    emit_local_drop_updated(&app, &info);
    Ok(info)
}

#[tauri::command]
pub async fn stop_local_drop(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<LocalDropInfo> {
    stop_local_drop_on_exit(&state);
    let stopped = LocalDropInfo::stopped();
    emit_local_drop_updated(&app, &stopped);
    Ok(stopped)
}

#[tauri::command]
pub async fn get_local_drop_status(state: State<'_, AppState>) -> AppResult<LocalDropInfo> {
    let guard = state
        .local_drop
        .lock()
        .map_err(|_| AppError::Internal("Блокировка Local Drop повреждена".into()))?;
    Ok(guard
        .as_ref()
        .map(LocalDropRuntime::snapshot)
        .unwrap_or_else(LocalDropInfo::stopped))
}

pub fn stop_local_drop_on_exit(state: &AppState) {
    if let Ok(mut guard) = state.local_drop.lock() {
        if let Some(mut runtime) = guard.take() {
            if let Some(tx) = runtime.shutdown_tx.take() {
                let _ = tx.send(());
            }
        }
    }
    state.auto_hide_paused.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Read;
    use zip::ZipArchive;

    fn extract_dz_cookie(res: &reqwest::Response) -> Option<String> {
        res.headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|raw| {
                let pair = raw.split(';').next()?.trim();
                pair.strip_prefix(&format!("{DEVICE_COOKIE_NAME}="))
                    .map(ToString::to_string)
            })
    }

    #[test]
    fn test_sanitize_upload_filename_blocks_traversal_and_reserved_names() {
        assert_eq!(sanitize_upload_filename("../../etc/passwd"), "passwd");
        assert_eq!(
            sanitize_upload_filename("..\\..\\Windows\\System32\\cmd.exe"),
            "cmd.exe"
        );
        assert!(sanitize_upload_filename("..").starts_with("phone_file_"));
        assert!(sanitize_upload_filename("...").starts_with("phone_file_"));
        assert_eq!(sanitize_upload_filename("CON.txt"), "file_CON.txt");
        assert_eq!(sanitize_upload_filename("nul"), "file_nul");
        assert_eq!(sanitize_upload_filename("com1.jpg"), "file_com1.jpg");
        assert!(!constant_time_eq(b"abcd", b"abce"));
        assert!(!constant_time_eq(b"abcd", b"abc"));
        assert!(constant_time_eq(b"0123456789abcdef", b"0123456789abcdef"));
        assert!(validate_optional_pin(Some("1234".into())).unwrap().is_some());
        assert!(validate_optional_pin(Some("   ".into())).unwrap().is_none());
        assert!(validate_optional_pin(Some("12ab".into())).is_err());
        assert!(validate_optional_pin(Some("123".into())).is_err());
    }

    #[tokio::test]
    async fn test_local_drop_https_device_lock_and_upload() {
        let base = std::env::temp_dir().join(format!("dz_https_test_{}", Uuid::new_v4()));
        let temp_dir = base.join("DropZoneShelf");
        let user_dir = base.join("UserFiles");
        fs::create_dir_all(&user_dir).unwrap();

        let sample_file = user_dir.join("hello.txt");
        fs::write(&sample_file, b"hello from desktop").unwrap();

        let state = AppState::with_temp_dir(temp_dir);
        let added = state.add_paths_items(vec![sample_file.clone()], false);
        assert_eq!(added.len(), 1);
        let item_id = added[0].id.clone();

        let token = Uuid::new_v4().simple().to_string();
        let ctx = LocalDropRouterState {
            shelf: state.clone(),
            app: None,
            token: token.clone(),
            url: "https://127.0.0.1".to_string(),
            qr_svg: "<svg/>".to_string(),
            expires_at: Arc::new(AtomicI64::new(Utc::now().timestamp_millis() + IDLE_TIMEOUT_MS)),
            uploaded_count: Arc::new(AtomicUsize::new(0)),
            pin: None,
            burn_after_download: false,
            https_enabled: true,
            device_locked: Arc::new(AtomicBool::new(false)),
            locked_device_id: Arc::new(Mutex::new(None)),
            failed_pin_attempts: Arc::new(AtomicUsize::new(0)),
        };

        let std_listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        std_listener.set_nonblocking(true).unwrap();
        let port = std_listener.local_addr().unwrap().port();
        let tls_config = generate_ephemeral_tls_config("127.0.0.1").await.unwrap();
        let handle = ServerHandle::new();
        let handle_shutdown = handle.clone();

        let server_task = tokio::spawn(async move {
            let _ = axum_server::from_tcp_rustls(std_listener, tls_config)
                .handle(handle)
                .serve(build_router(ctx).into_make_service())
                .await;
        });

        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap();
        let origin = format!("https://127.0.0.1:{port}");

        // 1. Missing or invalid token -> 403 across routes
        for route in [
            format!("{origin}/"),
            format!("{origin}/api/session"),
            format!("{origin}/api/files"),
            format!("{origin}/api/download/{item_id}?t=wrong"),
            format!("{origin}/api/download-all?t=wrong"),
        ] {
            let res = client.get(route).send().await.unwrap();
            assert_eq!(res.status(), reqwest::StatusCode::FORBIDDEN);
        }
        let unauth_post = client
            .post(format!("{origin}/api/upload?t=wrong"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_post.status(), reqwest::StatusCode::FORBIDDEN);

        // 2. First device hits GET / -> 200 OK + Set-Cookie dz_device
        let index_res = client
            .get(format!("{origin}/?t={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(index_res.status(), reqwest::StatusCode::OK);
        let device_cookie = extract_dz_cookie(&index_res).expect("must issue device cookie");
        let cookie_header = format!("{DEVICE_COOKIE_NAME}={device_cookie}");
        let html = index_res.text().await.unwrap();
        assert!(html.contains("DropZone Shelf"));

        // 3. Second device (no cookie) with VALID token -> 403 Forbidden (Device Lock)
        let intruder_res = client
            .get(format!("{origin}/api/files?t={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(intruder_res.status(), reqwest::StatusCode::FORBIDDEN);
        let intruder_index = client
            .get(format!("{origin}/?t={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(intruder_index.status(), reqwest::StatusCode::FORBIDDEN);

        // 4. Owner device -> GET /api/files, download, download-all, upload
        let list_res = client
            .get(format!("{origin}/api/files?t={token}"))
            .header(reqwest::header::COOKIE, &cookie_header)
            .send()
            .await
            .unwrap();
        assert_eq!(list_res.status(), reqwest::StatusCode::OK);
        let list_json: serde_json::Value =
            serde_json::from_str(&list_res.text().await.unwrap()).unwrap();
        assert_eq!(list_json.as_array().unwrap().len(), 1);
        assert_eq!(list_json[0]["name"], "hello.txt");

        let dl_res = client
            .get(format!("{origin}/api/download/{item_id}?t={token}"))
            .header(reqwest::header::COOKIE, &cookie_header)
            .send()
            .await
            .unwrap();
        assert_eq!(dl_res.status(), reqwest::StatusCode::OK);
        assert_eq!(dl_res.bytes().await.unwrap().as_ref(), b"hello from desktop");

        let zip_res = client
            .get(format!("{origin}/api/download-all?t={token}"))
            .header(reqwest::header::COOKIE, &cookie_header)
            .send()
            .await
            .unwrap();
        assert_eq!(zip_res.status(), reqwest::StatusCode::OK);
        let zip_bytes = zip_res.bytes().await.unwrap();
        let mut archive = ZipArchive::new(std::io::Cursor::new(zip_bytes)).unwrap();
        let mut zip_content = String::new();
        archive
            .by_name("hello.txt")
            .unwrap()
            .read_to_string(&mut zip_content)
            .unwrap();
        assert_eq!(zip_content, "hello from desktop");

        // Path traversal upload sanitization
        let boundary = "----DropZoneTestBoundary";
        let multipart_body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"../../evil/photo_from_phone.txt\"\r\nContent-Type: text/plain\r\n\r\nfrom phone\r\n--{boundary}--\r\n"
        );
        let upload_res = client
            .post(format!("{origin}/api/upload?t={token}"))
            .header(reqwest::header::COOKIE, &cookie_header)
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(multipart_body)
            .send()
            .await
            .unwrap();
        assert_eq!(upload_res.status(), reqwest::StatusCode::OK);

        let items_after = state.get_items();
        assert_eq!(items_after.len(), 2);
        let uploaded_item = items_after
            .iter()
            .find(|i| i.name == "photo_from_phone.txt")
            .expect("uploaded file sanitized and on shelf");
        assert!(uploaded_item.is_temp);
        assert!(uploaded_item
            .path
            .as_ref()
            .unwrap()
            .starts_with(state.temp_dir.join("incoming")));

        handle_shutdown.graceful_shutdown(Some(Duration::from_secs(1)));
        let _ = server_task.await;
        let _ = fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn test_local_drop_pin_and_burn_after_download() {
        let base = std::env::temp_dir().join(format!("dz_pin_burn_{}", Uuid::new_v4()));
        let temp_dir = base.join("DropZoneShelf");
        let user_dir = base.join("UserFiles");
        fs::create_dir_all(&user_dir).unwrap();

        let original_file = user_dir.join("secret.txt");
        fs::write(&original_file, b"one time read").unwrap();

        let state = AppState::with_temp_dir(temp_dir);
        let added = state.add_paths_items(vec![original_file.clone()], false);
        let item_id = added[0].id.clone();

        let token = Uuid::new_v4().simple().to_string();
        let ctx = LocalDropRouterState {
            shelf: state.clone(),
            app: None,
            token: token.clone(),
            url: "https://127.0.0.1".to_string(),
            qr_svg: "<svg/>".to_string(),
            expires_at: Arc::new(AtomicI64::new(Utc::now().timestamp_millis() + IDLE_TIMEOUT_MS)),
            uploaded_count: Arc::new(AtomicUsize::new(0)),
            pin: Some("4821".to_string()),
            burn_after_download: true,
            https_enabled: true,
            device_locked: Arc::new(AtomicBool::new(false)),
            locked_device_id: Arc::new(Mutex::new(None)),
            failed_pin_attempts: Arc::new(AtomicUsize::new(0)),
        };

        let std_listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        std_listener.set_nonblocking(true).unwrap();
        let port = std_listener.local_addr().unwrap().port();
        let tls_config = generate_ephemeral_tls_config("127.0.0.1").await.unwrap();
        let handle = ServerHandle::new();
        let handle_shutdown = handle.clone();

        let server_task = tokio::spawn(async move {
            let _ = axum_server::from_tcp_rustls(std_listener, tls_config)
                .handle(handle)
                .serve(build_router(ctx).into_make_service())
                .await;
        });

        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap();
        let origin = format!("https://127.0.0.1:{port}");

        // Before PIN verification -> 401
        let locked_res = client
            .get(format!("{origin}/api/files?t={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(locked_res.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Wrong PIN -> 401
        let wrong_pin = client
            .post(format!("{origin}/api/verify-pin?t={token}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(r#"{"pin":"0000"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_pin.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Valid PIN -> 200 + device cookie
        let ok_pin = client
            .post(format!("{origin}/api/verify-pin?t={token}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(r#"{"pin":"4821"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(ok_pin.status(), reqwest::StatusCode::OK);
        let device_cookie = extract_dz_cookie(&ok_pin).expect("must issue device cookie after PIN");
        let cookie_header = format!("{DEVICE_COOKIE_NAME}={device_cookie}");

        // Download triggers burn-after-download: removed from shelf, original preserved on disk!
        let dl_res = client
            .get(format!("{origin}/api/download/{item_id}?t={token}"))
            .header(reqwest::header::COOKIE, &cookie_header)
            .send()
            .await
            .unwrap();
        assert_eq!(dl_res.status(), reqwest::StatusCode::OK);
        assert_eq!(dl_res.bytes().await.unwrap().as_ref(), b"one time read");
        assert!(
            state.get_items().is_empty(),
            "burned item must be removed from shelf"
        );
        assert!(
            original_file.exists(),
            "original user file must NEVER be deleted by burn-after-download"
        );

        handle_shutdown.graceful_shutdown(Some(Duration::from_secs(1)));
        let _ = server_task.await;
        let _ = fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn test_local_drop_home_http_mode() {
        let base = std::env::temp_dir().join(format!("dz_http_home_{}", Uuid::new_v4()));
        let temp_dir = base.join("DropZoneShelf");
        let user_dir = base.join("UserFiles");
        fs::create_dir_all(&user_dir).unwrap();

        let sample_file = user_dir.join("home_doc.txt");
        fs::write(&sample_file, b"fast home transfer").unwrap();

        let state = AppState::with_temp_dir(temp_dir);
        let added = state.add_paths_items(vec![sample_file], false);
        let item_id = added[0].id.clone();

        let token = Uuid::new_v4().simple().to_string();
        let ctx = LocalDropRouterState {
            shelf: state.clone(),
            app: None,
            token: token.clone(),
            url: "http://127.0.0.1".to_string(),
            qr_svg: "<svg/>".to_string(),
            expires_at: Arc::new(AtomicI64::new(Utc::now().timestamp_millis() + IDLE_TIMEOUT_MS)),
            uploaded_count: Arc::new(AtomicUsize::new(0)),
            pin: None,
            burn_after_download: false,
            https_enabled: false,
            device_locked: Arc::new(AtomicBool::new(false)),
            locked_device_id: Arc::new(Mutex::new(None)),
            failed_pin_attempts: Arc::new(AtomicUsize::new(0)),
        };

        let std_listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        std_listener.set_nonblocking(true).unwrap();
        let port = std_listener.local_addr().unwrap().port();
        let handle = ServerHandle::new();
        let handle_shutdown = handle.clone();

        let server_task = tokio::spawn(async move {
            let _ = axum_server::from_tcp(std_listener)
                .handle(handle)
                .serve(build_router(ctx).into_make_service())
                .await;
        });

        let client = reqwest::Client::new();
        let origin = format!("http://127.0.0.1:{port}");

        // First client receives non-Secure device cookie for plain HTTP LAN compatibility
        let index_res = client
            .get(format!("{origin}/?t={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(index_res.status(), reqwest::StatusCode::OK);
        let set_cookie_raw = index_res
            .headers()
            .get(reqwest::header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(
            !set_cookie_raw.contains("Secure"),
            "HTTP mode cookie must omit Secure attribute"
        );
        let device_cookie = extract_dz_cookie(&index_res).expect("cookie issued");
        let cookie_header = format!("{DEVICE_COOKIE_NAME}={device_cookie}");

        // /api/session reports httpsEnabled: false
        let sess_res = client
            .get(format!("{origin}/api/session?t={token}"))
            .header(reqwest::header::COOKIE, &cookie_header)
            .send()
            .await
            .unwrap();
        assert_eq!(sess_res.status(), reqwest::StatusCode::OK);
        let sess_json: serde_json::Value =
            serde_json::from_str(&sess_res.text().await.unwrap()).unwrap();
        assert_eq!(sess_json["httpsEnabled"], false);

        // Device lock still blocks second client on home HTTP
        let blocked = client
            .get(format!("{origin}/api/files?t={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), reqwest::StatusCode::FORBIDDEN);

        // Owner downloads over HTTP
        let dl = client
            .get(format!("{origin}/api/download/{item_id}?t={token}"))
            .header(reqwest::header::COOKIE, &cookie_header)
            .send()
            .await
            .unwrap();
        assert_eq!(dl.status(), reqwest::StatusCode::OK);
        assert_eq!(dl.bytes().await.unwrap().as_ref(), b"fast home transfer");

        handle_shutdown.graceful_shutdown(Some(Duration::from_secs(1)));
        let _ = server_task.await;
        let _ = fs::remove_dir_all(&base);
    }
}
