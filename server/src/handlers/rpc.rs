//! `/jsonrpc` — aria2-compatible JSON-RPC gateway with MoDL RPC-token auth.
//!
//! - accepts `text/plain` (PikPakWeb simple request) and `application/json`; CORS only here.
//! - token via `params[0] = "token:<mdl_...>"` or `Authorization: Bearer <mdl_...>`;
//!   anonymous callers may only call `aria2.getVersion`.
//! - scope map per docs/design-v0.3.md §5.2; `system.multicall` authorizes each subcall.
//! - shutdown/forceShutdown/rpc-* internals are never exposed; getOption/getGlobalOption are
//!   scrubbed through a whitelist; add/change dir must stay inside token.allowed_dirs.
//! - JSON-RPC errors are returned in the body with HTTP 200 so PikPakWeb can read
//!   `payload.error` (it treats non-2xx as a generic HTTP failure).
#![allow(clippy::result_large_err)]

use std::path::PathBuf;

use axum::body::to_bytes;
use axum::extract::State;
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_MAX_AGE, AUTHORIZATION, CONTENT_TYPE, ORIGIN, VARY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Map, Value};

use crate::audit;
use crate::engine::EngineError;
use crate::paths;
use crate::settings;
use crate::state::AppState;
use crate::tasks;
use crate::tokens::{self, TokenRecord};

const RPC_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Options that may be returned by getOption/getGlobalOption (whitelist scrub).
const SAFE_OPTION_KEYS: &[&str] = &[
    "dir",
    "out",
    "max-concurrent-downloads",
    "max-connection-per-server",
    "split",
    "min-split-size",
    "user-agent",
    "max-overall-download-limit",
    "max-overall-upload-limit",
    "max-download-limit",
    "max-upload-limit",
    "continue",
    "auto-file-renaming",
    "allow-overwrite",
    "file-allocation",
    "disk-cache",
    "max-tries",
    "retry-wait",
    "timeout",
    "connect-timeout",
    "lowest-speed-limit",
    "max-file-not-found",
    "max-download-result",
    "save-session-interval",
    "enable-rpc",
    "daemon",
    "quiet",
    "summary-interval",
    "download-result",
    "human-readable",
    "show-console-readout",
    "console-log-level",
    "log-level",
    "bt-max-peers",
    "bt-request-peer-speed-limit",
    "seed-ratio",
    "seed-time",
    "follow-torrent",
    "follow-metalink",
    "check-integrity",
    "real-time-chunk-checksum",
    "bt-save-metadata",
    "bt-load-saved-metadata",
    "bt-enable-lpd",
    "remote-time",
    "conditional-get",
    "referer",
];

fn is_safe_option_key(key: &str) -> bool {
    SAFE_OPTION_KEYS.contains(&key)
}

/// Internal / sensitive options that change* must never touch.
fn is_forbidden_change_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if lower == "save-session-interval" {
        return false;
    }
    lower.starts_with("rpc-")
        || lower.contains("secret")
        || lower.contains("proxy")
        || lower.contains("session")
        || lower.contains("certificate")
        || lower.contains("private-key")
        || lower.contains("dht-file")
        || lower == "input-file"
        || lower == "conf-path"
        || lower == "log"
        || lower == "log-level"
        || lower == "console-log-level"
        || lower == "daemon"
        || lower == "enable-rpc"
        || lower == "listen-port"
        || lower == "dht-listen-port"
        || lower == "pause-metadata"
}

fn filter_option_object(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(key, _)| is_safe_option_key(key))
                .collect(),
        ),
        other => other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    Public,
    Read,
    Add,
    Control,
    Manage,
    Hidden,
}

