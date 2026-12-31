//! Bearer access-JWT middleware for every protected `/api/*` route.
//!
//! Per request: parse `Authorization: Bearer <jwt>` only (no cookies, no query token),
//! verify the JWT strictly, then do a single SQLite lookup joining the single admin row and
//! the auth session. `auth_version` mismatch, a revoked session or a missing session all
//! yield 401 `invalid_token`; an expired JWT yields 401 `token_expired`.

use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap};
use axum::middleware::Next;
use axum::response::Response;

use crate::auth::jwt::TokenError;
use crate::auth::signature::{body_digest, SignedHeaders};
use crate::clock::parse_rfc3339;
use crate::error::AppError;
use crate::state::AppState;

/// Upper bound for buffering a signed direct-API request body while hashing it.
const MAX_SIGNED_BODY_BYTES: usize = 16 * 1024 * 1024 + 1;

/// Verified admin identity for the current request, inserted into request extensions.
#[derive(Debug, Clone)]
pub struct AuthContext {
    pub admin_id: i64,
    pub sid: String,
    pub auth_version: i64,
    pub role: String,
    pub jti: String,
    pub session_expires_at: String,
    pub admin_created_at: String,
}

/// Extract the token from a strict `Authorization: Bearer <token>` header.
/// Returns `None` for missing headers, other schemes, empty tokens or embedded whitespace.
pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, rest) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return None;
    }
    Some(token)
}

pub async fn require_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let token = bearer_token(request.headers())
        .map(str::to_owned)
        .ok_or_else(AppError::invalid_token)?;
    let now = state.clock.now_unix();
    let claims = match state.jwt.verify(&token, now) {
        Ok(claims) => claims,
        Err(TokenError::Expired) => return Err(AppError::token_expired()),
        Err(TokenError::Invalid) => return Err(AppError::invalid_token()),
    };

    // One SQLite read: admin auth_version + the session this JWT is bound to.
    let row: Option<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT a.auth_version, a.created_at, s.expires_at, s.revoked_at \
         FROM admins a, auth_sessions s \
         WHERE a.id = 1 AND s.sid = ?",
    )
    .bind(claims.sid.as_str())
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::internal)?;

    let Some((auth_version, admin_created_at, session_expires_at, revoked_at)) = row else {
        // Unknown session (never existed, or the admin was reset).
        return Err(AppError::invalid_token());
    };
    if revoked_at.is_some() || auth_version != claims.av {
        return Err(AppError::invalid_token());
    }
    let session_expiry = parse_rfc3339(&session_expires_at).ok_or_else(AppError::invalid_token)?;
    if session_expiry <= now {
        return Err(AppError::token_expired());
    }

    // Every protected direct API call must also carry the three signature headers. The JSON-RPC
    // route and public routes never pass through this middleware. We hash the exact body bytes;
    // multipart uploads are signed without body binding because browsers generate the boundary
    // themselves (the one-time nonce still prevents replay).
    let signed = SignedHeaders::from_headers(request.headers())?;
    let is_multipart = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .to_ascii_lowercase()
                .starts_with("multipart/form-data")
        });
    let (parts, request_body) = request.into_parts();
    let (request_body, digest) = if is_multipart {
        (request_body, "-".to_string())
    } else {
        let bytes = to_bytes(request_body, MAX_SIGNED_BODY_BYTES)
            .await
            .map_err(|_| AppError::payload_too_large())?;
        let digest = body_digest(&bytes);
        (Body::from(bytes), digest)
    };
    state.signature.verify(
        &token,
        parts.method.as_str(),
        parts.uri.path(),
        parts.uri.query().unwrap_or(""),
        &digest,
        &signed,
        now,
    )?;
    let mut request = Request::from_parts(parts, request_body);
    request.extensions_mut().insert(AuthContext {
        admin_id: 1,
        sid: claims.sid,
        auth_version,
        role: claims.role,
        jti: claims.jti,
        session_expires_at,
        admin_created_at,
    });
    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn bearer_parsing_is_strict() {
        assert_eq!(
            bearer_token(&headers("Bearer abc.def.ghi")),
            Some("abc.def.ghi")
        );
        assert_eq!(bearer_token(&headers("bearer abc")), Some("abc"));
        assert_eq!(bearer_token(&headers("BEARER  abc  ")), Some("abc"));
        assert_eq!(bearer_token(&headers("Basic abc")), None);
        assert_eq!(bearer_token(&headers("Bearer")), None);
        assert_eq!(bearer_token(&headers("Bearer ")), None);
        assert_eq!(bearer_token(&headers("Bearer a b")), None);
        assert_eq!(bearer_token(&HeaderMap::new()), None);
    }
}
