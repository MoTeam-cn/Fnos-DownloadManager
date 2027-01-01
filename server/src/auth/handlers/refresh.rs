//! `POST /api/auth/refresh`: refresh-token rotation, replay detection and access JWT minting.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::auth::jwt::{random_token, sha256};
use crate::clock::{format_rfc3339, parse_rfc3339};
use crate::error::AppError;
use crate::extract::ApiJson;
use crate::state::AppState;

use super::session::revoke_session;
use super::types::{RefreshRequest, RefreshTokenRow, TokenResponse};

/// `POST /api/auth/refresh {refresh_token}` -> rotate refresh, mint new access JWT.
/// Re-submitting an already used refresh token revokes the whole auth session (replay detection).
pub async fn refresh(
    State(state): State<AppState>,
    ApiJson(payload): ApiJson<RefreshRequest>,
) -> Result<Response, AppError> {
    let now = state.clock.now_unix();
    let token = payload.refresh_token.trim();
    if token.is_empty() {
        return Err(AppError::validation(vec![(
            "refresh_token",
            "Refresh token is required".to_string(),
        )]));
    }
    let token_hash = sha256(token.as_bytes());

    let row: Option<RefreshTokenRow> = sqlx::query_as(
            "SELECT rt.id, rt.sid, rt.expires_at, rt.used_at, s.expires_at, s.revoked_at, a.auth_version \
             FROM refresh_tokens rt \
             JOIN auth_sessions s ON s.sid = rt.sid \
             JOIN admins a ON a.id = 1 \
             WHERE rt.token_hash = ?",
        )
        .bind(token_hash.as_slice())
        .fetch_optional(&state.db)
        .await
        .map_err(AppError::internal)?;
    let Some((
        old_id,
        sid,
        token_expires_at,
        used_at,
        session_expires_at,
        revoked_at,
        auth_version,
    )) = row
    else {
        return Err(AppError::invalid_token_msg("Refresh token is invalid"));
    };
    let now_text = format_rfc3339(now);

    // Replay detection: any token that was already rotated revokes the entire session.
    if used_at.is_some() {
        revoke_session(&state.db, &sid, &now_text).await?;
        tracing::warn!(%sid, "refresh token reuse detected; auth session revoked");
        return Err(AppError::invalid_token_msg(
            "Refresh token reuse detected; the auth session has been revoked",
        ));
    }
    if revoked_at.is_some() {
        return Err(AppError::invalid_token_msg("Refresh token is invalid"));
    }
    let token_expiry = parse_rfc3339(&token_expires_at)
        .ok_or_else(|| AppError::invalid_token_msg("Refresh token is invalid"))?;
    let session_expiry = parse_rfc3339(&session_expires_at)
        .ok_or_else(|| AppError::invalid_token_msg("Refresh token is invalid"))?;
    if token_expiry <= now || session_expiry <= now {
        return Err(AppError::token_expired_msg("Refresh token has expired"));
    }

    // Rotate inside one transaction with a conditional UPDATE so exactly one caller can win.
    let new_refresh_token = random_token(32);
    let new_refresh_id = random_token(16);
    let new_refresh_hash = sha256(new_refresh_token.as_bytes());
    let new_expires_at = now.saturating_add(state.config.refresh_ttl_seconds);
    let new_expires_text = format_rfc3339(new_expires_at);

    let mut tx = state.db.begin().await.map_err(AppError::internal)?;
    let claimed = sqlx::query(
        "UPDATE refresh_tokens SET used_at = ?, replaced_by = ? WHERE id = ? AND used_at IS NULL",
    )
    .bind(now_text.as_str())
    .bind(new_refresh_id.as_str())
    .bind(old_id.as_str())
    .execute(&mut *tx)
    .await
    .map_err(AppError::internal)?
    .rows_affected();
    if claimed == 0 {
        // Lost a race with another refresh of the same token: treat it as reuse and revoke.
        sqlx::query("UPDATE auth_sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE sid = ?")
            .bind(now_text.as_str())
            .bind(sid.as_str())
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?;
        tx.commit().await.map_err(AppError::internal)?;
        tracing::warn!(%sid, "concurrent refresh reuse detected; auth session revoked");
        return Err(AppError::invalid_token_msg(
            "Refresh token reuse detected; the auth session has been revoked",
        ));
    }
    let session_updated = sqlx::query(
        "UPDATE auth_sessions SET expires_at = ?, last_used_at = ? WHERE sid = ? AND revoked_at IS NULL",
    )
    .bind(new_expires_text.as_str())
    .bind(now_text.as_str())
    .bind(sid.as_str())
    .execute(&mut *tx)
    .await
    .map_err(AppError::internal)?
    .rows_affected();
    if session_updated == 0 {
        // The session was revoked concurrently (logout / password change): abort the rotation.
        tx.rollback().await.map_err(AppError::internal)?;
        return Err(AppError::invalid_token_msg("Refresh token is invalid"));
    }
    sqlx::query(
        "INSERT INTO refresh_tokens (id, sid, token_hash, created_at, expires_at, used_at, replaced_by) \
         VALUES (?, ?, ?, ?, ?, NULL, NULL)",
    )
    .bind(new_refresh_id.as_str())
    .bind(sid.as_str())
    .bind(new_refresh_hash.as_slice())
    .bind(now_text.as_str())
    .bind(new_expires_text.as_str())
    .execute(&mut *tx)
    .await
    .map_err(AppError::internal)?;
    tx.commit().await.map_err(AppError::internal)?;

    let access = state.jwt.issue(&sid, auth_version, now);
    Ok((
        StatusCode::OK,
        Json(TokenResponse {
            access_token: access.token,
            access_expires_at: format_rfc3339(access.expires_at),
            refresh_token: new_refresh_token,
            refresh_expires_at: new_expires_text,
        }),
    )
        .into_response())
}
