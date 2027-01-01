//! Option scrubbing and add/change directory validation for the RPC gateway.

#![allow(clippy::result_large_err)]

use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::paths;
use crate::tokens::TokenRecord;

use super::error::CallError;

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

pub(super) fn filter_option_object(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(key, _)| is_safe_option_key(key))
                .collect(),
        ),
        other => other,
    }
}

pub(super) fn token_dir_roots(token: Option<&TokenRecord>) -> Vec<PathBuf> {
    token
        .map(|record| record.allowed_dirs.iter().map(PathBuf::from).collect())
        .unwrap_or_default()
}

pub(super) fn resolve_rpc_add_dir(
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

pub(super) fn validate_add_option_keys(options: &Map<String, Value>) -> Result<(), CallError> {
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

pub(super) fn validate_change_options(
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

pub(super) fn settings_option_error(fields: &[(&'static str, String)]) -> CallError {
    CallError::invalid_params(format!(
        "invalid option value: {}",
        fields
            .iter()
            .map(|(key, message)| format!("{key}: {message}"))
            .collect::<Vec<_>>()
            .join("; ")
    ))
}
