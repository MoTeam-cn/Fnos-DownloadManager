//! aria2 task normalization (strict web contract), task_meta helpers, snapshot fetch, stats.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;

use crate::clock::format_rfc3339;
use crate::engine::EngineInfo;
use crate::error::AppError;
use crate::paths;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskFile {
    pub index: i64,
    pub path: String,
    pub name: String,
    pub length: u64,
    pub completed_length: u64,
    /// aria2 `selected`: whether this file is included in `select-file` downloads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub gid: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub total_bytes: u64,
    pub completed_bytes: u64,
    pub download_speed: u64,
    pub upload_speed: u64,
    pub eta_seconds: Option<u64>,
    pub connections: u64,
    pub dir: String,
    pub error_code: Option<i64>,
    pub error: Option<String>,
    pub files_count: u64,
    pub files: Vec<TaskFile>,
    pub queue_position: Option<i64>,
    pub added_at: Option<String>,
    pub completed_at: Option<String>,
    pub uris: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta_pending: Option<bool>,
    /// Magnet metadata resolved; the content download is held until the user confirms files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub awaiting_confirmation: Option<bool>,
    /// For a resolved magnet download: GID of the transient metadata download it replaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_gid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TaskStats {
    pub active: u32,
    pub waiting: u32,
    pub paused: u32,
    pub complete: u32,
    pub error: u32,
    pub total: u32,
    pub total_speed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub tasks: Vec<Task>,
    pub engine: Option<EngineInfo>,
    #[serde(rename = "serverTime", skip_serializing_if = "Option::is_none")]
    pub server_time: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutcomeError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct TaskMeta {
    pub gid: String,
    pub added_at: String,
    pub source: Option<String>,
    pub options_json: Option<String>,
    /// `pending` = magnet still needs the user to confirm files; `confirmed` = user confirmed;
    /// `metadata` = the transient metadata-only GID, hidden from snapshots.
    pub confirm_state: Option<String>,
    /// For the resolved content download: the original metadata GID.
    pub metadata_gid: Option<String>,
}

pub const CONFIRM_PENDING: &str = "pending";
pub const CONFIRM_CONFIRMED: &str = "confirmed";
pub const CONFIRM_METADATA: &str = "metadata";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
}

impl From<OutcomeError> for ApiErrorBody {
    fn from(error: OutcomeError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

pub fn parse_u64(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::String(text)) => text.trim().parse::<u64>().unwrap_or(0),
        Some(Value::Number(number)) => number.as_u64().unwrap_or(0),
        _ => 0,
    }
}

pub fn parse_opt_i64(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
        Some(Value::Number(number)) => number.as_i64(),
        _ => None,
    }
}

fn string_field(raw: &Value, key: &str) -> Option<String> {
    raw.get(key)
        .and_then(Value::as_str)
        .map(|text| text.to_string())
        .filter(|text| !text.is_empty())
}

pub fn base_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn parse_bool_field(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(flag)) => Some(*flag),
        Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn followed_gids(raw: &Value) -> Vec<String> {
    raw.get("followedBy")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|gid| !gid.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// True while a magnet has files/metadata resolved and is held for user confirmation.
/// Before metadata arrives (`meta_pending`) the same `pending` state is just the download's
/// in-progress phase and must not be treated as awaiting confirmation.
pub fn awaiting_confirmation(meta: Option<&TaskMeta>, raw: &Value) -> bool {
    let pending = matches!(
        meta.and_then(|meta| meta.confirm_state.as_deref()),
        Some(CONFIRM_PENDING)
    );
    if !pending {
        return false;
    }
    let has_files = raw
        .get("files")
        .and_then(Value::as_array)
        .map(|files| !files.is_empty())
        .unwrap_or(false);
    has_files || parse_u64(raw.get("totalLength")) > 0
}

/// Blocks `unpause` while resolved magnet files are still waiting for confirmation.
pub fn blocks_unpause(meta: Option<&TaskMeta>, raw: &Value) -> bool {
    awaiting_confirmation(meta, raw)
}

/// http(s) / ftp / magnet only; magnet must look like `magnet:?...xt=urn:...`.
pub fn source_kind_for_uri(uri: &str) -> Option<&'static str> {
    let trimmed = uri.trim();
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
    {
        if !rest.trim_matches('/').is_empty() {
            return Some("http");
        }
        return None;
    }
    if let Some(rest) = lower.strip_prefix("ftp://") {
        if !rest.trim_matches('/').is_empty() {
            return Some("ftp");
        }
        return None;
    }
    if lower.starts_with("magnet:?") && lower.contains("xt=urn:") {
        return Some("magnet");
    }
    None
}

