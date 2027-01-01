//! Safe task-file deletion planning plus single-task removal.

use std::path::PathBuf;

use axum::extract::{Path, Query, State};
use axum::Json;
use serde_json::{json, Value};

use crate::error::AppError;
use crate::paths;
use crate::state::AppState;
use crate::tasks;

use super::common::{control_error, ensure_engine, tell_status_raw};
use super::types::DeleteQuery;

/// Validate all task files and resolve the real paths to delete BEFORE touching anything.
/// Rejects symlinks, path escapes, and anything outside the authorized roots.
fn plan_delete_files(state: &AppState, raw: &Value) -> Result<Vec<PathBuf>, AppError> {
    let authorized = paths::clean_roots(&state.authorized_dirs());
    if authorized.is_empty() {
        return Err(AppError::unprocessable(
            "dir_not_allowed",
            "没有 fnOS 授权目录，无法安全删除任务文件。",
            vec![],
        ));
    }
    let task_dir = raw.get("dir").and_then(Value::as_str).unwrap_or("");
    let task_dir_clean = paths::clean_absolute(task_dir).ok_or_else(|| {
        AppError::unprocessable(
            "dir_not_allowed",
            "任务目录无效，已取消删除任务文件。",
            vec![],
        )
    })?;
    if !authorized
        .iter()
        .any(|root| task_dir_clean.starts_with(root))
    {
        return Err(AppError::conflict(
            "delete_files_unsafe",
            "任务目录不在 fnOS 授权目录内，已取消删除任务文件。",
        ));
    }
    // Symlink-aware validation of the task dir itself (if it exists).
    paths::resolve_dir_in_roots(task_dir, &state.authorized_dirs(), false).map_err(|error| {
        AppError::conflict(
            "delete_files_unsafe",
            format!(
                "任务目录无法安全验证，已取消删除任务文件：{}",
                error.message()
            ),
        )
    })?;

    let files = raw
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut planned: Vec<PathBuf> = Vec::new();
    for file in files {
        let Some(path_str) = file.get("path").and_then(Value::as_str) else {
            continue;
        };
        if path_str.trim().is_empty() {
            continue;
        }
        let Some(cleaned) = paths::clean_absolute(path_str) else {
            return Err(AppError::conflict(
                "delete_files_unsafe",
                "任务文件路径无效，已取消删除任务文件。",
            ));
        };
        if !cleaned.starts_with(&task_dir_clean)
            || !authorized.iter().any(|root| cleaned.starts_with(root))
        {
            return Err(AppError::conflict(
                "delete_files_unsafe",
                "任务文件不在任务目录或 fnOS 授权目录内，已取消删除任务文件。",
            ));
        }
        match std::fs::symlink_metadata(&cleaned) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(AppError::server_error(
                    "delete_files_failed",
                    format!("无法检查任务文件，已取消删除：{error}"),
                ))
            }
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(AppError::conflict(
                        "delete_files_unsafe",
                        "任务文件是符号链接，出于安全考虑已取消删除任务文件。",
                    ));
                }
                if !metadata.is_file() {
                    continue;
                }
                let real = std::fs::canonicalize(&cleaned).map_err(|error| {
                    AppError::server_error(
                        "delete_files_failed",
                        format!("无法解析任务文件真实路径，已取消删除：{error}"),
                    )
                })?;
                let inside = authorized.iter().any(|root| {
                    std::fs::canonicalize(root)
                        .map(|real_root| real.starts_with(&real_root) && real != real_root)
                        .unwrap_or(false)
                });
                if !inside {
                    return Err(AppError::conflict(
                        "delete_files_unsafe",
                        "任务文件的真实路径不在 fnOS 授权目录内，已取消删除任务文件。",
                    ));
                }
                if !planned.contains(&real) {
                    planned.push(real);
                }
            }
        }
    }
    Ok(planned)
}

fn delete_planned_files(files: &[PathBuf]) -> Result<(), AppError> {
    let mut failures: Vec<String> = Vec::new();
    for path in files {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => failures.push(format!("{}：{error}", path.display())),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::server_error(
            "delete_files_failed",
            format!("任务已移除，但部分文件删除失败：{}", failures.join("；")),
        ))
    }
}

pub(super) async fn remove_one(
    state: &AppState,
    gid: &str,
    delete_files: bool,
) -> Result<(), AppError> {
    ensure_engine(state)?;
    let raw = tell_status_raw(state, gid).await?;
    let status = raw
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    // Plan (and validate) file deletion before removing the task from aria2.
    let planned = if delete_files {
        plan_delete_files(state, &raw)?
    } else {
        Vec::new()
    };
    if matches!(status.as_str(), "active" | "waiting" | "paused") {
        state
            .engine
            .call("aria2.remove", vec![json!(gid)])
            .await
            .map_err(control_error)?;
    }
    match state
        .engine
        .call("aria2.removeDownloadResult", vec![json!(gid)])
        .await
    {
        Ok(_) => {}
        Err(error) if error.is_not_found() => {}
        Err(error) => return Err(control_error(error)),
    }
    tasks::remove_task_meta(&state.db, gid).await;
    if delete_files {
        delete_planned_files(&planned)?;
    }
    Ok(())
}

/// DELETE /api/tasks/:gid?deleteFiles=false
pub async fn delete_task(
    State(state): State<AppState>,
    Path(gid): Path<String>,
    Query(query): Query<DeleteQuery>,
) -> Result<Json<Value>, AppError> {
    remove_one(&state, &gid, query.delete_files.unwrap_or(false)).await?;
    state.hub.notify();
    Ok(Json(json!({ "ok": true })))
}
