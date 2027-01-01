//! Static SPA hosting for the built web UI (MODL_WEB_DIR), plus CSP/iframe headers.
//!
//! Only unmatched non-API paths reach this module. /api, /api/... and /jsonrpc(/...) are never
//! answered with the SPA. GET/HEAD serve an existing file (canonicalized inside the web root) or
//! fall back to index.html for extension-less paths; missing assets with an extension are 404.

use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::error::AppError;
use crate::state::AppState;
mod csp;
use csp::*;

/// True for API-space paths that the SPA fallback must never answer.
/// /api, /api/..., /jsonrpc, /jsonrpc/...; /apiary or /jsonrpcx are normal SPA paths.
pub fn is_api_path(path: &str) -> bool {
    path == "/api"
        || path.starts_with("/api/")
        || path == "/jsonrpc"
        || path.starts_with("/jsonrpc/")
}

/// Axum fallback handler: API-space 404s, otherwise static SPA or the same JSON 404.
pub async fn fallback(State(state): State<AppState>, request: Request) -> Response {
    let raw_path = request.uri().path().to_string();
    if is_api_path(&raw_path) {
        return AppError::not_found().into_response();
    }
    let Some(web_dir) = state.config.web_dir.clone() else {
        // No web build configured: keep the original API-only behaviour.
        return AppError::not_found().into_response();
    };
    let Ok(root) = tokio::fs::canonicalize(&web_dir).await else {
        return AppError::not_found().into_response();
    };
    let index_path = root.join("index.html");
    let index_ok = tokio::fs::metadata(&index_path)
        .await
        .map(|meta| meta.is_file())
        .unwrap_or(false);
    if !index_ok {
        return AppError::not_found().into_response();
    }

    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let host = host.as_deref();

    // Percent-decode (repeatedly, for double-encoded traversal) before any routing decision so
    // that /api%2fnope and /%2e%2e/... can never be treated as ordinary SPA paths.
    let Some(decoded) = decode_path(&raw_path) else {
        return static_error(&state, host, AppError::not_found());
    };
    if is_api_path(&decoded) {
        return AppError::not_found().into_response();
    }
    let Some(relative) = sanitize_decoded(&decoded) else {
        return static_error(&state, host, AppError::not_found());
    };

    let method = request.method().clone();
    if method != Method::GET && method != Method::HEAD {
        let mut response = static_error(&state, host, AppError::method_not_allowed());
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET, HEAD"));
        return response;
    }
    let head = method == Method::HEAD;

    let has_extension = has_extension(&relative);
    if !relative.is_empty() {
        if let Some((file_path, immutable)) = resolve_file(&root, &relative).await {
            let Ok(bytes) = tokio::fs::read(&file_path).await else {
                return static_error(&state, host, AppError::not_found());
            };
            let mime = mime_for(&file_path);
            let cache = if mime.starts_with("text/html") {
                CACHE_INDEX
            } else if immutable {
                CACHE_IMMUTABLE
            } else {
                CACHE_REVALIDATE
            };
            return file_response(&state, host, head, bytes, mime, cache);
        }
        if has_extension {
            // A missing .js/.css/.png/... is an error, not an HTML page.
            return static_error(&state, host, AppError::not_found());
        }
    }

    // Extension-less path (/downloads, /settings, /): SPA history fallback to index.html.
    match tokio::fs::read(&index_path).await {
        Ok(bytes) => file_response(
            &state,
            host,
            head,
            bytes,
            "text/html; charset=utf-8",
            CACHE_INDEX,
        ),
        Err(_) => static_error(&state, host, AppError::not_found()),
    }
}

/// Resolve a safe relative path to a canonical regular file inside the canonical web root.
/// Symlinks are allowed only when their final target still lives inside the root.
async fn resolve_file(root: &Path, relative: &str) -> Option<(PathBuf, bool)> {
    let candidate = root.join(relative);
    let canonical = tokio::fs::canonicalize(&candidate).await.ok()?;
    if !canonical.starts_with(root) {
        return None;
    }
    let metadata = tokio::fs::metadata(&canonical).await.ok()?;
    if !metadata.is_file() {
        return None;
    }
    Some((canonical, hashed_name(relative)))
}

/// Validate the decoded request path and return a relative path (forward slashes, no leading /).
/// Rejects traversal, NUL, backslashes, drive/ADS colons, absolute and UNC escapes.
fn sanitize_decoded(decoded: &str) -> Option<String> {
    let rest = decoded.strip_prefix('/')?;
    if rest.is_empty() {
        return Some(String::new());
    }
    if rest.starts_with('/') || rest.starts_with('\\') || rest.contains('\\') || rest.contains('\0')
    {
        return None;
    }
    // C:... (drive-relative / alternate data stream) after the leading slash is never valid.
    if rest.as_bytes().get(1) == Some(&b':') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for segment in rest.split('/') {
        if segment.is_empty() {
            continue;
        }
        if segment == "." || segment == ".." || segment.contains(':') {
            return None;
        }
        parts.push(segment);
    }
    Some(parts.join("/"))
}

fn has_extension(relative: &str) -> bool {
    Path::new(relative)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| !ext.is_empty())
        .unwrap_or(false)
}

/// Detect Vite-style content hashes: a separator-delimited token of at least 8 alphanumeric
/// characters that contains a digit (app.5973b82f.js, index-DiwrgTda.js, 188.c11b4205.css).
fn hashed_name(relative: &str) -> bool {
    let Some(stem) = Path::new(relative)
        .file_stem()
        .and_then(|stem| stem.to_str())
    else {
        return false;
    };
    stem.split(['.', '-', '_']).any(|part| {
        part.len() >= 8
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && part.bytes().any(|byte| byte.is_ascii_digit())
    })
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "wasm" => "application/wasm",
        "webmanifest" => "application/manifest+json",
        "csv" => "text/csv; charset=utf-8",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// One percent-decoding pass; malformed escapes are kept literally (not an error).
fn percent_decode_once(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_val(bytes[index + 1]), hex_val(bytes[index + 2]))
            {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decode repeatedly (max 4 rounds) until stable so double/triple-encoded traversal is caught.
/// Returns None if the input still changes after 4 rounds (nested-encoding trick).
fn decode_path(raw: &str) -> Option<String> {
    let mut current = raw.to_string();
    for _ in 0..4 {
        let next = percent_decode_once(&current);
        if next == current {
            return Some(current);
        }
        current = next;
    }
    None
}

fn file_response(
    state: &AppState,
    host: Option<&str>,
    head: bool,
    bytes: Vec<u8>,
    mime: &'static str,
    cache: &'static str,
) -> Response {
    let length = bytes.len();
    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, cache)
        .body(if head {
            Body::empty()
        } else {
            Body::from(bytes)
        })
        .expect("static response builder");
    if let Ok(value) = HeaderValue::from_str(&length.to_string()) {
        response.headers_mut().insert(header::CONTENT_LENGTH, value);
    }
    attach_csp(&mut response, state, host);
    response
}

/// JSON error for a static path (still carries CSP; no-store is applied here explicitly).
fn static_error(state: &AppState, host: Option<&str>, error: AppError) -> Response {
    let mut response = error.into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    attach_csp(&mut response, state, host);
    response
}

#[cfg(test)]
mod tests;