fn policy_for(method: &str) -> Policy {
    match method {
        "aria2.getVersion" => Policy::Public,
        "aria2.tellActive"
        | "aria2.tellWaiting"
        | "aria2.tellStopped"
        | "aria2.tellStatus"
        | "aria2.getGlobalStat"
        | "aria2.getFiles"
        | "aria2.getUris"
        | "aria2.getOption"
        | "aria2.getGlobalOption"
        | "aria2.getPeers"
        | "aria2.getServers"
        | "aria2.getSessionInfo" => Policy::Read,
        "aria2.addUri" | "aria2.addTorrent" | "aria2.addMetalink" => Policy::Add,
        "aria2.pause"
        | "aria2.unpause"
        | "aria2.forcePause"
        | "aria2.pauseAll"
        | "aria2.unpauseAll"
        | "aria2.forcePauseAll"
        | "aria2.remove"
        | "aria2.forceRemove"
        | "aria2.removeDownloadResult"
        | "aria2.changePosition"
        | "aria2.changeUri" => Policy::Control,
        "aria2.changeOption"
        | "aria2.changeGlobalOption"
        | "aria2.saveSession"
        | "aria2.purgeDownloadResult" => Policy::Manage,
        _ => Policy::Hidden,
    }
}

fn scope_for(policy: Policy) -> Option<&'static str> {
    match policy {
        Policy::Public | Policy::Hidden => None,
        Policy::Read => Some("read"),
        Policy::Add => Some("add"),
        Policy::Control => Some("control"),
        Policy::Manage => Some("manage"),
    }
}

fn is_mutating(method: &str) -> bool {
    !matches!(
        method,
        "aria2.getVersion"
            | "aria2.tellActive"
            | "aria2.tellWaiting"
            | "aria2.tellStopped"
            | "aria2.tellStatus"
            | "aria2.getGlobalStat"
            | "aria2.getFiles"
            | "aria2.getUris"
            | "aria2.getOption"
            | "aria2.getGlobalOption"
            | "aria2.getPeers"
            | "aria2.getServers"
            | "aria2.getSessionInfo"
            | "aria2.saveSession"
    )
}

#[derive(Debug)]
struct CallError {
    code: i64,
    message: String,
    data: Option<Value>,
    denied: bool,
    note: String,
    token_name: Option<String>,
    token_id: Option<String>,
}

impl CallError {
    fn new(code: i64, message: impl Into<String>, denied: bool, note: &str) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
            denied,
            note: note.to_string(),
            token_name: None,
            token_id: None,
        }
    }

    fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(-32602, message, false, "invalid params")
    }

    fn unauthorized() -> Self {
        Self::new(-32001, "Unauthorized", true, "unauthorized")
    }

    fn token_invalid(record: &TokenRecord, expired: bool) -> Self {
        let mut error = Self::new(
            -32002,
            "Token expired or disabled",
            true,
            if expired {
                "token expired"
            } else {
                "token disabled"
            },
        );
        error.token_name = Some(record.name.clone());
        error.token_id = Some(record.id.clone());
        error
    }

    fn forbidden(scope: &str) -> Self {
        let mut error = Self::new(
            -32003,
            format!("Forbidden: requires scope {scope}"),
            true,
            &format!("requires scope {scope}"),
        );
        error.data = Some(json!({ "requiredScope": scope }));
        error
    }

    fn directory() -> Self {
        Self::new(
            -32004,
            "Directory not allowed",
            true,
            "directory not allowed",
        )
    }

    fn method_not_found(method: &str) -> Self {
        Self::new(
            -32601,
            format!("Method not found: {method}"),
            false,
            "method not found",
        )
    }

    fn engine(error: EngineError) -> Self {
        match error {
            EngineError::NotRunning => {
                Self::new(-32603, "下载引擎尚未就绪", false, "engine unavailable")
            }
            EngineError::Rpc { code, message } => Self::new(code, message, false, "engine error"),
            EngineError::Transport(_) => {
                Self::new(-32603, "下载引擎通信失败", false, "engine transport error")
            }
        }
    }
}

fn error_object(error: &CallError) -> Value {
    let mut map = Map::new();
    map.insert("code".into(), Value::from(error.code));
    map.insert("message".into(), Value::String(error.message.clone()));
    if let Some(data) = &error.data {
        map.insert("data".into(), data.clone());
    }
    Value::Object(map)
}

