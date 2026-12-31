//! Task REST API: snapshot, detail, add URI/torrent, pause/unpause/retry, remove/bulk,
//! pause-all/unpause-all. All writes validate directories against fnOS authorized roots.

use std::collections::HashSet;
use std::path::PathBuf;

use axum::extract::{Multipart, Path, Query, State};
use axum::Json;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::error::AppError;
use crate::extract::ApiJson;
use crate::paths::{self, DirError};
use crate::settings;
use crate::state::AppState;
use crate::tasks::{self, OutcomeError, Task};

pub const MAX_TORRENT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Deserialize, Default)]
pub struct AddUriInput {
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub options: Option<AddTaskOptions>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AddTaskOptions {
    #[serde(default)]
    pub max_download_limit: Option<i64>,
    #[serde(default)]
    pub split: Option<i64>,
    #[serde(default)]
    pub max_connection_per_server: Option<i64>,
    #[serde(default)]
    pub user_agent: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AddUriOutcome {
    pub input: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<OutcomeError>,
}

#[derive(Debug, Serialize)]
pub struct AddTorrentOutcome {
    pub file_name: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<OutcomeError>,
}

#[derive(Debug, Serialize)]
pub struct BulkOutcome {
    pub gid: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct DeleteQuery {
    #[serde(default, rename = "deleteFiles", alias = "delete_files")]
    pub delete_files: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct BulkInput {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub gids: Vec<String>,
    #[serde(default, rename = "deleteFiles", alias = "delete_files")]
    pub delete_files: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ConfirmInput {
    /// aria2 1-based file indexes to download; omitted/`null` means all files.
    #[serde(
        default,
        rename = "fileIndexes",
        alias = "file_indexes",
        alias = "files"
    )]
    pub file_indexes: Option<Vec<i64>>,
}

fn ensure_engine(state: &AppState) -> Result<(), AppError> {
    if state.engine.has_endpoint() {
        Ok(())
    } else {
        Err(AppError::service_unavailable(
            "engine_unavailable",
            "下载引擎尚未就绪，请稍后重试。",
        ))
    }
}

fn dir_error_to_app(error: DirError) -> AppError {
    let code = match &error {
        DirError::Invalid(_) => "invalid_dir",
        DirError::NotAllowed => "dir_not_allowed",
        DirError::Unavailable(_) => "dir_unavailable",
    };
    let message = error.message();
    AppError::unprocessable(code, message.clone(), vec![("dir", message)])
}

/// Resolve the request directory: explicit `dir` or settings.default_dir, must be inside
/// fnOS authorized roots. With `create = true` missing subdirectories are created (and
/// re-verified after symlink-aware canonicalization).
async fn resolve_request_dir(
    state: &AppState,
    raw_dir: Option<&str>,
    create: bool,
) -> Result<PathBuf, AppError> {
    let authorized = &state.authorized_dirs();
    if authorized.is_empty() {
        return Err(AppError::unprocessable(
            "no_authorized_dir",
            "尚未配置 fnOS 授权目录，无法添加下载任务。请先在飞牛应用设置中授权至少一个目录。",
            vec![],
        ));
    }
    // Do not trim the supplied directory: fnOS shared-folder names may end with a space.
    let candidate = match raw_dir.filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => dir.to_string(),
        None => {
            let saved =
                settings::load_settings(&state.db, authorized, state.config.listen.port()).await;
            if saved.default_dir.is_empty() {
                return Err(AppError::unprocessable(
                    "no_authorized_dir",
                    "尚未设置默认下载目录（default_dir），请先到设置页选择目录。",
                    vec![],
                ));
            }
            saved.default_dir
        }
    };
    paths::resolve_dir_in_roots(&candidate, authorized, create).map_err(dir_error_to_app)
}

/// Validate AddTaskOptions and map them to aria2 option strings (without `dir`).
fn build_add_options(
    options: &Option<AddTaskOptions>,
) -> Result<Map<String, Value>, Vec<(&'static str, String)>> {
    let mut map = Map::new();
    let Some(options) = options else {
        return Ok(map);
    };
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    if let Some(limit) = options.max_download_limit {
        if limit < 0 {
            fields.push((
                "options.max_download_limit",
                "单任务限速不能为负数（KiB/s）。".to_string(),
            ));
        } else if limit > 0 {
            map.insert(
                "max-download-limit".to_string(),
                Value::String(limit.saturating_mul(1024).to_string()),
            );
        }
    }
    if let Some(split) = options.split {
        if !(1..=16).contains(&split) {
            fields.push((
                "options.split",
                "每任务连接数需为 1–16 的整数。".to_string(),
            ));
        } else {
            map.insert("split".to_string(), Value::String(split.to_string()));
        }
    }
    if let Some(value) = options.max_connection_per_server {
        if !(1..=16).contains(&value) {
            fields.push((
                "options.max_connection_per_server",
                "每服务器连接数需为 1–16 的整数。".to_string(),
            ));
        } else {
            map.insert(
                "max-connection-per-server".to_string(),
                Value::String(value.to_string()),
            );
        }
    }
    if let Some(user_agent) = &options.user_agent {
        let trimmed = user_agent.trim();
        if trimmed.chars().count() > 512 {
            fields.push((
                "options.user_agent",
                "User-Agent 不能超过 512 个字符。".to_string(),
            ));
        } else if !trimmed.is_empty() {
            map.insert("user-agent".to_string(), Value::String(trimmed.to_string()));
        }
    }
    if fields.is_empty() {
        Ok(map)
    } else {
        Err(fields)
    }
}

fn control_error(error: crate::engine::EngineError) -> AppError {
    use crate::engine::EngineError;
    match &error {
        EngineError::Rpc { message, .. } => {
            let lower = message.to_ascii_lowercase();
            if lower.contains("not found") {
                AppError::not_found_code("task_not_found", "任务不存在或已被移除。")
            } else if lower.contains("cannot be")
                || lower.contains("not paused")
                || lower.contains("not active")
                || lower.contains("not waiting")
            {
                AppError::conflict(
                    "task_state_conflict",
                    format!("任务当前状态不允许该操作：{message}"),
                )
            } else {
                tasks::engine_error_to_app(error)
            }
        }
        _ => tasks::engine_error_to_app(error),
    }
}

async fn tell_status_raw(state: &AppState, gid: &str) -> Result<Value, AppError> {
    state
        .engine
        .call("aria2.tellStatus", vec![Value::String(gid.to_string())])
        .await
        .map_err(control_error)
}

fn state_conflict(message: &str) -> AppError {
    AppError::conflict("task_state_conflict", message)
}

async fn pause_one(state: &AppState, gid: &str) -> Result<(), AppError> {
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

async fn unpause_one(state: &AppState, gid: &str) -> Result<(), AppError> {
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
async fn retry_one(state: &AppState, gid: &str) -> Result<Option<String>, AppError> {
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

/// Validate all task files and resolve the real paths to delete BEFORE touching anything.
/// Rejects symlinks, path escapes, and anything outside the authorized roots.
fn plan_delete_files(state: &AppState, raw: &Value) -> Result<Vec<PathBuf>, AppError> {
    let authorized = paths::clean_roots(&state.authorized_dirs());
    if authorized.is_empty() {
        return Err(AppError::unprocessable(
            "dir_not_allowed",
            "没有 fnOS 授权目录，无法安全删除任务文件。",
            vec![],
        ));
    }
    let task_dir = raw.get("dir").and_then(Value::as_str).unwrap_or("");
    let task_dir_clean = paths::clean_absolute(task_dir).ok_or_else(|| {
        AppError::unprocessable(
            "dir_not_allowed",
            "任务目录无效，已取消删除任务文件。",
            vec![],
        )
    })?;
    if !authorized
        .iter()
        .any(|root| task_dir_clean.starts_with(root))
    {
        return Err(AppError::conflict(
            "delete_files_unsafe",
            "任务目录不在 fnOS 授权目录内，已取消删除任务文件。",
        ));
    }
    // Symlink-aware validation of the task dir itself (if it exists).
    paths::resolve_dir_in_roots(task_dir, &state.authorized_dirs(), false).map_err(|error| {
        AppError::conflict(
            "delete_files_unsafe",
            format!(
                "任务目录无法安全验证，已取消删除任务文件：{}",
                error.message()
            ),
        )
    })?;

    let files = raw
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut planned: Vec<PathBuf> = Vec::new();
    for file in files {
        let Some(path_str) = file.get("path").and_then(Value::as_str) else {
            continue;
        };
        if path_str.trim().is_empty() {
            continue;
        }
        let Some(cleaned) = paths::clean_absolute(path_str) else {
            return Err(AppError::conflict(
                "delete_files_unsafe",
                "任务文件路径无效，已取消删除任务文件。",
            ));
        };
        if !cleaned.starts_with(&task_dir_clean)
            || !authorized.iter().any(|root| cleaned.starts_with(root))
        {
            return Err(AppError::conflict(
                "delete_files_unsafe",
                "任务文件不在任务目录或 fnOS 授权目录内，已取消删除任务文件。",
            ));
        }
        match std::fs::symlink_metadata(&cleaned) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(AppError::server_error(
                    "delete_files_failed",
                    format!("无法检查任务文件，已取消删除：{error}"),
                ))
            }
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(AppError::conflict(
                        "delete_files_unsafe",
                        "任务文件是符号链接，出于安全考虑已取消删除任务文件。",
                    ));
                }
                if !metadata.is_file() {
                    continue;
                }
                let real = std::fs::canonicalize(&cleaned).map_err(|error| {
                    AppError::server_error(
                        "delete_files_failed",
                        format!("无法解析任务文件真实路径，已取消删除：{error}"),
                    )
                })?;
                let inside = authorized.iter().any(|root| {
                    std::fs::canonicalize(root)
                        .map(|real_root| real.starts_with(&real_root) && real != real_root)
                        .unwrap_or(false)
                });
                if !inside {
                    return Err(AppError::conflict(
                        "delete_files_unsafe",
                        "任务文件的真实路径不在 fnOS 授权目录内，已取消删除任务文件。",
                    ));
                }
                if !planned.contains(&real) {
                    planned.push(real);
                }
            }
        }
    }
    Ok(planned)
}

fn delete_planned_files(files: &[PathBuf]) -> Result<(), AppError> {
    let mut failures: Vec<String> = Vec::new();
    for path in files {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => failures.push(format!("{}：{error}", path.display())),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::server_error(
            "delete_files_failed",
            format!("任务已移除，但部分文件删除失败：{}", failures.join("；")),
        ))
    }
}

