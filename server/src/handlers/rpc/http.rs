//! HTTP transport for `/jsonrpc`: CORS, content-type checks, body limits and dispatch.

use axum::body::to_bytes;
use axum::extract::State;
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_MAX_AGE, CONTENT_TYPE, ORIGIN, VARY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::Value;

use crate::settings;
use crate::state::AppState;

use super::audit::bearer_from_headers;
use super::error::rpc_error_value;
use super::single::handle_single;

const RPC_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

fn origin_allowed(settings: &settings::AppSettings, origin: &str) -> bool {
    let origin = origin.trim();
    !origin.is_empty()
        && settings
            .allowed_origins
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(origin.trim_end_matches('/')))
}

fn json_response(status: StatusCode, body: Value, origin: Option<&str>, allowed: bool) -> Response {
    let mut response = (status, Json(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        "content-type",
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    if let Some(origin) = origin {
        headers.insert(VARY, HeaderValue::from_static("Origin"));
        if allowed {
            if let Ok(value) = HeaderValue::from_str(origin) {
                headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
            }
        }
    }
    response
}

/// OPTIONS /jsonrpc — CORS preflight only for origins in settings.allowed_origins.
pub async fn rpc_options(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let loaded = settings::load_settings(
        &state.db,
        &state.authorized_dirs(),
        state.config.listen.port(),
    )
    .await;
    let origin = headers
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let allowed = origin
        .as_deref()
        .map(|value| origin_allowed(&loaded, value))
        .unwrap_or(true);
    let mut response = if allowed {
        StatusCode::NO_CONTENT.into_response()
    } else {
        StatusCode::FORBIDDEN.into_response()
    };
    let response_headers = response.headers_mut();
    if let Some(origin) = origin.as_deref() {
        response_headers.insert(VARY, HeaderValue::from_static("Origin"));
        if allowed {
            if let Ok(value) = HeaderValue::from_str(origin) {
                response_headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
            }
        }
    }
    if allowed {
        response_headers.insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("POST, OPTIONS"),
        );
        response_headers.insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Authorization, Content-Type"),
        );
        response_headers.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    }
    response
}

/// POST /jsonrpc — accepts text/plain and application/json bodies.
pub async fn rpc_post(State(state): State<AppState>, request: axum::extract::Request) -> Response {
    let (parts, body) = request.into_parts();
    let headers = parts.headers;
    let origin = headers
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let loaded = settings::load_settings(
        &state.db,
        &state.authorized_dirs(),
        state.config.listen.port(),
    )
    .await;
    let allowed = origin
        .as_deref()
        .map(|value| origin_allowed(&loaded, value))
        .unwrap_or(true);
    if !allowed {
        return json_response(
            StatusCode::FORBIDDEN,
            rpc_error_value(Value::Null, -32001, "Origin not allowed", None),
            origin.as_deref(),
            false,
        );
    }
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if content_type != "text/plain" && content_type != "application/json" {
        return json_response(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            rpc_error_value(
                Value::Null,
                -32600,
                "Content-Type must be application/json or text/plain",
                None,
            ),
            origin.as_deref(),
            true,
        );
    }
    let bytes = match to_bytes(body, RPC_MAX_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return json_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                rpc_error_value(Value::Null, -32600, "Request body too large", None),
                origin.as_deref(),
                true,
            );
        }
    };
    let parsed: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => {
            return json_response(
                StatusCode::OK,
                rpc_error_value(Value::Null, -32700, "Parse error", None),
                origin.as_deref(),
                true,
            );
        }
    };
    let bearer = bearer_from_headers(&headers);
    let ip = parts
        .extensions
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|axum::extract::ConnectInfo(address)| address.ip().to_string())
        .unwrap_or_else(|| "0.0.0.0".to_string());
    let now = state.clock.now_unix();
    let body = match parsed {
        Value::Array(items) => {
            if items.is_empty() {
                rpc_error_value(Value::Null, -32600, "Invalid Request", None)
            } else {
                let mut responses = Vec::with_capacity(items.len());
                for item in &items {
                    responses.push(handle_single(&state, bearer.as_deref(), item, &ip, now).await);
                }
                Value::Array(responses)
            }
        }
        other => handle_single(&state, bearer.as_deref(), &other, &ip, now).await,
    };
    json_response(StatusCode::OK, body, origin.as_deref(), true)
}