fn rpc_success_value(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error_value(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

fn rpc_error_from(id: Value, error: &CallError) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": error_object(error) })
}

#[allow(clippy::too_many_arguments)]
async fn audit_call(
    state: &AppState,
    now: i64,
    ip: &str,
    method: &str,
    outcome: &str,
    token_name: Option<&str>,
    token_id: Option<&str>,
    note: Option<&str>,
) {
    let method_short: String = method.chars().take(100).collect();
    audit::record(
        &state.db,
        now,
        "rpc",
        outcome,
        &method_short,
        token_id,
        token_name,
        ip,
        note,
    )
    .await;
}

fn bearer_from_headers(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(AUTHORIZATION)?.to_str().ok()?.trim();
    if raw.len() >= 7 && raw[..7].eq_ignore_ascii_case("bearer ") {
        Some(raw[7..].trim().to_string())
    } else if raw.eq_ignore_ascii_case("bearer") {
        Some(String::new())
    } else {
        None
    }
}

/// Resolve a plaintext RPC token to an active record (hash lookup + expiry/disabled check).
async fn resolve_token(
    state: &AppState,
    secret: &str,
    ip: &str,
    now: i64,
) -> Result<TokenRecord, CallError> {
    if secret.is_empty() {
        return Err(CallError::unauthorized());
    }
    let hash = tokens::hash_secret(secret);
    let record = match tokens::find_by_hash(&state.db, &hash).await {
        Ok(record) => record,
        Err(error) => {
            tracing::error!(%error, "RPC token lookup failed");
            return Err(CallError::new(
                -32603,
                "Internal error",
                false,
                "token lookup failed",
            ));
        }
    };
    let Some(record) = record else {
        return Err(CallError::unauthorized());
    };
    if record.is_disabled() {
        return Err(CallError::token_invalid(&record, false));
    }
    if record.is_expired(now) {
        return Err(CallError::token_invalid(&record, true));
    }
    tokens::touch_last_used(&state.db, &record, ip, now).await;
    Ok(record)
}

fn token_dir_roots(token: Option<&TokenRecord>) -> Vec<PathBuf> {
    token
        .map(|record| record.allowed_dirs.iter().map(PathBuf::from).collect())
        .unwrap_or_default()
}

fn resolve_rpc_add_dir(
    raw: Option<&Value>,
    token: Option<&TokenRecord>,
    authorized: &[PathBuf],
    token_dirs: &[PathBuf],
) -> Result<PathBuf, CallError> {
    let text = match raw {
        Some(Value::String(dir)) if !dir.trim().is_empty() => dir.clone(),
        Some(Value::Null) | None => {
            let Some(first) = token.and_then(|record| record.allowed_dirs.first()) else {
                return Err(CallError::directory());
            };
            first.clone()
        }
        Some(_) => return Err(CallError::invalid_params("dir must be a string")),
    };
    paths::resolve_dir_for_token(&text, authorized, token_dirs, true)
        .map_err(|_| CallError::directory())
}

fn validate_add_option_keys(options: &Map<String, Value>) -> Result<(), CallError> {
    for key in options.keys() {
        if is_forbidden_change_key(key) {
            return Err(CallError::invalid_params(format!(
                "Option not allowed: {key}"
            )));
        }
    }
    if let Some(out) = options.get("out") {
        let Some(out) = out.as_str() else {
            return Err(CallError::invalid_params("out must be a string"));
        };
        if out.trim().is_empty()
            || out.contains('/')
            || out.contains('\\')
            || out == "."
            || out == ".."
        {
            return Err(CallError::invalid_params("out must be a single file name"));
        }
    }
    Ok(())
}

fn validate_change_options(
    options: &mut Map<String, Value>,
    authorized: &[PathBuf],
    token_dirs: &[PathBuf],
) -> Result<(), CallError> {
    for key in options.keys() {
        if is_forbidden_change_key(key) {
            return Err(CallError::invalid_params(format!(
                "Option not allowed: {key}"
            )));
        }
    }
    if let Some(dir_value) = options.get("dir") {
        let Some(dir_text) = dir_value.as_str() else {
            return Err(CallError::invalid_params("dir must be a string"));
        };
        let cleaned = paths::resolve_dir_for_token(dir_text, authorized, token_dirs, true)
            .map_err(|_| CallError::directory())?;
        options.insert(
            "dir".to_string(),
            Value::String(paths::display_path(&cleaned)),
        );
    }
    Ok(())
}

fn settings_option_error(fields: &[(&'static str, String)]) -> CallError {
    CallError::invalid_params(format!(
        "invalid option value: {}",
        fields
            .iter()
            .map(|(key, message)| format!("{key}: {message}"))
            .collect::<Vec<_>>()
            .join("; ")
    ))
}

async fn call_engine(
    state: &AppState,
    method: &str,
    params: Vec<Value>,
) -> Result<Value, CallError> {
    state
        .engine
        .call(method, params)
        .await
        .map_err(CallError::engine)
}

async fn add_uri_via_rpc(
    state: &AppState,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let mut iter = params.into_iter();
    let Some(Value::Array(urls_value)) = iter.next() else {
        return Err(CallError::invalid_params("addUri expects [urls, options?]"));
    };
    if urls_value.is_empty() {
        return Err(CallError::invalid_params(
            "addUri requires at least one URI",
        ));
    }
    let mut urls: Vec<String> = Vec::with_capacity(urls_value.len());
    for value in urls_value {
        let Some(uri) = value.as_str() else {
            return Err(CallError::invalid_params("urls must be strings"));
        };
        if uri.trim().is_empty() {
            return Err(CallError::invalid_params("urls must not be empty"));
        }
        urls.push(uri.to_string());
    }
    let mut options: Map<String, Value> = match iter.next() {
        Some(Value::Object(map)) => map,
        None => Map::new(),
        Some(_) => return Err(CallError::invalid_params("options must be an object")),
    };
    if iter.next().is_some() {
        return Err(CallError::invalid_params("addUri received too many params"));
    }
    let token_dirs = token_dir_roots(token);
    let dir = resolve_rpc_add_dir(
        options.get("dir"),
        token,
        &state.config.authorized_dirs,
        &token_dirs,
    )?;
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    validate_add_option_keys(&options)?;
    let options_json = serde_json::to_string(&Value::Object(options.clone())).ok();
    let result = call_engine(
        state,
        "aria2.addUri",
        vec![json!(urls), Value::Object(options)],
    )
    .await?;
    if let Some(gid) = result.as_str() {
        let source = urls
            .first()
            .and_then(|uri| tasks::source_kind_for_uri(uri))
            .unwrap_or("http");
        tasks::record_task_meta(&state.db, gid, now, Some(source), options_json.as_deref()).await;
        state.hub.notify();
    }
    Ok(result)
}

async fn add_torrent_via_rpc(
    state: &AppState,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let mut iter = params.into_iter();
    let Some(Value::String(torrent)) = iter.next() else {
        return Err(CallError::invalid_params(
            "addTorrent expects [torrent(base64), uris?, options?]",
        ));
    };
    if torrent.is_empty() {
        return Err(CallError::invalid_params("torrent must not be empty"));
    }
    let (uris, mut options): (Vec<Value>, Map<String, Value>) = match iter.next() {
        None => (Vec::new(), Map::new()),
        Some(Value::Array(uris)) => match iter.next() {
            None => (uris, Map::new()),
            Some(Value::Object(map)) => (uris, map),
            Some(_) => return Err(CallError::invalid_params("options must be an object")),
        },
        Some(Value::Object(map)) => (Vec::new(), map),
        Some(_) => return Err(CallError::invalid_params("uris must be an array")),
    };
    if iter.next().is_some() {
        return Err(CallError::invalid_params(
            "addTorrent received too many params",
        ));
    }
    let token_dirs = token_dir_roots(token);
    let dir = resolve_rpc_add_dir(
        options.get("dir"),
        token,
        &state.config.authorized_dirs,
        &token_dirs,
    )?;
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    validate_add_option_keys(&options)?;
    let options_json = serde_json::to_string(&Value::Object(options.clone())).ok();
    let result = call_engine(
        state,
        "aria2.addTorrent",
        vec![
            Value::String(torrent),
            Value::Array(uris),
            Value::Object(options),
        ],
    )
    .await?;
    if let Some(gid) = result.as_str() {
        tasks::record_task_meta(
            &state.db,
            gid,
            now,
            Some("torrent"),
            options_json.as_deref(),
        )
        .await;
        state.hub.notify();
    }
    Ok(result)
}

async fn add_metalink_via_rpc(
    state: &AppState,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let mut iter = params.into_iter();
    let Some(Value::String(metalink)) = iter.next() else {
        return Err(CallError::invalid_params(
            "addMetalink expects [metalink(base64), options?]",
        ));
    };
    if metalink.is_empty() {
        return Err(CallError::invalid_params("metalink must not be empty"));
    }
    let mut options: Map<String, Value> = match iter.next() {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        Some(_) => return Err(CallError::invalid_params("options must be an object")),
    };
    if iter.next().is_some() {
        return Err(CallError::invalid_params(
            "addMetalink received too many params",
        ));
    }
    let token_dirs = token_dir_roots(token);
    let dir = resolve_rpc_add_dir(
        options.get("dir"),
        token,
        &state.config.authorized_dirs,
        &token_dirs,
    )?;
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    validate_add_option_keys(&options)?;
    let options_json = serde_json::to_string(&Value::Object(options.clone())).ok();
    let result = call_engine(
        state,
        "aria2.addMetalink",
        vec![Value::String(metalink), Value::Object(options)],
    )
    .await?;
    if let Some(gids) = result.as_array() {
        for gid in gids {
            if let Some(gid) = gid.as_str() {
                tasks::record_task_meta(
                    &state.db,
                    gid,
                    now,
                    Some("torrent"),
                    options_json.as_deref(),
                )
                .await;
            }
        }
    }
    state.hub.notify();
    Ok(result)
}

async fn execute_allowed(
    state: &AppState,
    method: &str,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let token_dirs = token_dir_roots(token);
    let authorized = &state.config.authorized_dirs;
    match method {
        "aria2.getVersion" => call_engine(state, method, params).await,
        "aria2.getGlobalOption" => {
            let result = call_engine(state, method, params).await?;
            Ok(filter_option_object(result))
        }
        "aria2.getOption" => {
            if params.is_empty() {
                return Err(CallError::invalid_params("getOption requires a gid"));
            }
            let result = call_engine(state, method, params).await?;
            Ok(filter_option_object(result))
        }
        "aria2.addUri" => add_uri_via_rpc(state, params, token, now).await,
        "aria2.addTorrent" => add_torrent_via_rpc(state, params, token, now).await,
        "aria2.addMetalink" => add_metalink_via_rpc(state, params, token, now).await,
        "aria2.changeGlobalOption" => {
            let mut iter = params.into_iter();
            let Some(Value::Object(mut options)) = iter.next() else {
                return Err(CallError::invalid_params(
                    "changeGlobalOption expects [options]",
                ));
            };
            if iter.next().is_some() {
                return Err(CallError::invalid_params(
                    "changeGlobalOption received too many params",
                ));
            }
            validate_change_options(&mut options, authorized, &token_dirs)?;
            // Validate the settings-mappable subset BEFORE touching the engine, so a value we
            // cannot persist is never applied. Nothing is written to app_settings until aria2's
            // changeGlobalOption succeeds; only then are the mapped fields saved.
            let next_settings = match settings::settings_patch_from_rpc_global_options(&options) {
                Ok(None) => None,
                Ok(Some(patch)) => {
                    let saved =
                        settings::load_settings(&state.db, authorized, state.config.listen.port())
                            .await;
                    match settings::apply_patch(&saved, &patch, authorized) {
                        Ok(next) => Some(next),
                        Err(fields) => return Err(settings_option_error(&fields)),
                    }
                }
                Err(fields) => return Err(settings_option_error(&fields)),
            };
            let result = call_engine(
                state,
                "aria2.changeGlobalOption",
                vec![Value::Object(options)],
            )
            .await?;
            if let Some(next) = next_settings {
                if let Err(error) = settings::save_settings(&state.db, &next).await {
                    // The engine already accepted the change; report the persistence failure
                    // instead of returning OK with a stale settings row.
                    tracing::error!(%error, "failed to persist settings after aria2.changeGlobalOption");
                    return Err(CallError::new(
                        -32603,
                        "下载引擎已应用选项，但保存设置失败",
                        false,
                        "settings persist failed",
                    ));
                }
            }
            state.hub.notify();
            Ok(result)
        }
        "aria2.changeOption" => {
            let mut iter = params.into_iter();
            let Some(Value::String(gid)) = iter.next() else {
                return Err(CallError::invalid_params(
                    "changeOption expects [gid, options]",
                ));
            };
            let Some(Value::Object(mut options)) = iter.next() else {
                return Err(CallError::invalid_params(
                    "changeOption expects [gid, options]",
                ));
            };
            if iter.next().is_some() {
                return Err(CallError::invalid_params(
                    "changeOption received too many params",
                ));
            }
            validate_change_options(&mut options, authorized, &token_dirs)?;
            let result = call_engine(
                state,
                "aria2.changeOption",
                vec![Value::String(gid), Value::Object(options)],
            )
            .await?;
            state.hub.notify();
            Ok(result)
        }
        "aria2.changePosition" | "aria2.changeUri" => {
            if params.len() < 2 {
                return Err(CallError::invalid_params("invalid params"));
            }
            let result = call_engine(state, method, params).await?;
            state.hub.notify();
            Ok(result)
        }
        _ => {
            let mutating = is_mutating(method);
            let result = call_engine(state, method, params).await?;
            if mutating {
                state.hub.notify();
            }
            Ok(result)
        }
    }
}

async fn authorize_and_execute(
    state: &AppState,
    method: &str,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let policy = policy_for(method);
    if policy == Policy::Hidden {
        return Err(CallError::method_not_found(method));
    }
    if let Some(scope) = scope_for(policy) {
        match token {
            None => return Err(CallError::unauthorized()),
            Some(record) if !record.scopes.iter().any(|item| item == scope) => {
                return Err(CallError::forbidden(scope));
            }
            _ => {}
        }
    }
    execute_allowed(state, method, params, token, now).await
}

async fn handle_single(
    state: &AppState,
    bearer: Option<&str>,
    request: &Value,
    ip: &str,
    now: i64,
) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let Some(object) = request.as_object() else {
        return rpc_error_value(Value::Null, -32600, "Invalid Request", None);
    };
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return rpc_error_value(id, -32600, "Invalid Request: missing method", None);
    };
    let params_value = object
        .get("params")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let Some(params_array) = params_value.as_array() else {
        return rpc_error_value(id, -32600, "Invalid Request: params must be an array", None);
    };
    let log_method: String = method.chars().take(100).collect();
    if method == "system.multicall" {
        return handle_multicall(state, bearer, id, params_array.clone(), ip, now).await;
    }

    let mut params = params_array.clone();
    let mut candidate: Option<String> = match params.first().and_then(Value::as_str) {
        Some(first) if first.starts_with("token:") => {
            let secret = first["token:".len()..].to_string();
            params.remove(0);
            Some(secret)
        }
        _ => None,
    };
    if candidate.is_none() {
        candidate = bearer.map(str::to_string);
    }
    let (token, token_error): (Option<TokenRecord>, Option<CallError>) = match candidate.as_deref()
    {
        None => (None, None),
        Some(secret) => match resolve_token(state, secret, ip, now).await {
            Ok(record) => (Some(record), None),
            Err(error) => (None, Some(error)),
        },
    };
    let result = if let Some(error) = token_error {
        Err(error)
    } else {
        authorize_and_execute(state, method, params, token.as_ref(), now).await
    };
    let (outcome, note) = match &result {
        Ok(_) => ("ok", None),
        Err(error) => (
            if error.denied { "denied" } else { "error" },
            Some(format!("{} · {}", error.note, error.code)),
        ),
    };
    let (audit_name, audit_id): (Option<String>, Option<String>) = match (&token, &result) {
        (Some(record), _) => (Some(record.name.clone()), Some(record.id.clone())),
        (None, Err(error)) => (error.token_name.clone(), error.token_id.clone()),
        _ => (None, None),
    };
    audit_call(
        state,
        now,
        ip,
        &log_method,
        outcome,
        audit_name.as_deref(),
        audit_id.as_deref(),
        note.as_deref(),
    )
    .await;
    match result {
        Ok(value) => rpc_success_value(id, value),
        Err(error) => rpc_error_from(id, &error),
    }
}

async fn handle_multicall(
    state: &AppState,
    bearer: Option<&str>,
    id: Value,
    params: Vec<Value>,
    ip: &str,
    now: i64,
) -> Value {
    let mut params = params;
    let mut outer_candidate: Option<String> = match params.first().and_then(Value::as_str) {
        Some(first) if first.starts_with("token:") => {
            let secret = first["token:".len()..].to_string();
            params.remove(0);
            Some(secret)
        }
        _ => None,
    };
    if outer_candidate.is_none() {
        outer_candidate = bearer.map(str::to_string);
    }
    let outer_token: Option<TokenRecord> = match outer_candidate.as_deref() {
        None => None,
        Some(secret) => match resolve_token(state, secret, ip, now).await {
            Ok(record) => Some(record),
            Err(error) => {
                audit_call(
                    state,
                    now,
                    ip,
                    "system.multicall",
                    if error.denied { "denied" } else { "error" },
                    error.token_name.as_deref(),
                    error.token_id.as_deref(),
                    Some(&format!("{} · {}", error.note, error.code)),
                )
                .await;
                return rpc_error_from(id, &error);
            }
        },
    };
    if params.len() != 1 || !params[0].is_array() {
        audit_call(
            state,
            now,
            ip,
            "system.multicall",
            "error",
            outer_token.as_ref().map(|record| record.name.as_str()),
            outer_token.as_ref().map(|record| record.id.as_str()),
            Some("invalid params · -32602"),
        )
        .await;
        return rpc_error_value(
            id,
            -32602,
            "system.multicall expects [[{methodName, params}...]]",
            None,
        );
    }
    let subcalls = params[0].as_array().cloned().unwrap_or_default();
    let mut responses: Vec<Value> = Vec::with_capacity(subcalls.len());
    for subcall in subcalls {
        let Some(object) = subcall.as_object() else {
            responses.push(json!({"error": {"code": -32600, "message": "Invalid Request"}}));
            continue;
        };
        let Some(sub_method) = object
            .get("methodName")
            .or_else(|| object.get("method"))
            .and_then(Value::as_str)
        else {
            responses.push(json!({"error": {"code": -32600, "message": "Invalid Request: missing methodName"}}));
            continue;
        };
        let sub_method_log: String = sub_method.chars().take(100).collect();
        let mut sub_params: Vec<Value> = match object.get("params") {
            None => Vec::new(),
            Some(Value::Array(values)) => values.clone(),
            Some(_) => {
                audit_call(
                    state,
                    now,
                    ip,
                    &sub_method_log,
                    "error",
                    outer_token.as_ref().map(|record| record.name.as_str()),
                    outer_token.as_ref().map(|record| record.id.as_str()),
                    Some("invalid params · -32602"),
                )
                .await;
                responses
                    .push(json!({"error": {"code": -32602, "message": "params must be an array"}}));
                continue;
            }
        };
        let mut sub_candidate: Option<String> = match sub_params.first().and_then(Value::as_str) {
            Some(first) if first.starts_with("token:") => {
                let secret = first["token:".len()..].to_string();
                sub_params.remove(0);
                Some(secret)
            }
            _ => None,
        };
        let sub_token: Option<TokenRecord> = if let Some(secret) = sub_candidate.take() {
            match resolve_token(state, &secret, ip, now).await {
                Ok(record) => Some(record),
                Err(error) => {
                    audit_call(
                        state,
                        now,
                        ip,
                        &sub_method_log,
                        if error.denied { "denied" } else { "error" },
                        error.token_name.as_deref(),
                        error.token_id.as_deref(),
                        Some(&format!("{} · {}", error.note, error.code)),
                    )
                    .await;
                    responses.push(json!({ "error": error_object(&error) }));
                    continue;
                }
            }
        } else {
            outer_token.clone()
        };
        let result =
            authorize_and_execute(state, sub_method, sub_params, sub_token.as_ref(), now).await;
        let (outcome, note) = match &result {
            Ok(_) => ("ok", None),
            Err(error) => (
                if error.denied { "denied" } else { "error" },
                Some(format!("{} · {}", error.note, error.code)),
            ),
        };
        audit_call(
            state,
            now,
            ip,
            &sub_method_log,
            outcome,
            sub_token.as_ref().map(|record| record.name.as_str()),
            sub_token.as_ref().map(|record| record.id.as_str()),
            note.as_deref(),
        )
        .await;
        match result {
            Ok(value) => responses.push(Value::Array(vec![value])),
            Err(error) => responses.push(json!({ "error": error_object(&error) })),
        }
    }
    rpc_success_value(id, Value::Array(responses))
}

fn origin_allowed(settings: &settings::AppSettings, origin: &str) -> bool {
    let origin = origin.trim();
    !origin.is_empty()
        && settings
            .allowed_origins
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(origin.trim_end_matches('/')))
}

