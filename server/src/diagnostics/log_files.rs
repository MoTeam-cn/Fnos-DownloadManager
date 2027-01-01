//! Discovery and bounded tail reading of server/app log files in the data directory.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::clock::format_rfc3339;

use super::limits::{MAX_DISCOVERED_LOG_FILES, MAX_LOG_FILES, MAX_LOG_TAIL_BYTES};

/// A log file currently present in the data directory, as shown by GET /api/diagnostics/info.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogFileInfo {
    /// Relative name, e.g. 'modl.log' or 'logs/aria2.log'.
    pub name: String,
    pub size_bytes: u64,
    pub modified_at: Option<String>,
    /// Bytes the bundle keeps from the end of this file (0 when it is not included).
    pub tail_bytes: u64,
    /// True when this file would be tailed into the next bundle.
    pub included: bool,
}

#[derive(Debug, Clone)]
pub(super) struct LogCandidate {
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) size_bytes: u64,
    pub(super) modified_unix: Option<i64>,
}

/// Top-level *.log / rotated *.log.* files plus logs/*.log under the data directory.
pub(super) fn discover_log_candidates(data_dir: &Path) -> Vec<LogCandidate> {
    let mut found: Vec<LogCandidate> = Vec::new();
    collect_log_dir(data_dir, "", &mut found);
    let nested = data_dir.join("logs");
    let nested_is_dir = fs::symlink_metadata(&nested)
        .map(|meta| meta.file_type().is_dir())
        .unwrap_or(false);
    if nested_is_dir {
        collect_log_dir(&nested, "logs/", &mut found);
    }
    found.sort_by(|a, b| {
        let rank = |name: &str| -> u8 {
            if name == "modl.log" {
                0
            } else if name.starts_with("logs/") {
                2
            } else {
                1
            }
        };
        rank(&a.name)
            .cmp(&rank(&b.name))
            .then_with(|| b.modified_unix.cmp(&a.modified_unix))
            .then_with(|| a.name.cmp(&b.name))
    });
    found.truncate(MAX_DISCOVERED_LOG_FILES);
    found
}

fn collect_log_dir(dir: &Path, prefix: &str, out: &mut Vec<LogCandidate>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if !is_log_file_name(&file_name) {
            continue;
        }
        let path = entry.path();
        // Never follow symlinks out of the data directory.
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let modified_unix = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        out.push(LogCandidate {
            name: format!("{prefix}{file_name}"),
            path,
            size_bytes: meta.len(),
            modified_unix,
        });
    }
}

fn is_log_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".log") || lower.contains(".log.")
}

/// Discover server/app log files and describe how they would be included in a bundle.
pub fn discover_log_files(data_dir: &Path) -> Vec<LogFileInfo> {
    discover_log_candidates(data_dir)
        .into_iter()
        .enumerate()
        .map(|(index, candidate)| {
            let included = index < MAX_LOG_FILES;
            LogFileInfo {
                tail_bytes: if included {
                    candidate.size_bytes.min(MAX_LOG_TAIL_BYTES as u64)
                } else {
                    0
                },
                included,
                name: candidate.name,
                size_bytes: candidate.size_bytes,
                modified_at: candidate.modified_unix.map(format_rfc3339),
            }
        })
        .collect()
}

pub(super) struct TailRead {
    pub(super) text: String,
    pub(super) truncated: bool,
    pub(super) bytes: usize,
}

/// Read at most max_bytes from the end of path; when truncated, drop the partial first line.
pub(super) fn read_tail(path: &Path, max_bytes: usize) -> std::io::Result<TailRead> {
    let limit = max_bytes.max(1) as u64;
    let len = fs::symlink_metadata(path)?.len();
    let start = len.saturating_sub(limit);
    let mut file = File::open(path)?;
    if start > 0 {
        file.seek(SeekFrom::Start(start))?;
    }
    let mut buf = Vec::with_capacity(limit.min(len) as usize);
    file.take(limit).read_to_end(&mut buf)?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    let truncated = start > 0;
    if truncated {
        if let Some(pos) = text.find('\n') {
            text = text[pos + 1..].to_string();
        }
    }
    Ok(TailRead {
        bytes: buf.len(),
        text,
        truncated,
    })
}

/// Make a log file name safe to use as a single archive path component.
pub(super) fn safe_log_entry_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}
