//! Admin authentication endpoints and token lifecycle.
//!
//! Zero cookies: login/refresh return tokens only in the JSON body; access tokens go in
//! `Authorization: Bearer`, refresh tokens go only to `POST /api/auth/refresh`.

pub mod jwt;
pub mod limiter;
pub mod middleware;
pub mod password;
pub mod reset;
pub mod signature;
pub mod signer_script;

use std::net::IpAddr;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::clock::{format_rfc3339, parse_rfc3339};
use crate::error::AppError;
use crate::extract::{ApiJson, ClientIp};
use crate::state::AppState;

use self::jwt::{random_token, sha256};
use self::middleware::AuthContext;
use self::password::validate_new_password;

/// (rt.id, rt.sid, rt.expires_at, rt.used_at, s.expires_at, s.revoked_at, a.auth_version)
type RefreshTokenRow = (
    String,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
    i64,
);

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    #[serde(default)]
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct RefreshRequest {
    #[serde(default)]
    pub refresh_token: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    #[serde(default)]
    pub current_password: String,
    #[serde(default)]
    pub new_password: String,
}

/// Response of login and refresh (snake_case as fixed by design §5.7). No cookie is ever set.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenResponse {
    pub access_token: String,
    pub access_expires_at: String,
    pub refresh_token: String,
    pub refresh_expires_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MeResponse {
    pub id: i64,
    pub username: String,
    pub role: String,
    pub auth_version: i64,
    pub session_id: String,
    pub session_expires_at: String,
    pub created_at: String,
}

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

async fn revoke_session(
    pool: &sqlx::SqlitePool,
    sid: &str,
    now_text: &str,
) -> Result<(), AppError> {
    sqlx::query("UPDATE auth_sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE sid = ?")
        .bind(now_text)
        .bind(sid)
        .execute(pool)
        .await
        .map_err(AppError::internal)?;
    Ok(())
}

/// `POST /api/auth/logout` (Bearer) -> revoke the current auth session (all its refresh tokens).
pub async fn logout(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthContext>,
) -> Result<Response, AppError> {
    let now_text = format_rfc3339(state.clock.now_unix());
    revoke_session(&state.db, &ctx.sid, &now_text).await?;
    Ok(Json(json!({ "ok": true })).into_response())
}

/// `POST /api/auth/logout-all` (Bearer) -> revoke every session and bump `auth_version`.
pub async fn logout_all(
    State(state): State<AppState>,
    Extension(_ctx): Extension<AuthContext>,
) -> Result<Response, AppError> {
    let now_text = format_rfc3339(state.clock.now_unix());
    let mut tx = state.db.begin().await.map_err(AppError::internal)?;
    let revoked_sessions =
        sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE revoked_at IS NULL")
            .bind(now_text.as_str())
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?
            .rows_affected();
    sqlx::query("UPDATE admins SET auth_version = auth_version + 1 WHERE id = 1")
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
    tx.commit().await.map_err(AppError::internal)?;
    Ok(Json(json!({ "ok": true, "revoked_sessions": revoked_sessions })).into_response())
}

/// `POST /api/auth/password` (Bearer) { current_password, new_password }.
/// On success: new Argon2id hash, `auth_version + 1`, every session revoked (all access and
/// refresh tokens die immediately; the client must log in again with the new password).
pub async fn change_password(
    State(state): State<AppState>,
    Extension(_ctx): Extension<AuthContext>,
    ApiJson(payload): ApiJson<ChangePasswordRequest>,
) -> Result<Response, AppError> {
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    if payload.current_password.is_empty() {
        fields.push((
            "current_password",
            "Current password is required".to_string(),
        ));
    }
    if let Err(message) = validate_new_password(&payload.new_password) {
        fields.push(("new_password", message.to_string()));
    }
    if !fields.is_empty() {
        return Err(AppError::validation(fields));
    }

    let admin: Option<(String, i64)> =
        sqlx::query_as("SELECT password_hash, auth_version FROM admins WHERE id = 1")
            .fetch_optional(&state.db)
            .await
            .map_err(AppError::internal)?;
    let Some((current_hash, _auth_version)) = admin else {
        return Err(AppError::invalid_token());
    };
    let verified = state
        .passwords
        .verify(payload.current_password, current_hash)
        .await?;
    if !verified {
        return Err(AppError::invalid_current_password());
    }

    let new_hash = state.passwords.hash(payload.new_password).await?;
    let now_text = format_rfc3339(state.clock.now_unix());
    let mut tx = state.db.begin().await.map_err(AppError::internal)?;
    let updated = sqlx::query(
        "UPDATE admins SET password_hash = ?, auth_version = auth_version + 1 WHERE id = 1",
    )
    .bind(new_hash.as_str())
    .execute(&mut *tx)
    .await
    .map_err(AppError::internal)?
    .rows_affected();
    if updated != 1 {
        tx.rollback().await.map_err(AppError::internal)?;
        return Err(AppError::invalid_token());
    }
    sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE revoked_at IS NULL")
        .bind(now_text.as_str())
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
    tx.commit().await.map_err(AppError::internal)?;
    Ok(Json(json!({ "ok": true })).into_response())
}

/// `GET /api/auth/me` (Bearer) -> current admin + session identity.
pub async fn me(Extension(ctx): Extension<AuthContext>) -> Json<MeResponse> {
    Json(MeResponse {
        id: ctx.admin_id,
        username: "admin".to_string(),
        role: ctx.role,
        auth_version: ctx.auth_version,
        session_id: ctx.sid,
        session_expires_at: ctx.session_expires_at,
        created_at: ctx.admin_created_at,
    })
}