fn json_response(status: StatusCode, body: Value, origin: Option<&str>, allowed: bool) -> Response {
    let mut response = (status, Json(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        "content-type",
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    if let Some(origin) = origin {
        headers.insert(VARY, HeaderValue::from_static("Origin"));
        if allowed {
            if let Ok(value) = HeaderValue::from_str(origin) {
                headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
            }
        }
    }
    response
}

/// OPTIONS /jsonrpc — CORS preflight only for origins in settings.allowed_origins.
pub async fn rpc_options(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let loaded = settings::load_settings(
        &state.db,
        &state.config.authorized_dirs,
        state.config.listen.port(),
    )
    .await;
    let origin = headers
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let allowed = origin
        .as_deref()
        .map(|value| origin_allowed(&loaded, value))
        .unwrap_or(true);
    let mut response = if allowed {
        StatusCode::NO_CONTENT.into_response()
    } else {
        StatusCode::FORBIDDEN.into_response()
    };
    let response_headers = response.headers_mut();
    if let Some(origin) = origin.as_deref() {
        response_headers.insert(VARY, HeaderValue::from_static("Origin"));
        if allowed {
            if let Ok(value) = HeaderValue::from_str(origin) {
                response_headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
            }
        }
    }
    if allowed {
        response_headers.insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("POST, OPTIONS"),
        );
        response_headers.insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Authorization, Content-Type"),
        );
        response_headers.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    }
    response
}

