//! Parsing and normalization of aria2 task payloads into the strict web Task contract.

use serde_json::Value;

use super::model::{Task, TaskFile, TaskMeta, CONFIRM_PENDING};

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

pub(super) fn followed_gids(raw: &Value) -> Vec<String> {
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
