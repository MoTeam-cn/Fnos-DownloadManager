//! `POST /api/auth/password`: authenticated admin password change with full session revocation.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde_json::json;

use crate::auth::middleware::AuthContext;
use crate::auth::password::validate_new_password;
use crate::clock::format_rfc3339;
use crate::error::AppError;
use crate::extract::ApiJson;
use crate::state::AppState;

use super::types::ChangePasswordRequest;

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
