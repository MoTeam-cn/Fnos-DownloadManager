//! Adding HTTP(S), FTP and magnet URIs to the download engine.

use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};

use crate::error::AppError;
use crate::extract::ApiJson;
use crate::paths;
use crate::state::AppState;
use crate::tasks::{self, OutcomeError};

use super::common::{build_add_options, ensure_engine, resolve_request_dir};
use super::types::{AddUriInput, AddUriOutcome};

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
