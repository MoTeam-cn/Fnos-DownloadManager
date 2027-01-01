//! Mapping settings to aria2 global options and reconciling engine-reported values.

use serde_json::Value;

use super::model::{AppSettings, SettingsPatch};
use super::sanitize::valid_file_allocation;

/// Global options pushed into aria2 for the settings we own.
pub fn aria2_global_options(settings: &AppSettings) -> serde_json::Map<String, Value> {
    let mut options = serde_json::Map::new();
    options.insert(
        "max-concurrent-downloads".to_string(),
        Value::String(settings.max_concurrent.to_string()),
    );
    options.insert(
        "max-overall-download-limit".to_string(),
        Value::String(
            settings
                .global_download_limit
                .saturating_mul(1024)
                .to_string(),
        ),
    );
    options.insert(
        "split".to_string(),
        Value::String(settings.split.to_string()),
    );
    options.insert(
        "max-connection-per-server".to_string(),
        Value::String(settings.max_connection_per_server.to_string()),
    );
    options.insert(
        "file-allocation".to_string(),
        Value::String(settings.file_allocation.clone()),
    );
    if !settings.default_dir.is_empty() {
        options.insert(
            "dir".to_string(),
            Value::String(settings.default_dir.clone()),
        );
    }
    options
}

/// Settings fields that require a call to aria2.changeGlobalOption when changed.
pub fn aria2_related_change(old: &AppSettings, new: &AppSettings) -> bool {
    old.default_dir != new.default_dir
        || old.max_concurrent != new.max_concurrent
        || old.global_download_limit != new.global_download_limit
        || old.split != new.split
        || old.max_connection_per_server != new.max_connection_per_server
        || old.file_allocation != new.file_allocation
}

/// Build the "effective" settings from aria2 getGlobalOption output (fallback: saved values).
pub fn effective_from_global_option(
    saved: &AppSettings,
    global: &serde_json::Map<String, Value>,
    actual_listen_port: u16,
) -> AppSettings {
    let read_str = |key: &str| -> Option<&str> { global.get(key).and_then(|value| value.as_str()) };
    let mut effective = saved.clone();
    effective.listen_port = actual_listen_port;
    if let Some(value) = read_str("max-concurrent-downloads").and_then(|s| s.parse::<u32>().ok()) {
        effective.max_concurrent = value;
    }
    if let Some(value) = read_str("max-overall-download-limit").and_then(|s| s.parse::<u64>().ok())
    {
        effective.global_download_limit = value / 1024;
    }
    if let Some(value) = read_str("split").and_then(|s| s.parse::<u32>().ok()) {
        effective.split = value;
    }
    if let Some(value) = read_str("max-connection-per-server").and_then(|s| s.parse::<u32>().ok()) {
        effective.max_connection_per_server = value;
    }
    if let Some(value) = read_str("file-allocation") {
        if valid_file_allocation(value) {
            effective.file_allocation = value.to_string();
        }
    }
    if let Some(value) = read_str("dir") {
        if !value.is_empty() {
            effective.default_dir = value.to_string();
        }
    }
    effective
}

/// Build the effective payload when no aria2 global options are available.
pub fn effective_without_engine(saved: &AppSettings, actual_listen_port: u16) -> AppSettings {
    let mut effective = saved.clone();
    effective.listen_port = actual_listen_port;
    effective
}

/// Convert the settings-relevant subset of aria2 `changeGlobalOption` options into a
/// SettingsPatch (not yet validated against the current settings). Numeric options accept JSON
/// strings (aria2 convention) or JSON integers. `max-overall-download-limit` is bytes/s in
/// aria2 and KiB/s in settings, so it is divided by 1024 (0 stays 0). Returns Ok(None) when no
/// persisted option is present.
pub fn settings_patch_from_rpc_global_options(
    options: &serde_json::Map<String, Value>,
) -> Result<Option<SettingsPatch>, Vec<(&'static str, String)>> {
    fn as_u64(value: &Value) -> Option<u64> {
        match value {
            Value::String(text) => text.trim().parse::<u64>().ok(),
            Value::Number(number) => number.as_u64(),
            _ => None,
        }
    }

    let mut patch = SettingsPatch::default();
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    let mut present = false;

    if let Some(raw) = options.get("max-concurrent-downloads") {
        present = true;
        match as_u64(raw).and_then(|value| i64::try_from(value).ok()) {
            Some(value) => patch.max_concurrent = Some(value),
            None => fields.push(("max_concurrent", "需为 1–5 的整数。".to_string())),
        }
    }
    if let Some(raw) = options.get("max-overall-download-limit") {
        present = true;
        match as_u64(raw) {
            Some(bytes) => {
                let kib = bytes / 1024;
                if let Ok(value) = i64::try_from(kib) {
                    patch.global_download_limit = Some(value);
                } else {
                    fields.push(("global_download_limit", "限速值过大。".to_string()));
                }
            }
            None => fields.push((
                "global_download_limit",
                "需为非负整数（bytes/s）。".to_string(),
            )),
        }
    }
    if let Some(raw) = options.get("split") {
        present = true;
        match as_u64(raw).and_then(|value| i64::try_from(value).ok()) {
            Some(value) => patch.split = Some(value),
            None => fields.push(("split", "每任务连接数需为 1–16 的整数。".to_string())),
        }
    }
    if let Some(raw) = options.get("max-connection-per-server") {
        present = true;
        match as_u64(raw).and_then(|value| i64::try_from(value).ok()) {
            Some(value) => patch.max_connection_per_server = Some(value),
            None => fields.push((
                "max_connection_per_server",
                "每服务器连接数需为 1–16 的整数。".to_string(),
            )),
        }
    }
    if let Some(raw) = options.get("file-allocation") {
        present = true;
        match raw {
            Value::String(value) if valid_file_allocation(value) => {
                patch.file_allocation = Some(value.clone());
            }
            _ => fields.push((
                "file_allocation",
                "仅支持 falloc（预占空间）或 none（边下边占）。".to_string(),
            )),
        }
    }
    if let Some(raw) = options.get("dir") {
        present = true;
        match raw {
            Value::String(dir) if !dir.is_empty() => patch.default_dir = Some(dir.clone()),
            _ => fields.push(("default_dir", "需为字符串。".to_string())),
        }
    }

    if !fields.is_empty() {
        Err(fields)
    } else if present {
        Ok(Some(patch))
    } else {
        Ok(None)
    }
}
