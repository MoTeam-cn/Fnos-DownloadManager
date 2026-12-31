//! Unified API error shape: `{ "error": { "code", "message", "fields?" } }`.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Map, Value};

use crate::auth::password::PasswordError;

/// Errors that can abort startup (configuration, key file, database/migrations).
#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("database migration error: {0}")]
    Migration(#[from] crate::schema::SchemaError),
    #[error("pre-migration database backup failed: {0}")]
    Backup(String),
}

const WWW_AUTH_INVALID: &str =
    "Bearer realm=\"modl\", error=\"invalid_token\", error_description=\"The access token is missing or invalid\"";
const WWW_AUTH_EXPIRED: &str =
    "Bearer realm=\"modl\", error=\"invalid_token\", error_description=\"The access token expired\"";

#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub fields: Option<Map<String, Value>>,
    pub retry_after: Option<u64>,
    pub www_authenticate: Option<&'static str>,
}

impl AppError {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            fields: None,
            retry_after: None,
            www_authenticate: None,
        }
    }

    /// 401 `invalid_token`: missing / malformed / bad-signature / revoked / auth_version mismatch.
    pub fn invalid_token() -> Self {
        Self::invalid_token_msg("The access token is missing or invalid")
    }

    pub fn invalid_token_msg(message: impl Into<String>) -> Self {
        let mut e = Self::new(StatusCode::UNAUTHORIZED, "invalid_token", message);
        e.www_authenticate = Some(WWW_AUTH_INVALID);
        e
    }

    /// 401 `token_expired`: a correctly signed access JWT whose `exp` has passed.
    pub fn token_expired() -> Self {
        Self::token_expired_msg("The access token has expired")
    }

    pub fn token_expired_msg(message: impl Into<String>) -> Self {
        let mut e = Self::new(StatusCode::UNAUTHORIZED, "token_expired", message);
        e.www_authenticate = Some(WWW_AUTH_EXPIRED);
        e
    }

    pub fn missing_signature() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "missing_signature",
            "Request signature headers are required",
        )
    }

    pub fn invalid_signature() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_signature",
            "Request signature is invalid",
        )
    }

    pub fn signature_expired() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "signature_expired",
            "Request signature has expired; sync your clock and retry",
        )
    }

    pub fn nonce_replayed() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "nonce_replayed",
            "Request nonce was already used",
        )
    }

    pub fn invalid_credentials() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "Invalid password",
        )
    }

    pub fn invalid_current_password() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "invalid_current_password",
            "Current password is incorrect",
        )
    }

    pub fn forbidden_origin() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "forbidden_origin",
            "Cross-origin write requests are not allowed",
        )
    }

    pub fn setup_required() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "setup_required",
            "Admin password has not been configured yet; complete POST /api/setup first",
        )
    }

    pub fn setup_already_completed() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "setup_already_completed",
            "Admin password has already been configured; reset it on the host if needed",
        )
    }

    pub fn rate_limited(retry_after_seconds: u64) -> Self {
        let secs = retry_after_seconds.max(1);
        let mut e = Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            format!("Too many failed login attempts; retry after {secs} second(s)"),
        );
        e.retry_after = Some(secs);
        e
    }

    pub fn validation(fields: Vec<(&'static str, String)>) -> Self {
        let map: Map<String, Value> = fields
            .into_iter()
            .map(|(key, message)| (key.to_string(), Value::String(message)))
            .collect();
        let mut e = Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_error",
            "Request validation failed",
        );
        e.fields = Some(map);
        e
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }

    pub fn unsupported_media_type() -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Content-Type must be application/json",
        )
    }

    pub fn payload_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "Request body is too large",
        )
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "Not found")
    }

    pub fn method_not_allowed() -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            "Method not allowed",
        )
    }

    /// 404 with a domain-specific code (e.g. `task_not_found`, `token_not_found`).
    pub fn not_found_code(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, code, message)
    }

    /// 409 conflict with a domain-specific code (e.g. `task_state_conflict`).
    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    /// 422 with a domain-specific code and optional per-field messages.
    pub fn unprocessable(
        code: &'static str,
        message: impl Into<String>,
        fields: Vec<(&'static str, String)>,
    ) -> Self {
        let mut e = Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, message);
        if !fields.is_empty() {
            e.fields = Some(
                fields
                    .into_iter()
                    .map(|(key, message)| (key.to_string(), Value::String(message)))
                    .collect(),
            );
        }
        e
    }

    /// 502 upstream engine failure.
    pub fn bad_gateway(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, code, message)
    }

    /// 503 engine not ready / unavailable.
    pub fn service_unavailable(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, code, message)
    }

    /// 403 with a domain-specific code.
    pub fn forbidden_code(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, code, message)
    }

    /// 500 with a safe, domain-specific message.
    pub fn server_error(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, code, message)
    }

    /// 500: log the real cause, never leak it to the client.
    pub fn internal(err: impl std::fmt::Display) -> Self {
        tracing::error!(error = %err, "internal server error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "Internal server error",
        )
    }
}

impl From<PasswordError> for AppError {
    fn from(err: PasswordError) -> Self {
        AppError::internal(err)
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let mut error = Map::new();
        error.insert("code".to_string(), Value::String(self.code.to_string()));
        error.insert("message".to_string(), Value::String(self.message.clone()));
        if let Some(fields) = self.fields {
            error.insert("fields".to_string(), Value::Object(fields));
        }
        let body = json!({ "error": Value::Object(error) });
        let mut response = (self.status, Json(body)).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(seconds) = self.retry_after {
            if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
                headers.insert(header::RETRY_AFTER, value);
            }
        }
        if let Some(value) = self.www_authenticate {
            headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static(value));
        }
        response
    }
}
