//! `POST /api/auth/login`: password verification, rate limiting and session creation.

use std::net::IpAddr;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::auth::jwt::{random_token, sha256};
use crate::clock::format_rfc3339;
use crate::error::AppError;
use crate::extract::{ApiJson, ClientIp};
use crate::state::AppState;

use super::types::{LoginRequest, TokenResponse};

/// `POST /api/auth/login {password}` -> access JWT + rotating refresh token (new auth session).
pub async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(payload): ApiJson<LoginRequest>,
) -> Result<Response, AppError> {
    let now = state.clock.now_unix();
    if let Err(retry_after) = state.limiter.check(ip, now) {
        return Err(AppError::rate_limited(retry_after));
    }
    if payload.password.is_empty() {
        return Err(AppError::validation(vec![(
            "password",
            "Password is required".to_string(),
        )]));
    }

    let admin: Option<(String, i64)> =
        sqlx::query_as("SELECT password_hash, auth_version FROM admins WHERE id = 1")
            .fetch_optional(&state.db)
            .await
            .map_err(AppError::internal)?;
    let Some((password_hash, auth_version)) = admin else {
        return Err(AppError::setup_required());
    };

    let verified = state
        .passwords
        .verify(payload.password.clone(), password_hash)
        .await?;
    if !verified {
        state.limiter.record_failure(ip, now);
        return Err(AppError::invalid_credentials());
    }
    state.limiter.record_success(ip);

    let tokens = create_session(&state, ip, now, auth_version).await?;
    Ok((StatusCode::OK, Json(tokens)).into_response())
}

/// Create an `auth_sessions` row plus its first refresh token and access JWT.
async fn create_session(
    state: &AppState,
    ip: IpAddr,
    now: i64,
    auth_version: i64,
) -> Result<TokenResponse, AppError> {
    let sid = random_token(16);
    let refresh_token = random_token(32);
    let refresh_id = random_token(16);
    let refresh_hash = sha256(refresh_token.as_bytes());
    let refresh_expires_at = now.saturating_add(state.config.refresh_ttl_seconds);
    let now_text = format_rfc3339(now);
    let refresh_expires_text = format_rfc3339(refresh_expires_at);
    let access = state.jwt.issue(&sid, auth_version, now);
    let ip_text = ip.to_string();

    let mut tx = state.db.begin().await.map_err(AppError::internal)?;
    sqlx::query(
        "INSERT INTO auth_sessions (sid, created_at, expires_at, revoked_at, last_used_at, ip) \
         VALUES (?, ?, ?, NULL, ?, ?)",
    )
    .bind(sid.as_str())
    .bind(now_text.as_str())
    .bind(refresh_expires_text.as_str())
    .bind(now_text.as_str())
    .bind(ip_text.as_str())
    .execute(&mut *tx)
    .await
    .map_err(AppError::internal)?;
    sqlx::query(
        "INSERT INTO refresh_tokens (id, sid, token_hash, created_at, expires_at, used_at, replaced_by) \
         VALUES (?, ?, ?, ?, ?, NULL, NULL)",
    )
    .bind(refresh_id.as_str())
    .bind(sid.as_str())
    .bind(refresh_hash.as_slice())
    .bind(now_text.as_str())
    .bind(refresh_expires_text.as_str())
    .execute(&mut *tx)
    .await
    .map_err(AppError::internal)?;
    tx.commit().await.map_err(AppError::internal)?;

    Ok(TokenResponse {
        access_token: access.token,
        access_expires_at: format_rfc3339(access.expires_at),
        refresh_token,
        refresh_expires_at: refresh_expires_text,
    })
}
