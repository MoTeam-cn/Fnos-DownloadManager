//! Read-only recheck of `task_meta` records against the filesystem.
//!
//! Each retained task_meta row stores the original RPC/API add options (`dir`, `out`). Given
//! an optional task-creation time window, this module resolves each record to its expected
//! path and reports whether that entry still exists on disk. Records whose file is gone are
//! returned as `missingEntries` so the web UI can build a PikPakWeb recovery list. Nothing is
//! written or deleted. Paths outside the live fnOS authorized roots, symlinked paths and
//! malformed records are never treated as "missing": they are reported as `unchecked` with a
//! reason code so a bad or revoked path can never turn into a false failure.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::clock::{format_rfc3339, parse_rfc3339};
use crate::ltx_suffix::strip_ltx_suffix;
use crate::paths;
use crate::tasks::{TaskMeta, CONFIRM_METADATA, CONFIRM_PENDING};

pub const NO_DIR: &str = "no_dir";
pub const NO_FILENAME: &str = "no_filename";
pub const AWAITING_CONFIRMATION: &str = "awaiting_confirmation";
pub const NO_AUTHORIZED_DIR: &str = "no_authorized_dir";
pub const DIR_NOT_AUTHORIZED: &str = "dir_not_authorized";
pub const PATH_UNSAFE: &str = "path_unsafe";
pub const DIR_UNAVAILABLE: &str = "dir_unavailable";
pub const CHECK_FAILED: &str = "check_failed";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MissingEntry {
    pub gid: String,
    pub added_at: String,
    pub source: Option<String>,
    pub dir: String,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UncheckedReason {
    pub code: &'static str,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecheckResult {
    pub checked_at: String,
    pub from: Option<String>,
    pub to: Option<String>,
    pub total: usize,
    pub present: usize,
    pub missing: usize,
    pub unchecked: usize,
    pub missing_entries: Vec<MissingEntry>,
    pub unchecked_reasons: Vec<UncheckedReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeError {
    InvalidFrom,
    InvalidTo,
    Reversed,
}

impl RangeError {
    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidFrom => "开始时间格式无效，请重新选择。",
            Self::InvalidTo => "结束时间格式无效，请重新选择。",
            Self::Reversed => "开始时间不能晚于结束时间。",
        }
    }
}

/// Parse optional inclusive RFC 3339 bounds into unix seconds. Empty strings mean unbounded.
pub fn parse_range(
    from: Option<&str>,
    to: Option<&str>,
) -> Result<(Option<i64>, Option<i64>), RangeError> {
    let from_ts = match from.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => Some(parse_rfc3339(text).ok_or(RangeError::InvalidFrom)?),
        None => None,
    };
    let to_ts = match to.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => Some(parse_rfc3339(text).ok_or(RangeError::InvalidTo)?),
        None => None,
    };
    if let (Some(start), Some(end)) = (from_ts, to_ts) {
        if start > end {
            return Err(RangeError::Reversed);
        }
    }
    Ok((from_ts, to_ts))
}

/// `out` must be a single plain path segment: no separators, no traversal, no control chars.
fn safe_out_name(out: &str) -> bool {
    if out.is_empty() || out == "." || out == ".." {
        return false;
    }
    !out.chars()
        .any(|ch| ch == '/' || ch == '\\' || ch.is_control())
}

fn canonical_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .filter(|root| root.is_dir())
        .collect()
}

/// Canonicalize an existing task directory after a symlink-aware check. `Ok(None)` means the
/// directory is absent; `Err(code)` means it cannot be judged safely (never counted missing).
fn real_dir(dir: &Path, real_roots: &[PathBuf]) -> Result<Option<PathBuf>, &'static str> {
    match std::fs::symlink_metadata(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(CHECK_FAILED),
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(PATH_UNSAFE);
            }
        }
    }
    let real = std::fs::canonicalize(dir).map_err(|_| CHECK_FAILED)?;
    if !real_roots.iter().any(|root| real.starts_with(root)) {
        return Err(PATH_UNSAFE);
    }
    Ok(Some(real))
}

/// Check one expected path: `Ok(true)` present, `Ok(false)` absent, `Err(code)` unchecked.
fn entry_exists(
    path: &Path,
    real_dir: &Path,
    real_roots: &[PathBuf],
) -> Result<bool, &'static str> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(CHECK_FAILED),
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(PATH_UNSAFE);
            }
        }
    }
    let real = std::fs::canonicalize(path).map_err(|_| CHECK_FAILED)?;
    if !real.starts_with(real_dir) || !real_roots.iter().any(|root| real.starts_with(root)) {
        return Err(PATH_UNSAFE);
    }
    Ok(true)
}

