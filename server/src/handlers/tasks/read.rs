//! Read-only task endpoints: snapshot, task detail and task file context.

use axum::extract::{Path, State};
use axum::Json;

use crate::error::AppError;
use crate::state::AppState;
use crate::tasks::{self, Task};

/// GET /api/snapshot -> {tasks, engine, serverTime}.
pub async fn get_snapshot(
    State(state): State<AppState>,
) -> Result<Json<tasks::Snapshot>, AppError> {
    Ok(Json(tasks::fetch_snapshot(&state).await?))
}

/// GET /api/tasks/:gid -> Task (404 task_not_found).
pub async fn get_task(
    State(state): State<AppState>,
    Path(gid): Path<String>,
) -> Result<Json<Task>, AppError> {
    Ok(Json(tasks::fetch_task(&state, &gid).await?))
}

/// GET /api/tasks/:gid/file-context -> read-only existence context for the task's files.
/// Only completed tasks resolve targets; the check is symlink-safe and restricted to the
/// current fnOS authorized roots. Nothing on disk is created, changed or removed.
pub async fn get_task_file_context(
    State(state): State<AppState>,
    Path(gid): Path<String>,
) -> Result<Json<crate::file_context::TaskFileContext>, AppError> {
    let task = tasks::fetch_task(&state, &gid).await?;
    let checked_at = crate::clock::format_rfc3339(state.clock.now_unix());
    let context =
        crate::file_context::build_file_context(&task, &state.authorized_dirs(), &checked_at);
    Ok(Json(context))
}
