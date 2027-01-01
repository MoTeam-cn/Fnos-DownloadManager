//! Bulk task actions (pause, unpause, retry, remove, delete) reporting per-GID outcomes.

use axum::extract::State;
use axum::Json;

use crate::error::AppError;
use crate::extract::ApiJson;
use crate::state::AppState;

use super::common::ensure_engine;
use super::control::{pause_one, retry_one, unpause_one};
use super::files::remove_one;
use super::types::{BulkInput, BulkOutcome};

/// POST /api/tasks/bulk {action, gids, deleteFiles?} -> BulkOutcome[].
/// `delete` always deletes task files; `remove` always keeps them (web sends the `delete`
/// action with deleteFiles=false, so the action name is authoritative).
pub async fn bulk_tasks(
    State(state): State<AppState>,
    ApiJson(input): ApiJson<BulkInput>,
) -> Result<Json<Vec<BulkOutcome>>, AppError> {
    let action = input.action.as_str();
    if !matches!(action, "pause" | "unpause" | "retry" | "remove" | "delete") {
        return Err(AppError::unprocessable(
            "validation_error",
            "请求校验失败",
            vec![(
                "action",
                "action 必须是 pause / unpause / retry / remove / delete。".to_string(),
            )],
        ));
    }
    if input.gids.is_empty() {
        return Err(AppError::unprocessable(
            "validation_error",
            "请求校验失败",
            vec![("gids", "至少选择一个任务。".to_string())],
        ));
    }
    if !state.engine.has_endpoint() {
        ensure_engine(&state)?;
    }
    let mut outcomes: Vec<BulkOutcome> = Vec::with_capacity(input.gids.len());
    for gid in &input.gids {
        let result = match action {
            "pause" => pause_one(&state, gid).await,
            "unpause" => unpause_one(&state, gid).await,
            "retry" => retry_one(&state, gid).await.map(|_| ()),
            "remove" => remove_one(&state, gid, false).await,
            "delete" => remove_one(&state, gid, true).await,
            _ => unreachable!(),
        };
        match result {
            Ok(()) => outcomes.push(BulkOutcome {
                gid: gid.clone(),
                ok: true,
                message: None,
            }),
            Err(error) => outcomes.push(BulkOutcome {
                gid: gid.clone(),
                ok: false,
                message: Some(error.message),
            }),
        }
    }
    state.hub.notify();
    Ok(Json(outcomes))
}