fn options_field<'a>(options: &'a Value, key: &str) -> Option<&'a str> {
    options
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// Run the read-only recheck. `from`/`to` are inclusive unix-second bounds for `added_at`.
pub fn run_recheck(
    records: &[TaskMeta],
    roots: &[PathBuf],
    from: Option<i64>,
    to: Option<i64>,
    checked_at: &str,
) -> RecheckResult {
    let clean_roots = paths::clean_roots(roots);
    let real_roots = canonical_roots(&clean_roots);
    let mut total = 0usize;
    let mut present = 0usize;
    let mut missing = 0usize;
    let mut unchecked = 0usize;
    let mut missing_entries: Vec<MissingEntry> = Vec::new();
    let mut reasons: BTreeMap<&'static str, usize> = BTreeMap::new();

    for record in records {
        // Hidden metadata-only GIDs are internal magnet helpers, not user tasks.
        if record.confirm_state.as_deref() == Some(CONFIRM_METADATA) {
            continue;
        }
        if from.is_some() || to.is_some() {
            let Some(added) = parse_rfc3339(&record.added_at) else {
                continue;
            };
            if from.is_some_and(|start| added < start) || to.is_some_and(|end| added > end) {
                continue;
            }
        }
        total += 1;

        let mut skip = |code: &'static str| {
            unchecked += 1;
            *reasons.entry(code).or_insert(0) += 1;
        };
        if record.confirm_state.as_deref() == Some(CONFIRM_PENDING) {
            skip(AWAITING_CONFIRMATION);
            continue;
        }
        if clean_roots.is_empty() {
            skip(NO_AUTHORIZED_DIR);
            continue;
        }
        let options: Value = record
            .options_json
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or(Value::Null);
        let Some(dir_raw) = options_field(&options, "dir") else {
            skip(NO_DIR);
            continue;
        };
        let Some(out) = options_field(&options, "out") else {
            skip(NO_FILENAME);
            continue;
        };
        if !safe_out_name(out) {
            skip(PATH_UNSAFE);
            continue;
        }
        let Some(clean_dir) = paths::clean_absolute(dir_raw) else {
            skip(PATH_UNSAFE);
            continue;
        };
        if !clean_roots.iter().any(|root| clean_dir.starts_with(root)) {
            skip(DIR_NOT_AUTHORIZED);
            continue;
        }
        let joined = clean_dir.join(out);
        let Some(clean_path) = paths::clean_absolute(&joined.to_string_lossy()) else {
            skip(PATH_UNSAFE);
            continue;
        };
        if clean_path == clean_dir || !clean_path.starts_with(&clean_dir) {
            skip(PATH_UNSAFE);
            continue;
        }
        if real_roots.is_empty() {
            skip(DIR_UNAVAILABLE);
            continue;
        }
        let entry = |name: &str| MissingEntry {
            gid: record.gid.clone(),
            added_at: record.added_at.clone(),
            source: record.source.clone(),
            dir: paths::display_path(&clean_dir),
            name: name.to_string(),
            path: paths::display_path(&clean_path),
        };
        // A task named with trailing LTX noise may have been saved under the cleaned video name
        // (PikPakWeb strips it before sending, and recovered files land without LTX).
        let alt_path = strip_ltx_suffix(out).and_then(|alt| {
            if !safe_out_name(&alt) {
                return None;
            }
            let joined = clean_dir.join(&alt);
            let path = paths::clean_absolute(&joined.to_string_lossy())?;
            (path != clean_dir && path.starts_with(&clean_dir)).then_some(path)
        });
        match real_dir(&clean_dir, &real_roots) {
            Ok(None) => {
                missing += 1;
                missing_entries.push(entry(out));
                continue;
            }
            Err(code) => {
                skip(code);
                continue;
            }
            Ok(Some(real_dir)) => match entry_exists(&clean_path, &real_dir, &real_roots) {
                Ok(true) => present += 1,
                Ok(false) => {
                    let alt = alt_path
                        .as_deref()
                        .map(|path| entry_exists(path, &real_dir, &real_roots));
                    match alt {
                        Some(Ok(true)) => present += 1,
                        Some(Err(code)) => skip(code),
                        _ => {
                            missing += 1;
                            missing_entries.push(entry(out));
                        }
                    }
                }
                Err(code) => skip(code),
            },
        }
    }

    missing_entries.sort_by(|left, right| {
        left.added_at
            .cmp(&right.added_at)
            .then_with(|| left.gid.cmp(&right.gid))
    });
    let mut unchecked_reasons: Vec<UncheckedReason> = reasons
        .into_iter()
        .map(|(code, count)| UncheckedReason { code, count })
        .collect();
    unchecked_reasons.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.code.cmp(right.code))
    });

    RecheckResult {
        checked_at: checked_at.to_string(),
        from: from.map(format_rfc3339),
        to: to.map(format_rfc3339),
        total,
        present,
        missing,
        unchecked,
        missing_entries,
        unchecked_reasons,
    }
}

#[cfg(test)]
mod tests;
