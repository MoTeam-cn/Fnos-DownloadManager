//! Unified envelope for protected direct JSON APIs:
//! `{ "errno": 0, "data": <handler payload>, "msg": "ok", "time": <unix seconds> }`.
//!
//! JSON-RPC, SPA/static assets, public auth/setup endpoints, SSE and the ZIP bundle are not
//! enveloped. Errors keep the existing `{ "error": { code, message, fields? } }` object inside
//! `data`, while `errno` carries the HTTP status and `msg` carries the human message.

use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use serde_json::{json, Value};

use crate::state::AppState;

/// Routes intentionally kept outside the direct-API envelope and request-signature guard.
pub fn is_public_api_path(path: &str) -> bool {
    matches!(
        path,
        "/api/setup" | "/api/auth/login" | "/api/auth/refresh" | "/api/pre.js" | "/api/hash.js"
    )
}

/// True for protected `/api/*` routes whose JSON response must be wrapped.
pub fn is_direct_api_path(path: &str) -> bool {
    path.starts_with("/api/") && !is_public_api_path(path)
}

/// Wrap protected direct JSON responses in `{ errno, data, msg, time }`.
pub async fn api_envelope(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    let response = next.run(request).await;
    if !is_direct_api_path(&path) {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let status = parts.status;
    let is_json = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().starts_with("application/json"));

    // 204 is normalised to a 200 envelope with `data: null` so every successful direct call has
    // the same four top-level fields.
    if status == StatusCode::NO_CONTENT {
        return json_envelope(StatusCode::OK, Value::Null, "ok", state.clock.now_unix());
    }
    if !is_json {
        // SSE (`text/event-stream`) and the diagnostics ZIP (`application/zip`) are not JSON.
        return Response::from_parts(parts, body);
    }

    let bytes = match to_bytes(body, 256 * 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return json_envelope(
                StatusCode::INTERNAL_SERVER_ERROR,
                Value::Null,
                "response body read failed",
                state.clock.now_unix(),
            )
        }
    };
    let parsed: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return Response::from_parts(parts, Body::from(bytes)),
    };

    let now = state.clock.now_unix();
    let envelope = if status.is_success() {
        json!({ "errno": 0, "data": parsed, "msg": "ok", "time": now })
    } else {
        let message = parsed
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or_else(|| status.canonical_reason().unwrap_or("error"));
        json!({ "errno": status.as_u16(), "data": parsed, "msg": message, "time": now })
    };
    let body = serde_json::to_vec(&envelope).unwrap_or_else(|_| b"{}".to_vec());
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    Response::from_parts(parts, Body::from(body))
}

fn json_envelope(status: StatusCode, data: Value, msg: &str, time: i64) -> Response {
    let body = serde_json::to_vec(&json!({ "errno": 0, "data": data, "msg": msg, "time": time }))
        .unwrap_or_else(|_| b"{}".to_vec());
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
