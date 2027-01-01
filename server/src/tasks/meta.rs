//! task_meta SQLite persistence helpers.

use std::collections::HashMap;

use sqlx::SqlitePool;

use super::model::TaskMeta;
use crate::clock::format_rfc3339;

pub async fn load_task_meta(db: &SqlitePool) -> HashMap<String, TaskMeta> {
    type Row = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Result<Vec<Row>, sqlx::Error> = sqlx::query_as(
        "SELECT gid, added_at, source, options_json, confirm_state, metadata_gid FROM task_meta",
    )
    .fetch_all(db)
    .await;
    match rows {
        Ok(rows) => rows
            .into_iter()
            .map(
                |(gid, added_at, source, options_json, confirm_state, metadata_gid)| {
                    (
                        gid.clone(),
                        TaskMeta {
                            gid,
                            added_at,
                            source,
                            options_json,
                            confirm_state,
                            metadata_gid,
                        },
                    )
                },
            )
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "failed to load task_meta");
            HashMap::new()
        }
    }
}

/// All `task_meta` rows ordered by creation time (oldest first). DB errors are surfaced so
/// callers such as the disk recheck can report them instead of silently returning empty data.
pub async fn list_task_meta(db: &SqlitePool) -> Result<Vec<TaskMeta>, sqlx::Error> {
    type Row = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT gid, added_at, source, options_json, confirm_state, metadata_gid FROM task_meta \
         ORDER BY added_at ASC, gid ASC",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(gid, added_at, source, options_json, confirm_state, metadata_gid)| TaskMeta {
                gid,
                added_at,
                source,
                options_json,
                confirm_state,
                metadata_gid,
            },
        )
        .collect())
}

pub async fn load_one_task_meta(db: &SqlitePool, gid: &str) -> Option<TaskMeta> {
    type Row = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let row: Result<Option<Row>, sqlx::Error> = sqlx::query_as(
        "SELECT gid, added_at, source, options_json, confirm_state, metadata_gid FROM task_meta WHERE gid = ?",
    )
    .bind(gid)
    .fetch_optional(db)
    .await;
    row.ok().flatten().map(
        |(gid, added_at, source, options_json, confirm_state, metadata_gid)| TaskMeta {
            gid,
            added_at,
            source,
            options_json,
            confirm_state,
            metadata_gid,
        },
    )
}

pub async fn record_task_meta(
    db: &SqlitePool,
    gid: &str,
    now: i64,
    source: Option<&str>,
    options_json: Option<&str>,
) {
    record_task_meta_full(db, gid, now, source, options_json, None, None).await;
}

/// Record task metadata including the magnet confirmation state.
#[allow(clippy::too_many_arguments)]
pub async fn record_task_meta_full(
    db: &SqlitePool,
    gid: &str,
    now: i64,
    source: Option<&str>,
    options_json: Option<&str>,
    confirm_state: Option<&str>,
    metadata_gid: Option<&str>,
) {
    let at = format_rfc3339(now);
    let result = sqlx::query(
        "INSERT INTO task_meta (gid, added_at, source, options_json, confirm_state, metadata_gid) \
         VALUES (?, ?, ?, ?, ?, ?) \
         ON CONFLICT(gid) DO UPDATE SET added_at = excluded.added_at, \
         source = excluded.source, options_json = excluded.options_json, \
         confirm_state = excluded.confirm_state, metadata_gid = excluded.metadata_gid",
    )
    .bind(gid)
    .bind(at)
    .bind(source)
    .bind(options_json)
    .bind(confirm_state)
    .bind(metadata_gid)
    .execute(db)
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "failed to record task_meta");
    }
}

pub async fn update_confirm_state(db: &SqlitePool, gid: &str, confirm_state: Option<&str>) {
    if let Err(error) = sqlx::query("UPDATE task_meta SET confirm_state = ? WHERE gid = ?")
        .bind(confirm_state)
        .bind(gid)
        .execute(db)
        .await
    {
        tracing::warn!(%error, "failed to update task_meta confirm_state");
    }
}

pub async fn update_task_options(db: &SqlitePool, gid: &str, options_json: &str) {
    if let Err(error) = sqlx::query("UPDATE task_meta SET options_json = ? WHERE gid = ?")
        .bind(options_json)
        .bind(gid)
        .execute(db)
        .await
    {
        tracing::warn!(%error, "failed to update task_meta options");
    }
}

pub async fn remove_task_meta(db: &SqlitePool, gid: &str) {
    if let Err(error) = sqlx::query("DELETE FROM task_meta WHERE gid = ?")
        .bind(gid)
        .execute(db)
        .await
    {
        tracing::warn!(%error, "failed to delete task_meta");
    }
}
