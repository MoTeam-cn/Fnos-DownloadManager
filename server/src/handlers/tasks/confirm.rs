//! Magnet file-confirmation flow: validate the selected file indexes and start the download.

use std::collections::HashSet;

use axum::extract::{Path, State};
use axum::Json;
use serde_json::{json, Map, Value};

use crate::error::AppError;
use crate::extract::ApiJson;
use crate::state::AppState;
use crate::tasks::{self, Task};

use super::common::{control_error, ensure_engine, state_conflict, tell_status_raw};
use super::types::ConfirmInput;

/// Confirm the resolved file list of a pending magnet and let aria2 start the download.
///
/// `fileIndexes` are aria2 1-based file indexes; omitted means all files. A subset is
/// applied with `aria2.changeOption({"select-file": "1,3"})` before unpausing. The choice
/// is persisted on task_meta so a retry of an already-confirmed download reuses it.
async fn confirm_one(
    state: &AppState,
    gid: &str,
    input: &ConfirmInput,
) -> Result<(Vec<i64>, Option<Task>), AppError> {
    ensure_engine(state)?;
    let Some(meta) = tasks::load_one_task_meta(&state.db, gid).await else {
        return Err(AppError::conflict(
            "task_not_awaiting_confirmation",
            "该任务不需要确认文件（可能已确认或不是磁链任务）。",
        ));
    };
    if meta.confirm_state.as_deref() != Some(tasks::CONFIRM_PENDING) {
        return Err(AppError::conflict(
            "task_not_awaiting_confirmation",
            "该任务不需要确认文件（可能已经确认过）。",
        ));
    }
    let raw = tell_status_raw(state, gid).await?;
    if !tasks::awaiting_confirmation(Some(&meta), &raw) {
        return Err(AppError::conflict(
            "task_not_awaiting_confirmation",
            "磁链元数据尚未解析完成，请稍后再确认文件。",
        ));
    }
    let status = raw.get("status").and_then(Value::as_str).unwrap_or("");
    if !matches!(status, "paused" | "waiting") {
        return Err(state_conflict("任务当前状态不允许确认文件，请刷新后重试。"));
    }
    let file_entries = raw
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let available: Vec<i64> = file_entries
        .iter()
        .enumerate()
        .map(|(position, file)| {
            tasks::parse_opt_i64(file.get("index")).unwrap_or(position as i64 + 1)
        })
        .collect();
    if available.is_empty() {
        return Err(state_conflict("磁链元数据尚未就绪，暂时无法确认文件。"));
    }
    let selected: Vec<i64> = match &input.file_indexes {
        None => available.clone(),
        Some(list) => {
            if list.is_empty() {
                return Err(AppError::unprocessable(
                    "validation_error",
                    "请求校验失败",
                    vec![("fileIndexes", "至少选择一个要下载的文件。".to_string())],
                ));
            }
            let wanted: HashSet<i64> = list.iter().copied().collect();
            if wanted.iter().any(|index| !available.contains(index)) {
                return Err(AppError::unprocessable(
                    "validation_error",
                    "请求校验失败",
                    vec![(
                        "fileIndexes",
                        "所选文件不存在，请刷新任务后重试。".to_string(),
                    )],
                ));
            }
            available
                .iter()
                .copied()
                .filter(|index| wanted.contains(index))
                .collect()
        }
    };
    let select_file = selected
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut change = Map::new();
    change.insert(
        "select-file".to_string(),
        Value::String(select_file.clone()),
    );
    state
        .engine
        .call(
            "aria2.changeOption",
            vec![json!(gid), Value::Object(change)],
        )
        .await
        .map_err(control_error)?;
    if status == "paused" {
        state
            .engine
            .call("aria2.unpause", vec![json!(gid)])
            .await
            .map_err(control_error)?;
    }
    let mut options: Map<String, Value> = meta
        .options_json
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    options.insert("select-file".to_string(), Value::String(select_file));
    options.remove("pause-metadata");
    if let Ok(options_json) = serde_json::to_string(&Value::Object(options)) {
        tasks::update_task_options(&state.db, gid, &options_json).await;
    }
    tasks::update_confirm_state(&state.db, gid, Some(tasks::CONFIRM_CONFIRMED)).await;
    let task = tasks::fetch_task(state, gid).await.ok();
    Ok((selected, task))
}

/// POST /api/tasks/:gid/confirm {fileIndexes?} -> {ok, gid, selectedFiles, task?}
/// Starts a magnet download that was held after metadata resolution. Idempotence is not
/// assumed: confirming an already-confirmed task returns 409 task_not_awaiting_confirmation.
pub async fn confirm_task(
    State(state): State<AppState>,
    Path(gid): Path<String>,
    ApiJson(input): ApiJson<ConfirmInput>,
) -> Result<Json<Value>, AppError> {
    let (selected, task) = confirm_one(&state, &gid, &input).await?;
    state.hub.notify();
    let mut body = json!({ "ok": true, "gid": gid, "selectedFiles": selected });
    if let Some(task) = task {
        if let Ok(value) = serde_json::to_value(task) {
            body["task"] = value;
        }
    }
    Ok(Json(body))
}
