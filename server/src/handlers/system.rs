//! `GET /api/system` (Bearer-protected): version, build, live engine info and uptime.
//! There is deliberately NO unauthenticated liveness/health endpoint anywhere.

use axum::extract::State;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::middleware::AuthContext;
use crate::clock::format_rfc3339;
use crate::engine::EngineInfo;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuildInfo {
    /// Short git SHA captured at compile time by build.rs ("unknown" without git).
    pub sha: String,
    /// Commit time (RFC3339) or build time when no git history is available.
    pub date: String,
    /// Cargo target triple the binary was built for.
    pub target: String,
    pub profile: String,
    pub os: String,
    pub arch: String,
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

/// `GET /api/system` -> build/version/uptime + live aria2 sidecar state.
pub async fn system(
    State(state): State<AppState>,
    Extension(_ctx): Extension<AuthContext>,
) -> Json<SystemInfo> {
    Json(collect_system_info(&state))
}

/// Build the `/api/system` payload from current state (also reused by `/api/diagnostics`).
pub fn collect_system_info(state: &AppState) -> SystemInfo {
    let now = state.clock.now_unix();
    SystemInfo {
        name: "modl".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        build: BuildInfo {
            sha: env!("MODL_BUILD_SHA").to_string(),
            date: env!("MODL_BUILD_DATE").to_string(),
            target: env!("MODL_BUILD_TARGET").to_string(),
            profile: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
            .to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
        },
        engine: state.engine.engine_info(),
        started_at: format_rfc3339(state.started_at_unix),
        uptime_seconds: now.saturating_sub(state.started_at_unix).max(0),
    }
}
