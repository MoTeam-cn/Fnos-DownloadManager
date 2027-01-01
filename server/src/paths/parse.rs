//! Splitting and validating configured or gateway-provided authorized directory lists.

use std::path::PathBuf;

use super::clean::clean_absolute;

/// Split a raw path list. On Windows a drive-letter colon (`E:/x`) is kept; if `;` is present
/// on Windows the list is treated as semicolon-separated (native `std::env::split_paths` style).
pub fn split_path_list(raw: &str) -> Vec<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Vec::new();
    }
    if cfg!(windows) && raw.contains(';') {
        return raw.split(';').map(|part| part.to_string()).collect();
    }
    let chars: Vec<char> = raw.chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == ':' {
            let next_is_separator = matches!(chars.get(index + 1), Some('/') | Some('\\'));
            let current_trim = current.trim();
            let is_windows_drive_colon = cfg!(windows)
                && next_is_separator
                && current_trim.chars().count() == 1
                && current_trim
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_alphabetic())
                    .unwrap_or(false);
            if is_windows_drive_colon {
                current.push(ch);
            } else {
                parts.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
        index += 1;
    }
    parts.push(current);
    parts
}

/// Parse `TRIM_DATA_ACCESSIBLE_PATHS` into cleaned absolute roots (deduplicated).
pub fn parse_authorized_paths(raw: &str) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for part in split_path_list(raw) {
        let text = part.trim().trim_matches('"').trim();
        if text.is_empty() {
            continue;
        }
        let Some(cleaned) = clean_absolute(text) else {
            tracing::warn!(
                "ignoring non-absolute or invalid TRIM_DATA_ACCESSIBLE_PATHS entry: {text:?}"
            );
            continue;
        };
        if !roots.contains(&cleaned) {
            roots.push(cleaned);
        }
    }
    roots
}

/// Validate and deduplicate authoritative roots (e.g. returned by the fnOS gateway).
///
/// Unlike [`parse_authorized_paths`] the entries are NOT trimmed: fnOS shared-folder names may
/// legitimately contain leading/trailing, repeated or full-width spaces and the allow-list must
/// match the gateway's exact path. Any invalid entry rejects the whole list instead of silently
/// dropping a root (which could widen access).
pub fn validate_authorized_roots(raw: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut roots: Vec<PathBuf> = Vec::with_capacity(raw.len());
    for path in raw {
        let text = path
            .to_str()
            .ok_or_else(|| format!("授权目录不是有效的 UTF-8 路径：{}", path.to_string_lossy()))?;
        let cleaned = clean_absolute(text).ok_or_else(|| format!("授权目录无效：{text:?}"))?;
        if !roots.contains(&cleaned) {
            roots.push(cleaned);
        }
    }
    Ok(roots)
}
