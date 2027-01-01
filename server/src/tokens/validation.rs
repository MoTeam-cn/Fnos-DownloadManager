//! Validation for token creation and PATCH fields.

use std::path::PathBuf;

use crate::clock::{format_rfc3339, parse_rfc3339};
use crate::paths;

use super::constants::{ALL_SCOPES, TOKEN_NAME_MAX_CHARS};
use super::model::ValidatedTokenInput;

pub fn validate_name(raw: &str, fields: &mut Vec<(&'static str, String)>) -> Option<String> {
    let name = raw.trim();
    if name.is_empty() {
        fields.push(("name", "请输入凭据名称。".to_string()));
        return None;
    }
    if name.chars().count() > TOKEN_NAME_MAX_CHARS {
        fields.push(("name", "名称不能超过 40 个字符。".to_string()));
        return None;
    }
    Some(name.to_string())
}

pub fn validate_scopes(
    raw: &[String],
    fields: &mut Vec<(&'static str, String)>,
) -> Option<Vec<String>> {
    let mut invalid: Option<String> = None;
    for scope in raw {
        if !ALL_SCOPES.contains(&scope.as_str()) {
            invalid = Some(scope.clone());
            break;
        }
    }
    if let Some(scope) = invalid {
        fields.push((
            "scopes",
            format!("权限范围无效：{scope}。可选值为 read / add / control / manage。"),
        ));
        return None;
    }
    let scopes: Vec<String> = ALL_SCOPES
        .iter()
        .filter(|scope| raw.iter().any(|item| item == **scope))
        .map(|scope| scope.to_string())
        .collect();
    if scopes.is_empty() {
        fields.push(("scopes", "至少选择一个权限范围。".to_string()));
        return None;
    }
    Some(scopes)
}

pub fn validate_allowed_dirs(
    raw: &[String],
    authorized: &[PathBuf],
    fields: &mut Vec<(&'static str, String)>,
) -> Option<Vec<String>> {
    if raw.is_empty() {
        fields.push(("allowed_dirs", "至少选择一个允许的目录。".to_string()));
        return None;
    }
    if authorized.is_empty() {
        fields.push((
            "allowed_dirs",
            "当前没有 fnOS 授权目录，请先在飞牛应用设置中授权目录。".to_string(),
        ));
        return None;
    }
    let mut dirs: Vec<String> = Vec::new();
    for raw_dir in raw {
        match paths::resolve_dir_in_roots(raw_dir, authorized, false) {
            Ok(cleaned) => {
                let text = paths::display_path(&cleaned);
                if !dirs.contains(&text) {
                    dirs.push(text);
                }
            }
            Err(_) => {
                fields.push((
                    "allowed_dirs",
                    format!("允许目录必须是 fnOS 已授权目录或其子目录：{raw_dir}。"),
                ));
                return None;
            }
        }
    }
    Some(dirs)
}

pub fn validate_expires_at(
    raw: Option<&str>,
    now: i64,
    fields: &mut Vec<(&'static str, String)>,
) -> Option<Option<String>> {
    let Some(text) = raw else {
        return Some(None);
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(None);
    }
    match parse_rfc3339(trimmed) {
        Some(ts) if ts > now => Some(Some(format_rfc3339(ts))),
        _ => {
            fields.push(("expires_at", "有效期必须晚于当前时间。".to_string()));
            None
        }
    }
}

pub fn validate_token_create(
    name: &str,
    scopes: &[String],
    allowed_dirs: &[String],
    expires_at: Option<&str>,
    authorized: &[PathBuf],
    now: i64,
) -> Result<ValidatedTokenInput, Vec<(&'static str, String)>> {
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    let name = validate_name(name, &mut fields);
    let scopes = validate_scopes(scopes, &mut fields);
    let allowed_dirs = validate_allowed_dirs(allowed_dirs, authorized, &mut fields);
    let expires_at = validate_expires_at(expires_at, now, &mut fields);
    match (name, scopes, allowed_dirs, expires_at) {
        (Some(name), Some(scopes), Some(allowed_dirs), Some(expires_at)) if fields.is_empty() => {
            Ok(ValidatedTokenInput {
                name,
                scopes,
                allowed_dirs,
                expires_at,
            })
        }
        _ => Err(fields),
    }
}
