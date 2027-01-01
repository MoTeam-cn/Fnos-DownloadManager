//! Request and response payload types for the task REST handlers.

use serde::{Deserialize, Serialize};

use crate::tasks::{OutcomeError, Task};

pub const MAX_TORRENT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Deserialize, Default)]
pub struct AddUriInput {
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub options: Option<AddTaskOptions>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AddTaskOptions {
    #[serde(default)]
    pub max_download_limit: Option<i64>,
    #[serde(default)]
    pub split: Option<i64>,
    #[serde(default)]
    pub max_connection_per_server: Option<i64>,
    #[serde(default)]
    pub user_agent: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AddUriOutcome {
    pub input: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<OutcomeError>,
}

#[derive(Debug, Serialize)]
pub struct AddTorrentOutcome {
    pub file_name: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<OutcomeError>,
}

#[derive(Debug, Serialize)]
pub struct BulkOutcome {
    pub gid: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct DeleteQuery {
    #[serde(default, rename = "deleteFiles", alias = "delete_files")]
    pub delete_files: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct BulkInput {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub gids: Vec<String>,
    #[serde(default, rename = "deleteFiles", alias = "delete_files")]
    pub delete_files: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ConfirmInput {
    /// aria2 1-based file indexes to download; omitted/`null` means all files.
    #[serde(
        default,
        rename = "fileIndexes",
        alias = "file_indexes",
        alias = "files"
    )]
    pub file_indexes: Option<Vec<i64>>,
}
