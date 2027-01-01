//! Session revocation handlers: logout, logout-all and the shared `revoke_session` helper.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde_json::json;

use crate::auth::middleware::AuthContext;
use crate::clock::format_rfc3339;
use crate::error::AppError;
use crate::state::AppState;

pub(super) async fn revoke_session(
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