/// POST /jsonrpc — accepts text/plain and application/json bodies.
pub async fn rpc_post(State(state): State<AppState>, request: axum::extract::Request) -> Response {
    let (parts, body) = request.into_parts();
    let headers = parts.headers;
    let origin = headers
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let loaded = settings::load_settings(
        &state.db,
        &state.config.authorized_dirs,
        state.config.listen.port(),
    )
    .await;
    let allowed = origin
        .as_deref()
        .map(|value| origin_allowed(&loaded, value))
        .unwrap_or(true);
    if !allowed {
        return json_response(
            StatusCode::FORBIDDEN,
            rpc_error_value(Value::Null, -32001, "Origin not allowed", None),
            origin.as_deref(),
            false,
        );
    }
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if content_type != "text/plain" && content_type != "application/json" {
        return json_response(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            rpc_error_value(
                Value::Null,
                -32600,
                "Content-Type must be application/json or text/plain",
                None,
            ),
            origin.as_deref(),
            true,
        );
    }
    let bytes = match to_bytes(body, RPC_MAX_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return json_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                rpc_error_value(Value::Null, -32600, "Request body too large", None),
                origin.as_deref(),
                true,
            );
        }
    };
    let parsed: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => {
            return json_response(
                StatusCode::OK,
                rpc_error_value(Value::Null, -32700, "Parse error", None),
                origin.as_deref(),
                true,
            );
        }
    };
    let bearer = bearer_from_headers(&headers);
    let ip = parts
        .extensions
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|axum::extract::ConnectInfo(address)| address.ip().to_string())
        .unwrap_or_else(|| "0.0.0.0".to_string());
    let now = state.clock.now_unix();
    let body = match parsed {
        Value::Array(items) => {
            if items.is_empty() {
                rpc_error_value(Value::Null, -32600, "Invalid Request", None)
            } else {
                let mut responses = Vec::with_capacity(items.len());
                for item in &items {
                    responses.push(handle_single(&state, bearer.as_deref(), item, &ip, now).await);
                }
                Value::Array(responses)
            }
        }
        other => handle_single(&state, bearer.as_deref(), &other, &ip, now).await,
    };
    json_response(StatusCode::OK, body, origin.as_deref(), true)
}
