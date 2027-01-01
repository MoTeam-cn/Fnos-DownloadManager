//! PATCH validation for settings updates and allow-list Origin normalization.

use std::path::PathBuf;

use crate::paths;

use super::constants::{
    LISTEN_PORT_MAX, LISTEN_PORT_MIN, MAX_CONCURRENT_MAX, MAX_CONCURRENT_MIN, MAX_CONN_MAX,
    MAX_CONN_MIN, SPLIT_MAX, SPLIT_MIN,
};
use super::model::{AppSettings, SettingsPatch};
use super::sanitize::valid_file_allocation;

/// Normalize an Origin string for the settings allow-list; `None` = invalid.
pub fn normalize_origin(raw: &str) -> Option<String> {
    let origin = raw.trim().trim_end_matches('/').to_ascii_lowercase();
    if origin.is_empty() {
        return None;
    }
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))?;
    if rest.is_empty()
        || rest
            .chars()
            .any(|c| c.is_whitespace() || c == '/' || c == '?' || c == '#' || c == '@')
    {
        return None;
    }
    Some(origin)
}

/// Apply a PATCH to the current settings, validating every supplied field.
/// Returns field errors (for 422 validation_error) without mutating `current`.
pub fn apply_patch(
    current: &AppSettings,
    patch: &SettingsPatch,
    authorized: &[PathBuf],
) -> Result<AppSettings, Vec<(&'static str, String)>> {
    let mut next = current.clone();
    let mut fields: Vec<(&'static str, String)> = Vec::new();

    if let Some(value) = patch.max_concurrent {
        if !(MAX_CONCURRENT_MIN..=MAX_CONCURRENT_MAX).contains(&value) {
            fields.push(("max_concurrent", "并发下载数需为 1–5 的整数。".to_string()));
        } else {
            next.max_concurrent = value as u32;
        }
    }
    if let Some(value) = patch.global_download_limit {
        if value < 0 {
            fields.push((
                "global_download_limit",
                "全局限速不能为负数（KiB/s，0 = 不限）。".to_string(),
            ));
        } else {
            next.global_download_limit = value as u64;
        }
    }
    if let Some(value) = patch.split {
        if !(SPLIT_MIN..=SPLIT_MAX).contains(&value) {
            fields.push(("split", "每任务连接数需为 1–16 的整数。".to_string()));
        } else {
            next.split = value as u32;
        }
    }
    if let Some(value) = patch.max_connection_per_server {
        if !(MAX_CONN_MIN..=MAX_CONN_MAX).contains(&value) {
            fields.push((
                "max_connection_per_server",
                "每服务器连接数需为 1–16 的整数。".to_string(),
            ));
        } else {
            next.max_connection_per_server = value as u32;
        }
    }
    if let Some(value) = &patch.file_allocation {
        if valid_file_allocation(value) {
            next.file_allocation = value.clone();
        } else {
            fields.push((
                "file_allocation",
                "文件预分配方式仅支持 falloc（预占空间）或 none（边下边占）。".to_string(),
            ));
        }
    }
    if let Some(value) = patch.listen_port {
        if !(LISTEN_PORT_MIN..=LISTEN_PORT_MAX).contains(&value) {
            fields.push(("listen_port", "监听端口需在 1024–65535 之间。".to_string()));
        } else {
            next.listen_port = value as u16;
        }
    }
    if let Some(dir) = &patch.default_dir {
        if authorized.is_empty() {
            if !dir.trim().is_empty() {
                fields.push((
                    "default_dir",
                    "当前没有 fnOS 授权目录，default_dir 只能为空。".to_string(),
                ));
            } else {
                next.default_dir = String::new();
            }
        } else {
            match paths::resolve_dir_in_roots(dir, authorized, false) {
                Ok(cleaned) => next.default_dir = paths::display_path(&cleaned),
                Err(error) => fields.push(("default_dir", error.message())),
            }
        }
    }
    if let Some(origins) = &patch.allowed_origins {
        let mut normalized: Vec<String> = Vec::new();
        let mut invalid: Option<String> = None;
        for raw in origins {
            match normalize_origin(raw) {
                Some(origin) => {
                    if !normalized.iter().any(|existing| existing == &origin) {
                        normalized.push(origin);
                    }
                }
                None => {
                    invalid = Some(format!(
                        "来源格式不正确：{raw}。请填写完整的 http(s)://主机[:端口]。"
                    ));
                    break;
                }
            }
        }
        if let Some(message) = invalid {
            fields.push(("allowed_origins", message));
        } else {
            next.allowed_origins = normalized;
        }
    }

    if fields.is_empty() {
        Ok(next)
    } else {
        Err(fields)
    }
}