async fn remove_one(state: &AppState, gid: &str, delete_files: bool) -> Result<(), AppError> {
    ensure_engine(state)?;
    let raw = tell_status_raw(state, gid).await?;
    let status = raw
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    // Plan (and validate) file deletion before removing the task from aria2.
    let planned = if delete_files {
        plan_delete_files(state, &raw)?
    } else {
        Vec::new()
    };
    if matches!(status.as_str(), "active" | "waiting" | "paused") {
        state
            .engine
            .call("aria2.remove", vec![json!(gid)])
            .await
            .map_err(control_error)?;
    }
    match state
        .engine
        .call("aria2.removeDownloadResult", vec![json!(gid)])
        .await
    {
        Ok(_) => {}
        Err(error) if error.is_not_found() => {}
        Err(error) => return Err(control_error(error)),
    }
    tasks::remove_task_meta(&state.db, gid).await;
    if delete_files {
        delete_planned_files(&planned)?;
    }
    Ok(())
}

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

/// POST /api/tasks/uri -> AddUriOutcome[] (per-URL failures never roll back others).
pub async fn add_uri(
    State(state): State<AppState>,
    ApiJson(input): ApiJson<AddUriInput>,
) -> Result<Json<Vec<AddUriOutcome>>, AppError> {
    if state.authorized_dirs().is_empty() {
        return Err(AppError::unprocessable(
            "no_authorized_dir",
            "尚未配置 fnOS 授权目录，无法添加下载任务。请先在飞牛应用设置中授权至少一个目录。",
            vec![],
        ));
    }
    if input.urls.is_empty() {
        return Err(AppError::unprocessable(
            "validation_error",
            "请求校验失败",
            vec![("urls", "至少输入一个下载链接。".to_string())],
        ));
    }
    let mut options = build_add_options(&input.options).map_err(AppError::validation)?;
    ensure_engine(&state)?;
    let dir = resolve_request_dir(&state, input.dir.as_deref(), true).await?;
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    let now = state.clock.now_unix();
    let mut outcomes: Vec<AddUriOutcome> = Vec::with_capacity(input.urls.len());
    for raw_input in &input.urls {
        let trimmed = raw_input.trim();
        let Some(source) = tasks::source_kind_for_uri(trimmed) else {
            outcomes.push(AddUriOutcome {
                input: raw_input.clone(),
                ok: false,
                gid: None,
                task: None,
                error: Some(OutcomeError {
                    code: "unsupported_url".to_string(),
                    message: "不支持的链接格式，仅支持 http(s)、ftp 与磁力链接。".to_string(),
                }),
            });
            continue;
        };
        // Magnet: aria2 resolves metadata first and then pauses the generated content
        // download (`pause-metadata`). It stays paused until the user confirms the file list.
        let mut item_options = options.clone();
        let confirm_state = if source == "magnet" {
            item_options.insert("pause-metadata".to_string(), Value::String("true".into()));
            Some(tasks::CONFIRM_PENDING)
        } else {
            None
        };
        let item_options_json = serde_json::to_string(&Value::Object(item_options.clone())).ok();
        match state
            .engine
            .call(
                "aria2.addUri",
                vec![json!([trimmed]), Value::Object(item_options)],
            )
            .await
        {
            Ok(value) => {
                let Some(gid) = value
                    .as_str()
                    .filter(|gid| !gid.is_empty())
                    .map(str::to_string)
                else {
                    outcomes.push(AddUriOutcome {
                        input: raw_input.clone(),
                        ok: false,
                        gid: None,
                        task: None,
                        error: Some(OutcomeError {
                            code: "add_failed".to_string(),
                            message: "下载引擎未返回任务 GID。".to_string(),
                        }),
                    });
                    continue;
                };
                tasks::record_task_meta_full(
                    &state.db,
                    &gid,
                    now,
                    Some(source),
                    item_options_json.as_deref(),
                    confirm_state,
                    None,
                )
                .await;
                let task = tasks::fetch_task(&state, &gid).await.ok();
                outcomes.push(AddUriOutcome {
                    input: raw_input.clone(),
                    ok: true,
                    gid: Some(gid),
                    task,
                    error: None,
                });
            }
            Err(error) => {
                outcomes.push(AddUriOutcome {
                    input: raw_input.clone(),
                    ok: false,
                    gid: None,
                    task: None,
                    error: Some(OutcomeError {
                        code: "add_failed".to_string(),
                        message: format!("添加失败：{}", error.message()),
                    }),
                });
            }
        }
    }
    state.hub.notify();
    Ok(Json(outcomes))
}

