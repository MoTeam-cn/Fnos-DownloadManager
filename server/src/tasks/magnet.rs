//! Magnet metadata reconciliation: promote followed downloads and hold them for confirmation.

use std::collections::HashSet;

use serde_json::{json, Value};

use super::meta::{load_one_task_meta, remove_task_meta, update_confirm_state};
use super::model::{CONFIRM_METADATA, CONFIRM_PENDING};
use super::normalize::followed_gids;
use crate::state::AppState;

async fn remove_metadata_result(state: &AppState, mgid: &str) -> bool {
    match state
        .engine
        .call("aria2.removeDownloadResult", vec![json!(mgid)])
        .await
    {
        Ok(_) => {
            remove_task_meta(&state.db, mgid).await;
            true
        }
        Err(error) if error.is_not_found() => {
            remove_task_meta(&state.db, mgid).await;
            true
        }
        Err(error) => {
            tracing::debug!(%error, %mgid, "metadata download result still present; will retry");
            false
        }
    }
}

/// Promote a resolved magnet metadata download into its followed content download.
///
/// With `pause-metadata=true` aria2 completes the magnet metadata GID and creates a new,
/// paused GID listed in `followedBy` that carries the resolved file list. MoDL moves the
/// pending-confirmation task_meta row from the metadata GID to the followed GID and drops
/// the metadata result so the user sees exactly one task. If the followed download is not
/// actually paused (an engine that ignored the option), it is paused here before the user
/// has confirmed. Returns true when state changed and the callers should re-read aria2.
pub async fn reconcile_pending_magnets(
    state: &AppState,
    active: &[Value],
    waiting: &[Value],
    stopped: &[Value],
) -> bool {
    let mut present: HashSet<&str> = HashSet::new();
    for raw in active.iter().chain(waiting).chain(stopped) {
        if let Some(gid) = raw.get("gid").and_then(Value::as_str) {
            present.insert(gid);
        }
    }
    let mut changed = false;
    for raw in active.iter().chain(waiting).chain(stopped) {
        let Some(mgid) = raw.get("gid").and_then(Value::as_str) else {
            continue;
        };
        let followed = followed_gids(raw);
        if followed.is_empty() {
            continue;
        }
        let Some(mmeta) = load_one_task_meta(&state.db, mgid).await else {
            continue;
        };
        match mmeta.confirm_state.as_deref() {
            Some(CONFIRM_PENDING) => {}
            Some(CONFIRM_METADATA) => {
                // Retry dropping a metadata result that could not be removed earlier;
                // until then build_tasks hides it by state.
                if remove_metadata_result(state, mgid).await {
                    changed = true;
                }
                continue;
            }
            _ => continue,
        }
        let targets: Vec<&str> = followed
            .iter()
            .map(String::as_str)
            .filter(|gid| present.contains(gid))
            .collect();
        if targets.is_empty() {
            continue;
        }
        for dgid in targets {
            match load_one_task_meta(&state.db, dgid).await {
                None => {
                    let inserted = sqlx::query(
                        "INSERT INTO task_meta (gid, added_at, source, options_json, confirm_state, metadata_gid) \
                         VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(gid) DO NOTHING",
                    )
                    .bind(dgid)
                    .bind(&mmeta.added_at)
                    .bind(&mmeta.source)
                    .bind(&mmeta.options_json)
                    .bind(CONFIRM_PENDING)
                    .bind(mgid)
                    .execute(&state.db)
                    .await;
                    match inserted {
                        Ok(_) => changed = true,
                        Err(error) => {
                            tracing::warn!(%error, %dgid, "failed to attach pending magnet state")
                        }
                    }
                }
                // A pre-existing row without a confirmation state (e.g. from an older
                // version or another code path) still needs to be held for confirmation.
                Some(existing) if existing.confirm_state.is_none() => {
                    let updated = sqlx::query(
                        "UPDATE task_meta SET confirm_state = ?, metadata_gid = ? WHERE gid = ?",
                    )
                    .bind(CONFIRM_PENDING)
                    .bind(mgid)
                    .bind(dgid)
                    .execute(&state.db)
                    .await;
                    match updated {
                        Ok(_) => changed = true,
                        Err(error) => {
                            tracing::warn!(%error, %dgid, "failed to mark magnet pending")
                        }
                    }
                }
                Some(_) => {}
            }
            let followed_raw = active
                .iter()
                .chain(waiting)
                .find(|candidate| candidate.get("gid").and_then(Value::as_str) == Some(dgid));
            if let Some(draw) = followed_raw {
                let status = draw.get("status").and_then(Value::as_str).unwrap_or("");
                if matches!(status, "active" | "waiting") {
                    match state.engine.call("aria2.pause", vec![json!(dgid)]).await {
                        Ok(_) => changed = true,
                        Err(error) => tracing::warn!(
                            %error,
                            %dgid,
                            "failed to hold magnet download for confirmation"
                        ),
                    }
                }
            }
        }
        // Hide the metadata GID immediately even if the engine cleanup below fails.
        update_confirm_state(&state.db, mgid, Some(CONFIRM_METADATA)).await;
        changed = true;
        let _ = remove_metadata_result(state, mgid).await;
    }
    changed
}
