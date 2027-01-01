//! Public data shapes for the diagnostics bundle and the limits reported by the API.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::debug_logs::{DebugLogEntry, DebugLogStats};
use crate::handlers::system::SystemInfo;
use crate::settings::AppSettings;

use super::super::limits::{MAX_BUNDLE_BYTES, MAX_LOG_FILES, MAX_LOG_TAIL_BYTES};

/// Limits / format description exposed by GET /api/diagnostics/info.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BundleLimits {
    pub format: String,
    pub max_bytes: u64,
    pub per_file_tail_bytes: u64,
    pub max_log_files: usize,
    pub max_ring_entries: usize,
}

pub fn bundle_limits() -> BundleLimits {
    BundleLimits {
        format: "zip".to_string(),
        max_bytes: MAX_BUNDLE_BYTES as u64,
        per_file_tail_bytes: MAX_LOG_TAIL_BYTES as u64,
        max_log_files: MAX_LOG_FILES,
        max_ring_entries: crate::debug_logs::RING_CAPACITY,
    }
}

/// Everything the bundle builder needs; assembled by the handler (or a test).
pub struct BundleInput<'a> {
    pub now_unix: i64,
    pub system: &'a SystemInfo,
    pub listen_port: u16,
    pub pid: u32,
    pub data_dir: &'a Path,
    pub db_size_bytes: u64,
    pub task_meta_count: i64,
    pub settings: &'a AppSettings,
    pub authorized_dirs: &'a [String],
    /// Newest first, as returned by debug_logs::snapshot_all().
    pub ring_entries: &'a [DebugLogEntry],
    pub ring_stats: &'a DebugLogStats,
    pub max_bytes: usize,
}

/// One entry written into the archive (also used to describe the archive to the user).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BundleFile {
    /// Path relative to the archive root folder.
    pub name: String,
    pub size_bytes: usize,
    pub truncated: bool,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct Bundle {
    pub filename: String,
    pub bytes: Vec<u8>,
    pub files: Vec<BundleFile>,
    pub warnings: Vec<String>,
}
