//! Shared aria2 engine guards, directory resolution, option mapping and error helpers.

use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::error::AppError;
use crate::paths::{self, DirError};
use crate::settings;
use crate::state::AppState;
use crate::tasks;

use super::types::AddTaskOptions;

pub(super) fn ensure_engine(state: &AppState) -> Result<(), AppError> {
    if state.engine.has_endpoint() {
        Ok(())
    } else {
        Err(AppError::service_unavailable(
            "engine_unavailable",
            "下载引擎尚未就绪，请稍后重试。",
        ))
    }
}

fn dir_error_to_app(error: DirError) -> AppError {
    let code = match &error {
        DirError::Invalid(_) => "invalid_dir",
        DirError::NotAllowed => "dir_not_allowed",
        DirError::Unavailable(_) => "dir_unavailable",
    };
    let message = error.message();
    AppError::unprocessable(code, message.clone(), vec![("dir", message)])
}

/// Resolve the request directory: explicit `dir` or settings.default_dir, must be inside
/// fnOS authorized roots. With `create = true` missing subdirectories are created (and
/// re-verified after symlink-aware canonicalization).
pub(super) async fn resolve_request_dir(
    state: &AppState,
    raw_dir: Option<&str>,
    create: bool,
) -> Result<PathBuf, AppError> {
    let authorized = &state.authorized_dirs();
    if authorized.is_empty() {
        return Err(AppError::unprocessable(
            "no_authorized_dir",
            "尚未配置 fnOS 授权目录，无法添加下载任务。请先在飞牛应用设置中授权至少一个目录。",
            vec![],
        ));
    }
    // Do not trim the supplied directory: fnOS shared-folder names may end with a space.
    let candidate = match raw_dir.filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => dir.to_string(),
        None => {
            let saved =
                settings::load_settings(&state.db, authorized, state.config.listen.port()).await;
            if saved.default_dir.is_empty() {
                return Err(AppError::unprocessable(
                    "no_authorized_dir",
                    "尚未设置默认下载目录（default_dir），请先到设置页选择目录。",
                    vec![],
                ));
            }
            saved.default_dir
        }
    };
    paths::resolve_dir_in_roots(&candidate, authorized, create).map_err(dir_error_to_app)
}

/// Validate AddTaskOptions and map them to aria2 option strings (without `dir`).
pub(super) fn build_add_options(
    options: &Option<AddTaskOptions>,
) -> Result<Map<String, Value>, Vec<(&'static str, String)>> {
    let mut map = Map::new();
    let Some(options) = options else {
        return Ok(map);
    };
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    if let Some(limit) = options.max_download_limit {
        if limit < 0 {
            fields.push((
                "options.max_download_limit",
                "单任务限速不能为负数（KiB/s）。".to_string(),
            ));
        } else if limit > 0 {
            map.insert(
                "max-download-limit".to_string(),
                Value::String(limit.saturating_mul(1024).to_string()),
            );
        }
    }
    if let Some(split) = options.split {
        if !(1..=16).contains(&split) {
            fields.push((
                "options.split",
                "每任务连接数需为 1–16 的整数。".to_string(),
            ));
        } else {
            map.insert("split".to_string(), Value::String(split.to_string()));
        }
    }
    if let Some(value) = options.max_connection_per_server {
        if !(1..=16).contains(&value) {
            fields.push((
                "options.max_connection_per_server",
                "每服务器连接数需为 1–16 的整数。".to_string(),
            ));
        } else {
            map.insert(
                "max-connection-per-server".to_string(),
                Value::String(value.to_string()),
            );
        }
    }
    if let Some(user_agent) = &options.user_agent {
        let trimmed = user_agent.trim();
        if trimmed.chars().count() > 512 {
            fields.push((
                "options.user_agent",
                "User-Agent 不能超过 512 个字符。".to_string(),
            ));
        } else if !trimmed.is_empty() {
            map.insert("user-agent".to_string(), Value::String(trimmed.to_string()));
        }
    }
    if fields.is_empty() {
        Ok(map)
    } else {
        Err(fields)
    }
}

pub(super) fn control_error(error: crate::engine::EngineError) -> AppError {
    use crate::engine::EngineError;
    match &error {
        EngineError::Rpc { message, .. } => {
            let lower = message.to_ascii_lowercase();
            if lower.contains("not found") {
                AppError::not_found_code("task_not_found", "任务不存在或已被移除。")
            } else if lower.contains("cannot be")
                || lower.contains("not paused")
                || lower.contains("not active")
                || lower.contains("not waiting")
            {
                AppError::conflict(
                    "task_state_conflict",
                    format!("任务当前状态不允许该操作：{message}"),
                )
            } else {
                tasks::engine_error_to_app(error)
            }
        }
        _ => tasks::engine_error_to_app(error),
    }
}

pub(super) async fn tell_status_raw(state: &AppState, gid: &str) -> Result<Value, AppError> {
    state
        .engine
        .call("aria2.tellStatus", vec![Value::String(gid.to_string())])
        .await
        .map_err(control_error)
}

pub(super) fn state_conflict(message: &str) -> AppError {
    AppError::conflict("task_state_conflict", message)
}
