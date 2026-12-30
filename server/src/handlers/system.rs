//! `GET /api/system` (Bearer-protected): version, build, engine placeholder and uptime.
//! There is deliberately NO unauthenticated liveness/health endpoint anywhere.

use axum::extract::State;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::middleware::AuthContext;
use crate::clock::format_rfc3339;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuildInfo {
    pub profile: String,
    pub os: String,
    pub arch: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EngineInfo {
    pub name: String,
    pub version: Option<String>,
    pub available: bool,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SystemInfo {
    pub name: String,
    pub version: String,
    pub build: BuildInfo,
    pub engine: EngineInfo,
    pub started_at: String,
    pub uptime_seconds: i64,
}

/// `GET /api/system` -> build/version/uptime; aria2 is not integrated yet (S1).
pub async fn system(
    State(state): State<AppState>,
    Extension(_ctx): Extension<AuthContext>,
) -> Json<SystemInfo> {
    let now = state.clock.now_unix();
    Json(SystemInfo {
        name: "modl".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        build: BuildInfo {
            profile: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
            .to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
        },
        engine: EngineInfo {
            name: "aria2".to_string(),
            version: None,
            available: false,
            status: "not_configured".to_string(),
        },
        started_at: format_rfc3339(state.started_at_unix),
        uptime_seconds: now.saturating_sub(state.started_at_unix).max(0),
    })
}
