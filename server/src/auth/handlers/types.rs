//! Request and response payload types shared by the auth handlers.

use serde::{Deserialize, Serialize};

/// (rt.id, rt.sid, rt.expires_at, rt.used_at, s.expires_at, s.revoked_at, a.auth_version)
pub(super) type RefreshTokenRow = (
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
