//! `GET /api/local-files?dir=` — read-only recursive listing of files under an authorized
//! directory, used to generate a local-files list for the PikPakWeb comparison.

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;

use crate::error::AppError;
use crate::local_files::{self, LocalFilesResult, ScanError};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct LocalFilesQuery {
    dir: Option<String>,
}

/// Read-only: never writes or deletes anything. Runs on a blocking worker because the walk
/// may stat many entries.
pub async fn list_local_files(
    State(state): State<AppState>,
    Query(query): Query<LocalFilesQuery>,
) -> Result<Json<LocalFilesResult>, AppError> {
    let dir = query.dir.unwrap_or_default();
    if dir.trim().is_empty() {
        return Err(AppError::unprocessable(
            "invalid_dir",
            "请选择或填写要扫描的本机目录。",
            vec![("dir", "目录不能为空。".to_string())],
        ));
    }
    let roots = state.authorized_dirs();
    let checked_at = crate::clock::format_rfc3339(state.clock.now_unix());
    let result = tokio::task::spawn_blocking(move || {
        local_files::scan_local_files(&dir, &roots, &checked_at)
    })
    .await
    .map_err(|error| {
        tracing::warn!(%error, "local files scan worker failed");
        AppError::server_error("local_files_failed", "读取本机目录失败，请稍后重试。")
    })?
    .map_err(map_scan_error)?;
    Ok(Json(result))
}

fn map_scan_error(error: ScanError) -> AppError {
    match error {
        ScanError::Invalid => AppError::unprocessable(
            "invalid_dir",
            "目录必须是已授权目录下的绝对路径，且不能包含 ..。",
            vec![("dir", "目录路径无效。".to_string())],
        ),
        ScanError::NotAuthorized => AppError::forbidden_code(
            "dir_not_authorized",
            "目录不在 fnOS 授权目录范围内，无法扫描。",
        ),
        ScanError::NotFound => AppError::not_found_code("dir_not_found", "扫描目录不存在。"),
        ScanError::NotDir => {
            AppError::unprocessable("invalid_dir", "扫描路径不是目录。", Vec::new())
        }
        ScanError::Unsafe => AppError::forbidden_code(
            "path_unsafe",
            "目录是符号链接或指向授权目录之外，无法扫描。",
        ),
        ScanError::Unavailable => {
            AppError::server_error("local_files_failed", "读取本机目录失败，请稍后重试。")
        }
    }
}
