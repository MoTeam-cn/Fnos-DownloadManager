//! Multipart `.torrent` upload handling for the task REST API.

use axum::extract::{Multipart, State};
use axum::Json;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::error::AppError;
use crate::paths;
use crate::state::AppState;
use crate::tasks::{self, OutcomeError};

use super::common::{build_add_options, ensure_engine, resolve_request_dir};
use super::types::{AddTaskOptions, AddTorrentOutcome, MAX_TORRENT_BYTES};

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
