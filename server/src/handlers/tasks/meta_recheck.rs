//! `GET /api/task-meta/recheck?from=&to=` — read-only audit of retained `task_meta` records
//! against the filesystem. Reports which recorded files are gone (candidates for the PikPakWeb
//! recovery list) without modifying any file or task.

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;

use crate::error::AppError;
use crate::state::AppState;
use crate::task_meta_recheck::{self, RecheckResult};

#[derive(Debug, Deserialize)]
pub struct RecheckQuery {
    /// Inclusive lower bound on `task_meta.added_at` (RFC 3339, UTC or with offset).
    from: Option<String>,
    /// Inclusive upper bound on `task_meta.added_at` (RFC 3339, UTC or with offset).
    to: Option<String>,
}

/// Read-only: never calls the aria2 engine, never changes `task_meta` or files. The filesystem
/// scan runs on a blocking worker because it may stat many recorded paths.
pub async fn recheck_meta(
    State(state): State<AppState>,
    Query(query): Query<RecheckQuery>,
) -> Result<Json<RecheckResult>, AppError> {
    let (from, to) = task_meta_recheck::parse_range(query.from.as_deref(), query.to.as_deref())
        .map_err(|error| {
            AppError::unprocessable("invalid_time_range", error.message(), Vec::new())
        })?;
    let records = crate::tasks::list_task_meta(&state.db)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "failed to load task_meta for recheck");
            AppError::server_error("meta_recheck_failed", "读取任务记录失败，请稍后重试。")
        })?;
    let roots = state.authorized_dirs();
    let checked_at = crate::clock::format_rfc3339(state.clock.now_unix());
    let result = tokio::task::spawn_blocking(move || {
        task_meta_recheck::run_recheck(&records, &roots, from, to, &checked_at)
    })
    .await
    .map_err(|error| {
        tracing::warn!(%error, "task_meta recheck worker failed");
        AppError::server_error("meta_recheck_failed", "复查任务记录失败，请稍后重试。")
    })?;
    Ok(Json(result))
}
