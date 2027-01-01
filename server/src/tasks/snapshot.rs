//! Snapshot and single-task fetch against the aria2 engine.

use serde_json::{json, Value};

use super::collection::build_tasks;
use super::errors::engine_error_to_app;
use super::magnet::reconcile_pending_magnets;
use super::meta::{load_one_task_meta, load_task_meta};
use super::model::{Snapshot, Task};
use super::normalize::normalize_task;
use crate::clock::format_rfc3339;
use crate::error::AppError;
use crate::state::AppState;

fn engine_unavailable() -> AppError {
    AppError::service_unavailable("engine_unavailable", "下载引擎尚未就绪，请稍后重试。")
}

async fn fetch_task_list(
    state: &AppState,
    method: &str,
    params: Vec<Value>,
) -> Result<Value, AppError> {
    state
        .engine
        .call(method, params)
        .await
        .map_err(engine_error_to_app)
}

/// Full snapshot. When the engine is not configured/starting/restarting we still return 200
/// with an empty task list + live EngineInfo so the SPA can show its engine banner.
pub async fn fetch_snapshot(state: &AppState) -> Result<Snapshot, AppError> {
    let engine = state.engine.engine_info();
    let server_time = Some(format_rfc3339(state.clock.now_unix()));
    if !state.engine.has_endpoint() {
        return Ok(Snapshot {
            tasks: Vec::new(),
            engine: Some(engine),
            server_time,
        });
    }
    let mut active = fetch_task_list(state, "aria2.tellActive", vec![]).await?;
    let mut waiting =
        fetch_task_list(state, "aria2.tellWaiting", vec![json!(0), json!(1000)]).await?;
    let mut stopped =
        fetch_task_list(state, "aria2.tellStopped", vec![json!(0), json!(1000)]).await?;
    for _ in 0..3 {
        let a = active.as_array().map(Vec::as_slice).unwrap_or(&[]);
        let w = waiting.as_array().map(Vec::as_slice).unwrap_or(&[]);
        let s = stopped.as_array().map(Vec::as_slice).unwrap_or(&[]);
        if !reconcile_pending_magnets(state, a, w, s).await {
            break;
        }
        active = fetch_task_list(state, "aria2.tellActive", vec![]).await?;
        waiting = fetch_task_list(state, "aria2.tellWaiting", vec![json!(0), json!(1000)]).await?;
        stopped = fetch_task_list(state, "aria2.tellStopped", vec![json!(0), json!(1000)]).await?;
    }
    let meta = load_task_meta(&state.db).await;
    let tasks = build_tasks(
        active.as_array().map(Vec::as_slice).unwrap_or(&[]),
        waiting.as_array().map(Vec::as_slice).unwrap_or(&[]),
        stopped.as_array().map(Vec::as_slice).unwrap_or(&[]),
        &meta,
    );
    Ok(Snapshot {
        tasks,
        engine: Some(engine),
        server_time,
    })
}

pub async fn fetch_task(state: &AppState, gid: &str) -> Result<Task, AppError> {
    if !state.engine.has_endpoint() {
        return Err(engine_unavailable());
    }
    let raw = state
        .engine
        .call("aria2.tellStatus", vec![Value::String(gid.to_string())])
        .await
        .map_err(engine_error_to_app)?;
    let meta = load_one_task_meta(&state.db, gid).await;
    normalize_task(&raw, None, meta.as_ref())
        .ok_or_else(|| AppError::not_found_code("task_not_found", "任务不存在或已被移除。"))
}
