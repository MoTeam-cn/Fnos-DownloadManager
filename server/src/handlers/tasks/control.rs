//! Pause, unpause, retry and bulk-control operations for individual tasks and all tasks.

use axum::extract::{Path, State};
use axum::Json;
use serde_json::{json, Map, Value};

use crate::error::AppError;
use crate::paths;
use crate::state::AppState;
use crate::tasks;

use super::common::{
    control_error, ensure_engine, resolve_request_dir, state_conflict, tell_status_raw,
};

pub(super) async fn pause_one(state: &AppState, gid: &str) -> Result<(), AppError> {
    ensure_engine(state)?;
    let raw = tell_status_raw(state, gid).await?;
    let status = raw.get("status").and_then(Value::as_str).unwrap_or("");
    if !matches!(status, "active" | "waiting") {
        return Err(state_conflict("只有进行中或等待中的任务可以暂停。"));
    }
    state
        .engine
        .call("aria2.pause", vec![json!(gid)])
        .await
        .map_err(control_error)?;
    Ok(())
}

pub(super) async fn unpause_one(state: &AppState, gid: &str) -> Result<(), AppError> {
    ensure_engine(state)?;
    let raw = tell_status_raw(state, gid).await?;
    let status = raw.get("status").and_then(Value::as_str).unwrap_or("");
    if status != "paused" {
        return Err(state_conflict("只有已暂停的任务可以继续下载。"));
    }
    let meta = tasks::load_one_task_meta(&state.db, gid).await;
    if tasks::blocks_unpause(meta.as_ref(), &raw) {
        return Err(AppError::conflict(
            "confirmation_required",
            "磁链文件尚待确认，请先选择要下载的文件并确认。",
        ));
    }
    state
        .engine
        .call("aria2.unpause", vec![json!(gid)])
        .await
        .map_err(control_error)?;
    Ok(())
}

/// Retry an errored HTTP/FTP/magnet task: re-add its original URIs with recorded options,
/// then drop the old result. aria2 has no native "retry"; the new task receives a new GID.
pub(super) async fn retry_one(state: &AppState, gid: &str) -> Result<Option<String>, AppError> {
    ensure_engine(state)?;
    let raw = tell_status_raw(state, gid).await?;
    let status = raw.get("status").and_then(Value::as_str).unwrap_or("");
    if status != "error" {
        return Err(state_conflict("只有失败的任务可以重试。"));
    }
    let uris: Vec<String> = raw
        .get("uris")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("uri").and_then(Value::as_str))
                .filter(|uri| !uri.is_empty())
                .map(|uri| uri.to_string())
                .collect()
        })
        .unwrap_or_default();
    if uris.is_empty() {
        return Err(state_conflict(
            "无法重试：该任务没有可用的原始下载链接（种子/磁力任务请重新添加）。",
        ));
    }
    let dir_raw = raw.get("dir").and_then(Value::as_str).unwrap_or("");
    let dir = resolve_request_dir(state, Some(dir_raw), false).await?;
    let meta = tasks::load_one_task_meta(&state.db, gid).await;
    let mut options: Map<String, Value> = meta
        .as_ref()
        .and_then(|meta| meta.options_json.as_deref())
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    let confirm_state = meta.as_ref().and_then(|meta| meta.confirm_state.clone());
    match confirm_state.as_deref() {
        Some(tasks::CONFIRM_PENDING) => {
            // Metadata itself failed; retry keeps waiting for the file confirmation.
            options.insert("pause-metadata".to_string(), Value::String("true".into()));
        }
        Some(tasks::CONFIRM_CONFIRMED) => {
            // Already confirmed: retry must not ask again. Drop pause-metadata so aria2
            // follows metadata straight into content download, keeping the saved select-file.
            options.remove("pause-metadata");
        }
        _ => {}
    }
    let options_json = serde_json::to_string(&Value::Object(options.clone())).ok();
    let added = state
        .engine
        .call(
            "aria2.addUri",
            vec![json!(uris), Value::Object(options.clone())],
        )
        .await
        .map_err(control_error)?;
    let new_gid = added
        .as_str()
        .filter(|gid| !gid.is_empty())
        .map(str::to_string)
        .ok_or_else(|| AppError::bad_gateway("engine_error", "下载引擎未返回任务 GID。"))?;
    let source = meta
        .as_ref()
        .and_then(|meta| meta.source.clone())
        .or_else(|| tasks::source_kind_for_uri(&uris[0]).map(str::to_string));
    tasks::record_task_meta_full(
        &state.db,
        &new_gid,
        state.clock.now_unix(),
        source.as_deref(),
        options_json.as_deref(),
        confirm_state.as_deref(),
        None,
    )
    .await;
    // Best-effort cleanup of the old error result; never undo the successful re-add.
    let _ = state
        .engine
        .call("aria2.removeDownloadResult", vec![json!(gid)])
        .await;
    if new_gid != gid {
        tasks::remove_task_meta(&state.db, gid).await;
    }
    Ok(Some(new_gid))
}

/// POST /api/tasks/:gid/pause
pub async fn pause_task(
    State(state): State<AppState>,
    Path(gid): Path<String>,
) -> Result<Json<Value>, AppError> {
    pause_one(&state, &gid).await?;
    state.hub.notify();
    Ok(Json(json!({ "ok": true })))
}

/// POST /api/tasks/:gid/unpause
pub async fn unpause_task(
    State(state): State<AppState>,
    Path(gid): Path<String>,
) -> Result<Json<Value>, AppError> {
    unpause_one(&state, &gid).await?;
    state.hub.notify();
    Ok(Json(json!({ "ok": true })))
}

/// POST /api/tasks/:gid/retry
pub async fn retry_task(
    State(state): State<AppState>,
    Path(gid): Path<String>,
) -> Result<Json<Value>, AppError> {
    let new_gid = retry_one(&state, &gid).await?;
    state.hub.notify();
    Ok(Json(json!({ "ok": true, "gid": new_gid })))
}

/// POST /api/tasks/pause-all
pub async fn pause_all(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    ensure_engine(&state)?;
    state
        .engine
        .call("aria2.pauseAll", vec![])
        .await
        .map_err(tasks::engine_error_to_app)?;
    state.hub.notify();
    Ok(Json(json!({ "ok": true })))
}

/// POST /api/tasks/unpause-all
pub async fn unpause_all(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    ensure_engine(&state)?;
    // aria2.unpauseAll would also start magnets that are still waiting for the user to
    // confirm their files, so resume them one by one and skip pending confirmations.
    let waiting = state
        .engine
        .call("aria2.tellWaiting", vec![json!(0), json!(1000)])
        .await
        .map_err(control_error)?;
    let meta = tasks::load_task_meta(&state.db).await;
    let mut resumed = 0u32;
    let mut skipped = 0u32;
    for raw in waiting.as_array().map(Vec::as_slice).unwrap_or(&[]) {
        if raw.get("status").and_then(Value::as_str) != Some("paused") {
            continue;
        }
        let Some(gid) = raw.get("gid").and_then(Value::as_str) else {
            continue;
        };
        if tasks::blocks_unpause(meta.get(gid), raw) {
            skipped += 1;
            continue;
        }
        match state.engine.call("aria2.unpause", vec![json!(gid)]).await {
            Ok(_) => resumed += 1,
            Err(error) => tracing::warn!(%error, %gid, "unpause-all skipped a task"),
        }
    }
    state.hub.notify();
    Ok(Json(
        json!({ "ok": true, "resumed": resumed, "skipped": skipped }),
    ))
}
