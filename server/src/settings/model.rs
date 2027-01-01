//! `AppSettings` / `SettingsPatch` shapes, serde defaults and fresh-install defaults.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::paths;

use super::constants::{FILE_ALLOCATION_FALLOC, PIKPAK_DEFAULT_ORIGIN};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub default_dir: String,
    #[serde(default = "default_max_concurrent")]
    pub max_concurrent: u32,
    #[serde(default)]
    pub global_download_limit: u64,
    #[serde(default = "default_split")]
    pub split: u32,
    #[serde(default = "default_max_connection_per_server")]
    pub max_connection_per_server: u32,
    #[serde(default = "default_file_allocation")]
    pub file_allocation: String,
    #[serde(default = "default_listen_port")]
    pub listen_port: u16,
    #[serde(default = "default_allowed_origins")]
    pub allowed_origins: Vec<String>,
}

fn default_max_concurrent() -> u32 {
    2
}
fn default_split() -> u32 {
    5
}
fn default_max_connection_per_server() -> u32 {
    5
}
pub(super) fn default_file_allocation() -> String {
    FILE_ALLOCATION_FALLOC.to_string()
}
fn default_listen_port() -> u16 {
    16800
}
fn default_allowed_origins() -> Vec<String> {
    vec![PIKPAK_DEFAULT_ORIGIN.to_string()]
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            default_dir: String::new(),
            max_concurrent: default_max_concurrent(),
            global_download_limit: 0,
            split: default_split(),
            max_connection_per_server: default_max_connection_per_server(),
            file_allocation: default_file_allocation(),
            listen_port: default_listen_port(),
            allowed_origins: default_allowed_origins(),
        }
    }
}

impl AppSettings {
    /// Defaults for a fresh DB: default_dir = first authorized dir (or empty), listen port
    /// = the port this process is actually configured to listen on.
    pub fn initial(authorized: &[PathBuf], listen_port: u16) -> Self {
        Self {
            default_dir: authorized
                .first()
                .map(|p| paths::display_path(p))
                .unwrap_or_default(),
            listen_port,
            ..Self::default()
        }
    }
}

/// Partial PATCH body; numeric fields use i64 so range errors become 422 fields (not 400s).
#[derive(Debug, Default, Deserialize)]
pub struct SettingsPatch {
    pub default_dir: Option<String>,
    pub max_concurrent: Option<i64>,
    pub global_download_limit: Option<i64>,
    pub split: Option<i64>,
    pub max_connection_per_server: Option<i64>,
    pub file_allocation: Option<String>,
    pub listen_port: Option<i64>,
    pub allowed_origins: Option<Vec<String>>,
}

impl SettingsPatch {
    pub fn is_empty(&self) -> bool {
        self.default_dir.is_none()
            && self.max_concurrent.is_none()
            && self.global_download_limit.is_none()
            && self.split.is_none()
            && self.max_connection_per_server.is_none()
            && self.file_allocation.is_none()
            && self.listen_port.is_none()
            && self.allowed_origins.is_none()
    }
}