fn torrent_failure(file_name: String, code: &str, message: &str) -> AddTorrentOutcome {
    AddTorrentOutcome {
        file_name,
        ok: false,
        gid: None,
        task: None,
        error: Some(OutcomeError {
            code: code.to_string(),
            message: message.to_string(),
        }),
    }
}

/// POST /api/tasks/torrent (multipart: file, dir, options[JSON string]).
/// Returns an AddTorrentOutcome (200) for file-level failures so the dialog can show them.
pub async fn add_torrent(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<AddTorrentOutcome>, AppError> {
    let mut file: Option<(String, Vec<u8>)> = None;
    let mut dir_raw: Option<String> = None;
    let mut options_raw: Option<String> = None;
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(error) => {
                return Err(AppError::bad_request(format!(
                    "multipart 解析失败：{error}"
                )))
            }
        };
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "file" => {
                let file_name = field.file_name().unwrap_or("").to_string();
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|error| AppError::bad_request(format!("读取上传文件失败：{error}")))?;
                file = Some((file_name, bytes.to_vec()));
            }
            "dir" => {
                dir_raw = Some(field.text().await.map_err(|error| {
                    AppError::bad_request(format!("读取 dir 字段失败：{error}"))
                })?);
            }
            "options" => {
                options_raw = Some(field.text().await.map_err(|error| {
                    AppError::bad_request(format!("读取 options 字段失败：{error}"))
                })?);
            }
            _ => {
                let _ = field.bytes().await;
            }
        }
    }

    let parsed_options: Option<AddTaskOptions> = match options_raw
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        Some(text) => match serde_json::from_str::<AddTaskOptions>(text) {
            Ok(options) => Some(options),
            Err(_) => {
                return Err(AppError::unprocessable(
                    "validation_error",
                    "请求校验失败",
                    vec![("options", "options 必须是 JSON 对象。".to_string())],
                ))
            }
        },
        None => None,
    };
    let mut options = build_add_options(&parsed_options).map_err(AppError::validation)?;

    let Some((raw_name, bytes)) = file else {
        return Err(AppError::unprocessable(
            "validation_error",
            "请求校验失败",
            vec![("file", "请选择 .torrent 文件。".to_string())],
        ));
    };
    let base = tasks::base_name(raw_name.trim());
    let display_name = if base.is_empty() {
        "未命名.torrent".to_string()
    } else {
        base
    };
    if !display_name.to_ascii_lowercase().ends_with(".torrent") {
        return Ok(Json(torrent_failure(
            display_name,
            "invalid_torrent",
            "仅支持 .torrent 文件。",
        )));
    }
    if bytes.is_empty() {
        return Ok(Json(torrent_failure(
            display_name,
            "invalid_torrent",
            "种子文件为空。",
        )));
    }
    if bytes.len() > MAX_TORRENT_BYTES {
        return Ok(Json(torrent_failure(
            display_name,
            "torrent_too_large",
            "种子文件不能超过 2 MB。",
        )));
    }
    if bytes.first() != Some(&b'd') {
        return Ok(Json(torrent_failure(
            display_name,
            "invalid_torrent",
            "种子文件格式无法识别（不是有效的 bencode）。",
        )));
    }

    if state.authorized_dirs().is_empty() {
        return Err(AppError::unprocessable(
            "no_authorized_dir",
            "尚未配置 fnOS 授权目录，无法添加下载任务。请先在飞牛应用设置中授权至少一个目录。",
            vec![],
        ));
    }
    ensure_engine(&state)?;
    let dir = resolve_request_dir(&state, dir_raw.as_deref(), true).await?;
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    let options_json = serde_json::to_string(&Value::Object(options.clone())).ok();
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    match state
        .engine
        .call(
            "aria2.addTorrent",
            vec![
                Value::String(encoded),
                json!([]),
                Value::Object(options.clone()),
            ],
        )
        .await
    {
        Ok(value) => {
            let Some(gid) = value
                .as_str()
                .filter(|gid| !gid.is_empty())
                .map(str::to_string)
            else {
                return Ok(Json(torrent_failure(
                    display_name,
                    "add_failed",
                    "下载引擎未返回任务 GID。",
                )));
            };
            tasks::record_task_meta(
                &state.db,
                &gid,
                state.clock.now_unix(),
                Some("torrent"),
                options_json.as_deref(),
            )
            .await;
            let task = tasks::fetch_task(&state, &gid).await.ok();
            state.hub.notify();
            Ok(Json(AddTorrentOutcome {
                file_name: display_name,
                ok: true,
                gid: Some(gid),
                task,
                error: None,
            }))
        }
        Err(error) => Ok(Json(torrent_failure(
            display_name,
            "add_failed",
            &format!("添加种子失败：{}", error.message()),
        ))),
    }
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

/// DELETE /api/tasks/:gid?deleteFiles=false
pub async fn delete_task(
    State(state): State<AppState>,
    Path(gid): Path<String>,
    Query(query): Query<DeleteQuery>,
) -> Result<Json<Value>, AppError> {
    remove_one(&state, &gid, query.delete_files.unwrap_or(false)).await?;
    state.hub.notify();
    Ok(Json(json!({ "ok": true })))
}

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