fn infer_kind(raw: &Value, uris: &[String], meta: Option<&TaskMeta>) -> String {
    if let Some(source) = meta.and_then(|meta| meta.source.as_deref()) {
        return match source {
            "http" | "ftp" | "magnet" | "torrent" => source.to_string(),
            _ => "torrent".to_string(),
        };
    }
    let has_bittorrent = raw
        .get("bittorrent")
        .map(|value| !value.is_null())
        .unwrap_or(false);
    let first = uris
        .first()
        .map(|uri| uri.to_ascii_lowercase())
        .unwrap_or_default();
    if has_bittorrent {
        if first.starts_with("magnet:") && parse_u64(raw.get("totalLength")) == 0 {
            return "magnet".to_string();
        }
        return "torrent".to_string();
    }
    if first.starts_with("magnet:") {
        return "magnet".to_string();
    }
    if first.starts_with("ftp://") {
        return "ftp".to_string();
    }
    "http".to_string()
}

/// Normalize one aria2 tellStatus/tellActive/tellWaiting/tellStopped entry into the web Task.
/// Returns None for aria2 "removed" entries (pending purge) so they never flicker in the UI.
pub fn normalize_task(
    raw: &Value,
    queue_position: Option<i64>,
    meta: Option<&TaskMeta>,
) -> Option<Task> {
    let gid = raw.get("gid")?.as_str()?.to_string();
    let aria_status = raw
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("waiting");
    let status = match aria_status {
        "active" => "active",
        "waiting" => "waiting",
        "paused" => "paused",
        "complete" => "complete",
        "error" => "error",
        "removed" => return None,
        _ => "waiting",
    };

    let uris = raw
        .get("uris")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("uri").and_then(Value::as_str))
                .filter(|uri| !uri.is_empty())
                .map(|uri| uri.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let kind = infer_kind(raw, &uris, meta);

    let files: Vec<TaskFile> = raw
        .get("files")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .enumerate()
                .map(|(position, file)| {
                    let path = file
                        .get("path")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    TaskFile {
                        index: parse_opt_i64(file.get("index")).unwrap_or(position as i64 + 1),
                        name: base_name(&path),
                        path,
                        length: parse_u64(file.get("length")),
                        completed_length: parse_u64(file.get("completedLength")),
                        selected: parse_bool_field(file.get("selected")),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let total_bytes = parse_u64(raw.get("totalLength"));
    let meta_pending = kind == "magnet" && files.is_empty() && total_bytes == 0;
    let awaiting_confirmation = if meta_pending {
        false
    } else {
        awaiting_confirmation(meta, raw)
    };
    let name = if meta_pending {
        String::new()
    } else {
        raw.get("bittorrent")
            .and_then(|bt| bt.get("info"))
            .and_then(|info| info.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(|name| name.to_string())
            .or_else(|| files.first().map(|file| file.name.clone()))
            .unwrap_or_default()
    };

    let error_code = parse_opt_i64(raw.get("errorCode")).filter(|code| *code != 0);
    let error = string_field(raw, "errorMessage");
    let eta_seconds = if status == "active" {
        parse_opt_i64(raw.get("eta")).and_then(|eta| u64::try_from(eta).ok())
    } else {
        None
    };

    let files_count = if meta_pending { 0 } else { files.len() as u64 };
    Some(Task {
        gid,
        name,
        kind,
        status: status.to_string(),
        total_bytes,
        completed_bytes: parse_u64(raw.get("completedLength")),
        download_speed: parse_u64(raw.get("downloadSpeed")),
        upload_speed: parse_u64(raw.get("uploadSpeed")),
        eta_seconds,
        connections: parse_u64(raw.get("connections")),
        dir: raw
            .get("dir")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        error_code,
        error,
        files_count,
        files,
        queue_position,
        added_at: meta.map(|meta| meta.added_at.clone()),
        completed_at: None,
        uris,
        meta_pending: if meta_pending { Some(true) } else { None },
        awaiting_confirmation: if awaiting_confirmation {
            Some(true)
        } else {
            None
        },
        metadata_gid: meta.and_then(|meta| meta.metadata_gid.clone()),
    })
}

/// Combine tellActive/tellWaiting/tellStopped lists, dedupe by gid, active first.
pub fn build_tasks(
    active: &[Value],
    waiting: &[Value],
    stopped: &[Value],
    meta: &HashMap<String, TaskMeta>,
) -> Vec<Task> {
    let hidden = |gid: &str| -> bool {
        matches!(
            meta.get(gid).and_then(|meta| meta.confirm_state.as_deref()),
            Some(CONFIRM_METADATA)
        )
    };
    let mut tasks: Vec<Task> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in active {
        let gid = raw.get("gid").and_then(Value::as_str).unwrap_or("");
        if hidden(gid) {
            continue;
        }
        if let Some(task) = normalize_task(
            raw,
            None,
            meta.get(raw.get("gid").and_then(Value::as_str).unwrap_or("")),
        ) {
            if seen.insert(task.gid.clone()) {
                tasks.push(task);
            }
        }
    }
    for (position, raw) in waiting.iter().enumerate() {
        let gid = raw.get("gid").and_then(Value::as_str).unwrap_or("");
        if hidden(gid) {
            continue;
        }
        let queue_position = if raw.get("status").and_then(Value::as_str) == Some("waiting") {
            Some(position as i64 + 1)
        } else {
            None
        };
        if let Some(task) = normalize_task(raw, queue_position, meta.get(gid)) {
            if seen.insert(task.gid.clone()) {
                tasks.push(task);
            }
        }
    }
    for raw in stopped {
        let gid = raw.get("gid").and_then(Value::as_str).unwrap_or("");
        if hidden(gid) {
            continue;
        }
        if let Some(task) = normalize_task(raw, None, meta.get(gid)) {
            if seen.insert(task.gid.clone()) {
                tasks.push(task);
            }
        }
    }
    tasks
}

pub fn stats(tasks: &[Task]) -> TaskStats {
    let mut stats = TaskStats {
        total: tasks.len() as u32,
        ..TaskStats::default()
    };
    for task in tasks {
        match task.status.as_str() {
            "active" => stats.active += 1,
            "waiting" => stats.waiting += 1,
            "paused" => stats.paused += 1,
            "complete" => stats.complete += 1,
            "error" => stats.error += 1,
            _ => {}
        }
        stats.total_speed = stats.total_speed.saturating_add(task.download_speed);
    }
    stats
}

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

/// Map an engine error to the API envelope. Unknown GIDs become 404 task_not_found.
pub fn engine_error_to_app(error: crate::engine::EngineError) -> AppError {
    use crate::engine::EngineError;
    match error {
        EngineError::NotRunning => {
            AppError::service_unavailable("engine_unavailable", "下载引擎尚未就绪，请稍后重试。")
        }
        EngineError::Rpc { code, message } => {
            if message.to_ascii_lowercase().contains("not found") {
                AppError::not_found_code("task_not_found", "任务不存在或已被移除。")
            } else {
                AppError::bad_gateway(
                    "engine_error",
                    format!("下载引擎返回错误（{code}）：{message}"),
                )
            }
        }
        EngineError::Transport(_) => {
            AppError::service_unavailable("engine_unavailable", "无法与下载引擎通信，请稍后重试。")
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_active() -> Value {
        json!({
            "gid": "abc123",
            "status": "active",
            "totalLength": "1048576",
            "completedLength": "524288",
            "downloadSpeed": "10240",
            "uploadSpeed": "0",
            "connections": "3",
            "dir": "/vol1/1000/Downloads",
            "errorCode": "0",
            "errorMessage": "",
            "eta": "51",
            "files": [{ "index": "1", "path": "/vol1/1000/Downloads/movie.mkv", "length": "1048576", "completedLength": "524288" }],
            "uris": [{ "uri": "https://example.com/movie.mkv", "status": "used" }]
        })
    }

    #[test]
    fn normalizes_http_task_to_web_contract() {
        let meta = TaskMeta {
            gid: "abc123".into(),
            added_at: "2026-12-30T10:00:00Z".into(),
            source: Some("http".into()),
            options_json: None,
            confirm_state: None,
            metadata_gid: None,
        };
        let task = normalize_task(&sample_active(), None, Some(&meta)).unwrap();
        assert_eq!(task.gid, "abc123");
        assert_eq!(task.name, "movie.mkv");
        assert_eq!(task.kind, "http");
        assert_eq!(task.status, "active");
        assert_eq!(task.total_bytes, 1048576);
        assert_eq!(task.completed_bytes, 524288);
        assert_eq!(task.download_speed, 10240);
        assert_eq!(task.eta_seconds, Some(51));
        assert_eq!(task.connections, 3);
        assert_eq!(task.dir, "/vol1/1000/Downloads");
        assert_eq!(task.error_code, None);
        assert_eq!(task.error, None);
        assert_eq!(task.files_count, 1);
        assert_eq!(task.files[0].name, "movie.mkv");
        assert_eq!(task.files[0].completed_length, 524288);
        assert_eq!(task.queue_position, None);
        assert_eq!(task.added_at.as_deref(), Some("2026-12-30T10:00:00Z"));
        assert_eq!(task.uris, vec!["https://example.com/movie.mkv"]);
        assert_eq!(task.meta_pending, None);
        // JSON shape is camelCase as required by web/src/types/api.ts.
        let json = serde_json::to_value(&task).unwrap();
        assert_eq!(json["totalBytes"], 1048576);
        assert_eq!(json["completedBytes"], 524288);
        assert_eq!(json["downloadSpeed"], 10240);
        assert_eq!(json["etaSeconds"], 51);
        assert_eq!(json["filesCount"], 1);
        assert_eq!(json["files"][0]["completedLength"], 524288);
        assert_eq!(json["addedAt"], "2026-12-30T10:00:00Z");
        assert!(json.get("metaPending").is_none());
    }

    #[test]
    fn magnet_without_metadata_is_marked_pending_and_not_faked() {
        let raw = json!({
            "gid": "m1",
            "status": "active",
            "totalLength": "0",
            "completedLength": "0",
            "downloadSpeed": "0",
            "connections": "0",
            "dir": "/vol1/1000/Downloads",
            "files": [],
            "bittorrent": { "info": null },
            "uris": [{ "uri": "magnet:?xt=urn:btih:abcdef", "status": "used" }]
        });
        let task = normalize_task(&raw, None, None).unwrap();
        assert_eq!(task.kind, "magnet");
        assert_eq!(task.meta_pending, Some(true));
        assert_eq!(task.name, "");
        assert_eq!(task.files_count, 0);
        assert!(task.files.is_empty());
        let json = serde_json::to_value(&task).unwrap();
        assert_eq!(json["metaPending"], true);
    }

    #[test]
    fn torrent_task_uses_bittorrent_name_and_kind() {
        let raw = json!({
            "gid": "t1",
            "status": "complete",
            "totalLength": "100",
            "completedLength": "100",
            "downloadSpeed": "0",
            "connections": "0",
            "dir": "/vol1/1000/Downloads",
            "files": [
                { "index": "1", "path": "/vol1/1000/Downloads/Dir/a.txt", "length": "40", "completedLength": "40" },
                { "index": "2", "path": "/vol1/1000/Downloads/Dir/b.txt", "length": "60", "completedLength": "60" }
            ],
            "bittorrent": { "info": { "name": "Dir" } },
            "uris": [],
            "errorCode": "0"
        });
        let task = normalize_task(&raw, None, None).unwrap();
        assert_eq!(task.kind, "torrent");
        assert_eq!(task.name, "Dir");
        assert_eq!(task.status, "complete");
        assert_eq!(task.files_count, 2);
        assert_eq!(task.eta_seconds, None);
        assert_eq!(task.queue_position, None);
    }

    fn magnet_meta(confirm_state: Option<&str>, metadata_gid: Option<&str>) -> TaskMeta {
        TaskMeta {
            gid: "m1".into(),
            added_at: "2026-12-30T10:00:00Z".into(),
            source: Some("magnet".into()),
            options_json: Some("{\"pause-metadata\":\"true\"}".into()),
            confirm_state: confirm_state.map(str::to_string),
            metadata_gid: metadata_gid.map(str::to_string),
        }
    }

    fn paused_resolved_magnet() -> Value {
        json!({
            "gid": "dl1",
            "status": "paused",
            "totalLength": "300",
            "completedLength": "0",
            "downloadSpeed": "0",
            "uploadSpeed": "0",
            "connections": "0",
            "dir": "/vol1/1000/Downloads",
            "files": [
                { "index": "1", "path": "/vol1/1000/Downloads/Show/e01.mkv", "length": "100", "completedLength": "0", "selected": "true" },
                { "index": "2", "path": "/vol1/1000/Downloads/Show/e02.mkv", "length": "200", "completedLength": "0", "selected": "false" }
            ],
            "bittorrent": { "info": { "name": "Show" } },
            "uris": [{ "uri": "magnet:?xt=urn:btih:abc", "status": "used" }],
            "errorCode": "0"
        })
    }

    #[test]
    fn resolved_magnet_waits_for_confirmation_only_while_state_is_pending() {
        let pending = magnet_meta(Some(CONFIRM_PENDING), Some("m0"));
        let task = normalize_task(&paused_resolved_magnet(), None, Some(&pending)).unwrap();
        assert_eq!(task.status, "paused");
        assert_eq!(task.awaiting_confirmation, Some(true));
        assert_eq!(task.metadata_gid.as_deref(), Some("m0"));
        assert_eq!(task.meta_pending, None);
        assert_eq!(task.files.len(), 2);
        assert_eq!(task.files[0].selected, Some(true));
        assert_eq!(task.files[1].selected, Some(false));
        let json = serde_json::to_value(&task).unwrap();
        assert_eq!(json["awaitingConfirmation"], true);
        assert_eq!(json["metadataGid"], "m0");
        assert_eq!(json["files"][1]["selected"], false);

        // Confirmed downloads are ordinary paused/active tasks again.
        let confirmed = magnet_meta(Some(CONFIRM_CONFIRMED), Some("m0"));
        let task = normalize_task(&paused_resolved_magnet(), None, Some(&confirmed)).unwrap();
        assert_eq!(task.awaiting_confirmation, None);
        let json = serde_json::to_value(&task).unwrap();
        assert!(json.get("awaitingConfirmation").is_none());

        // Legacy / RPC magnets have no confirm state and are never held.
        let legacy = magnet_meta(None, None);
        assert_eq!(
            normalize_task(&paused_resolved_magnet(), None, Some(&legacy))
                .unwrap()
                .awaiting_confirmation,
            None
        );
    }

    #[test]
    fn metadata_gid_is_hidden_and_unpause_is_blocked_until_confirmed() {
        let mut meta = HashMap::new();
        meta.insert("m0".to_string(), magnet_meta(Some(CONFIRM_METADATA), None));
        meta.insert(
            "dl1".to_string(),
            magnet_meta(Some(CONFIRM_PENDING), Some("m0")),
        );
        let metadata_gid = json!({
            "gid": "m0", "status": "complete", "totalLength": "0", "completedLength": "0",
            "dir": "/d", "files": [], "bittorrent": { "info": null },
            "uris": [{ "uri": "magnet:?xt=urn:btih:abc" }], "followedBy": ["dl1"]
        });
        let tasks = build_tasks(
            &[],
            &[paused_resolved_magnet()],
            &[metadata_gid.clone()],
            &meta,
        );
        assert_eq!(tasks.len(), 1, "only the resolved download is shown");
        assert_eq!(tasks[0].gid, "dl1");
        assert_eq!(tasks[0].awaiting_confirmation, Some(true));

        let pending = magnet_meta(Some(CONFIRM_PENDING), None);
        assert!(blocks_unpause(Some(&pending), &paused_resolved_magnet()));
        // While metadata is still being fetched the task may be paused/resumed freely.
        let fetching =
            json!({ "gid": "m1", "status": "paused", "totalLength": "0", "files": [], "uris": [] });
        assert!(!blocks_unpause(Some(&pending), &fetching));
        let confirmed = magnet_meta(Some(CONFIRM_CONFIRMED), Some("m0"));
        assert!(!blocks_unpause(Some(&confirmed), &paused_resolved_magnet()));
        assert!(!blocks_unpause(None, &paused_resolved_magnet()));
    }

    #[test]
    fn error_task_exposes_code_and_message_and_removed_is_dropped() {
        let raw = json!({
            "gid": "e1",
            "status": "error",
            "totalLength": "100",
            "completedLength": "10",
            "downloadSpeed": "0",
            "connections": "0",
            "dir": "/d",
            "errorCode": "3",
            "errorMessage": "Resource not found",
            "files": [{ "index": "1", "path": "/d/x.bin", "length": "100", "completedLength": "10" }],
            "uris": [{ "uri": "https://example.com/x.bin" }]
        });
        let task = normalize_task(&raw, None, None).unwrap();
        assert_eq!(task.status, "error");
        assert_eq!(task.error_code, Some(3));
        assert_eq!(task.error.as_deref(), Some("Resource not found"));
        let removed = json!({ "gid": "r1", "status": "removed" });
        assert!(normalize_task(&removed, None, None).is_none());
    }

    #[test]
    fn waiting_positions_are_one_based_and_stats_match() {
        let raw1 = json!({ "gid": "w1", "status": "waiting", "totalLength": "1", "completedLength": "0", "files": [], "uris": [] });
        let raw2 = json!({ "gid": "w2", "status": "waiting", "totalLength": "1", "completedLength": "0", "files": [], "uris": [] });
        let tasks = build_tasks(&[sample_active()], &[raw1, raw2], &[], &HashMap::new());
        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].gid, "abc123");
        assert_eq!(tasks[1].queue_position, Some(1));
        assert_eq!(tasks[2].queue_position, Some(2));
        let stats = stats(&tasks);
        assert_eq!(stats.active, 1);
        assert_eq!(stats.waiting, 2);
        assert_eq!(stats.total, 3);
        assert_eq!(stats.total_speed, 10240);
    }

    #[test]
    fn uri_scheme_support() {
        assert_eq!(source_kind_for_uri("https://example.com/a"), Some("http"));
        assert_eq!(source_kind_for_uri("http://example.com/a"), Some("http"));
        assert_eq!(source_kind_for_uri("ftp://example.com/a"), Some("ftp"));
        assert_eq!(
            source_kind_for_uri("magnet:?xt=urn:btih:abc&dn=x"),
            Some("magnet")
        );
        assert!(source_kind_for_uri("magnet:?dn=x").is_none());
        assert!(source_kind_for_uri("file:///etc/passwd").is_none());
        assert!(source_kind_for_uri("javascript:alert(1)").is_none());
        assert!(source_kind_for_uri("https://").is_none());
    }
}
