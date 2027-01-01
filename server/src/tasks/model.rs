//! Core task, snapshot and API error data types.

use serde::{Deserialize, Serialize};

use crate::engine::EngineInfo;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskFile {
    pub index: i64,
    pub path: String,
    pub name: String,
    pub length: u64,
    pub completed_length: u64,
    /// aria2 `selected`: whether this file is included in `select-file` downloads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub gid: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub total_bytes: u64,
    pub completed_bytes: u64,
    pub download_speed: u64,
    pub upload_speed: u64,
    pub eta_seconds: Option<u64>,
    pub connections: u64,
    pub dir: String,
    pub error_code: Option<i64>,
    pub error: Option<String>,
    pub files_count: u64,
    pub files: Vec<TaskFile>,
    pub queue_position: Option<i64>,
    pub added_at: Option<String>,
    pub completed_at: Option<String>,
    pub uris: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta_pending: Option<bool>,
    /// Magnet metadata resolved; the content download is held until the user confirms files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub awaiting_confirmation: Option<bool>,
    /// For a resolved magnet download: GID of the transient metadata download it replaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_gid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TaskStats {
    pub active: u32,
    pub waiting: u32,
    pub paused: u32,
    pub complete: u32,
    pub error: u32,
    pub total: u32,
    pub total_speed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub tasks: Vec<Task>,
    pub engine: Option<EngineInfo>,
    #[serde(rename = "serverTime", skip_serializing_if = "Option::is_none")]
    pub server_time: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutcomeError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct TaskMeta {
    pub gid: String,
    pub added_at: String,
    pub source: Option<String>,
    pub options_json: Option<String>,
    /// `pending` = magnet still needs the user to confirm files; `confirmed` = user confirmed;
    /// `metadata` = the transient metadata-only GID, hidden from snapshots.
    pub confirm_state: Option<String>,
    /// For the resolved content download: the original metadata GID.
    pub metadata_gid: Option<String>,
}

pub const CONFIRM_PENDING: &str = "pending";
pub const CONFIRM_CONFIRMED: &str = "confirmed";
pub const CONFIRM_METADATA: &str = "metadata";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
}

impl From<OutcomeError> for ApiErrorBody {
    fn from(error: OutcomeError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}
