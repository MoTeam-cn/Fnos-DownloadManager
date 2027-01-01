//! Pause tasks whose download directory falls outside the authorized roots.

use std::collections::HashSet;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::error::AppError;
use crate::paths;
use crate::state::AppState;

fn revocation_rpc_error(action: &str, error: crate::engine::EngineError) -> AppError {
    use crate::engine::EngineError;
    match error {
        EngineError::NotRunning => AppError::service_unavailable(
            "engine_unavailable",
            format!("{action}失败：下载引擎尚未就绪，越权任务未暂停，请稍后重试。"),
        ),
        EngineError::Transport(_) => AppError::service_unavailable(
            "engine_unavailable",
            format!("{action}失败：无法与下载引擎通信，越权任务未暂停，请稍后重试。"),
        ),
        EngineError::Rpc { code, message } => AppError::bad_gateway(
            "revocation_pause_failed",
            format!("{action}失败（{code}）：{message}"),
        ),
    }
}

/// Pause active/waiting aria2 tasks whose download directory is no longer inside `roots`.
///
/// Called right after the fnOS authorized-directory allow-list is refreshed. Only `active` and
/// `waiting` tasks are considered: `paused`, `complete`, `error` and `removed` tasks are left
/// alone, and entries without a GID (pending magnet-metadata tasks) cannot be addressed and are
/// skipped. Returns the GIDs that were paused, or an `AppError` (502) naming every GID whose
/// pause failed - a failed pause is never reported as success. When no aria2 endpoint is
/// attached the check is a no-op (`Ok(vec![])`).
pub async fn pause_unauthorized_tasks(
    state: &AppState,
    roots: &[PathBuf],
) -> Result<Vec<String>, AppError> {
    if !state.engine.has_endpoint() {
        return Ok(Vec::new());
    }
    let cleaned_roots = paths::clean_roots(roots);
    let active = state
        .engine
        .call("aria2.tellActive", vec![])
        .await
        .map_err(|error| revocation_rpc_error("读取进行中任务", error))?;
    let waiting = state
        .engine
        .call("aria2.tellWaiting", vec![json!(0), json!(1000)])
        .await
        .map_err(|error| revocation_rpc_error("读取等待中任务", error))?;

    let mut candidates: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in active
        .as_array()
        .into_iter()
        .flatten()
        .chain(waiting.as_array().into_iter().flatten())
    {
        let Some(gid) = raw
            .get("gid")
            .and_then(Value::as_str)
            .filter(|gid| !gid.is_empty())
        else {
            // Pending magnet-metadata entries without a GID cannot be paused or addressed.
            continue;
        };
        let status = raw.get("status").and_then(Value::as_str).unwrap_or("");
        if !matches!(status, "active" | "waiting") {
            continue;
        }
        let dir = raw.get("dir").and_then(Value::as_str).unwrap_or("");
        // Same symlink-aware containment check used when a directory is authorized for adding:
        // a directory that cannot be verified inside the new roots is treated as revoked.
        let inside = !cleaned_roots.is_empty()
            && paths::resolve_dir_in_roots(dir, &cleaned_roots, false).is_ok();
        if inside || !seen.insert(gid.to_string()) {
            continue;
        }
        candidates.push(gid.to_string());
    }

    let mut paused: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for gid in &candidates {
        match state
            .engine
            .call("aria2.pause", vec![json!(gid.clone())])
            .await
        {
            Ok(_) => paused.push(gid.clone()),
            Err(error) => failures.push(format!("{gid}（{}）", error.message())),
        }
    }
    if !failures.is_empty() {
        return Err(AppError::bad_gateway(
            "revocation_pause_failed",
            format!(
                "授权目录已更新，但以下越权任务无法暂停，请手动处理：{}",
                failures.join("；")
            ),
        ));
    }
    Ok(paused)
}
