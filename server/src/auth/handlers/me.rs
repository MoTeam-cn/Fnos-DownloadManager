//! `GET /api/auth/me`: current admin and session identity.

use axum::{Extension, Json};

use crate::auth::middleware::AuthContext;

use super::types::MeResponse;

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
