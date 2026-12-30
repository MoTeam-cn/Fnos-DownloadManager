//! First-run admin setup. `GET /api/setup` is the ONLY unauthenticated read (a boolean),
//! and `POST /api/setup` works exactly once.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::password::validate_new_password;
use crate::clock::format_rfc3339;
use crate::error::AppError;
use crate::extract::ApiJson;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SetupStatus {
    #[serde(rename = "needsSetup")]
    pub needs_setup: bool,
}

#[derive(Debug, Deserialize)]
pub struct SetupRequest {
    #[serde(default)]
    pub password: String,
}

/// `GET /api/setup` -> `{ "needsSetup": true | false }` (public).
pub async fn get_setup(State(state): State<AppState>) -> Result<Json<SetupStatus>, AppError> {
    let existing: Option<i64> = sqlx::query_scalar("SELECT 1 FROM admins WHERE id = 1")
        .fetch_optional(&state.db)
        .await
        .map_err(AppError::internal)?;
    Ok(Json(SetupStatus {
        needs_setup: existing.is_none(),
    }))
}

/// `POST /api/setup {password}` -> 201 `{ "ok": true }`; only possible while no admin exists.
pub async fn post_setup(
    State(state): State<AppState>,
    ApiJson(payload): ApiJson<SetupRequest>,
) -> Result<Response, AppError> {
    // Cheap precondition first: after setup this endpoint only ever returns 409.
    let existing: Option<i64> = sqlx::query_scalar("SELECT 1 FROM admins WHERE id = 1")
        .fetch_optional(&state.db)
        .await
        .map_err(AppError::internal)?;
    if existing.is_some() {
        return Err(AppError::setup_already_completed());
    }
    if let Err(message) = validate_new_password(&payload.password) {
        return Err(AppError::validation(vec![(
            "password",
            message.to_string(),
        )]));
    }

    let password_hash = state.passwords.hash(payload.password).await?;
    let now_text = format_rfc3339(state.clock.now_unix());
    // Atomic single-admin insert: concurrent setup attempts cannot both succeed.
    let inserted = sqlx::query(
        "INSERT INTO admins (id, password_hash, auth_version, created_at) \
         VALUES (1, ?, 1, ?) ON CONFLICT(id) DO NOTHING",
    )
    .bind(password_hash.as_str())
    .bind(now_text.as_str())
    .execute(&state.db)
    .await
    .map_err(AppError::internal)?
    .rows_affected();
    if inserted == 0 {
        return Err(AppError::setup_already_completed());
    }
    Ok((StatusCode::CREATED, Json(json!({ "ok": true }))).into_response())
}
