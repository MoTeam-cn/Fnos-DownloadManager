//! Engine info snapshot exposed to the API and the state tracked by the sidecar manager.

use serde::{Deserialize, Serialize};

/// Matches web/src/types/api.ts EngineInfo (extra UI fields are camelCase).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EngineInfo {
    pub name: String,
    pub version: Option<String>,
    pub available: bool,
    /// running | starting | restarting | error | stopped | not_configured
    pub status: String,
    pub restarting: bool,
    #[serde(rename = "restartCount")]
    pub restart_count: u32,
    #[serde(rename = "lastError")]
    pub last_error: Option<String>,
}

impl EngineInfo {
    pub fn not_configured(last_error: Option<String>) -> Self {
        Self {
            name: "aria2".to_string(),
            version: None,
            available: false,
            status: "not_configured".to_string(),
            restarting: false,
            restart_count: 0,
            last_error,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct EngineState {
    pub(super) version: Option<String>,
    pub(super) available: bool,
    pub(super) status: String,
    pub(super) restarting: bool,
    pub(super) restart_count: u32,
    pub(super) last_error: Option<String>,
}

impl EngineState {
    pub(super) fn info(&self) -> EngineInfo {
        EngineInfo {
            name: "aria2".to_string(),
            version: self.version.clone(),
            available: self.available,
            status: self.status.clone(),
            restarting: self.restarting,
            restart_count: self.restart_count,
            last_error: self.last_error.clone(),
        }
    }
}
