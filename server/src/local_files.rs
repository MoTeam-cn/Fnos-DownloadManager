//! Read-only recursive scan of local files under an authorized directory.
//!
//! The web UI uses this to export a list of files that actually exist on the NAS, which the
//! user can paste into PikPakWeb to compare against cloud-drive files. Nothing is modified;
//! paths outside the live fnOS authorized roots and symlinks are never followed.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::paths;

pub const MAX_FILES: usize = 20_000;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalFileEntry {
    pub name: String,
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalFilesSkipped {
    pub hidden: u32,
    pub system: u32,
    pub symlink: u32,
    pub unreadable: u32,
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalFilesResult {
    pub checked_at: String,
    pub root: String,
    pub files: Vec<LocalFileEntry>,
    pub total: usize,
    pub truncated: bool,
    pub skipped: LocalFilesSkipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanError {
    Invalid,
    NotAuthorized,
    NotFound,
    NotDir,
    Unsafe,
    Unavailable,
}

fn is_system_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "thumbs.db" || lower == "desktop.ini" || lower.ends_with(".aria2")
}

/// Scan `dir_raw` recursively. `dir_raw` must be an absolute path inside one of `authorized`,
/// and the directory itself must not be a symlink. Symlinked entries are skipped, never followed.
pub fn scan_local_files(
    dir_raw: &str,
    authorized: &[PathBuf],
    checked_at: &str,
) -> Result<LocalFilesResult, ScanError> {
    let clean = paths::clean_absolute(dir_raw).ok_or(ScanError::Invalid)?;
    let roots = paths::clean_roots(authorized);
    if roots.is_empty() || !roots.iter().any(|root| clean.starts_with(root)) {
        return Err(ScanError::NotAuthorized);
    }
    match std::fs::symlink_metadata(&clean) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ScanError::NotFound)
        }
        Err(_) => return Err(ScanError::Unavailable),
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(ScanError::Unsafe);
            }
            if !meta.is_dir() {
                return Err(ScanError::NotDir);
            }
        }
    }
    let real_dir = std::fs::canonicalize(&clean).map_err(|_| ScanError::Unavailable)?;
    let real_roots: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .filter(|root| root.is_dir())
        .collect();
    if real_roots.is_empty() || !real_roots.iter().any(|root| real_dir.starts_with(root)) {
        return Err(ScanError::Unsafe);
    }

    let mut files: Vec<LocalFileEntry> = Vec::new();
    let mut skipped = LocalFilesSkipped::default();
    let mut truncated = false;
    let mut stack: Vec<(PathBuf, usize)> = vec![(clean.clone(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) if depth == 0 => return Err(ScanError::Unavailable),
            Err(_) => {
                skipped.unreadable += 1;
                continue;
            }
        };
        for entry in entries {
            let Ok(entry) = entry else {
                skipped.unreadable += 1;
                continue;
            };
            let name_os = entry.file_name();
            let Some(name) = name_os.to_str() else {
                skipped.unreadable += 1;
                continue;
            };
            if name.starts_with('.') {
                skipped.hidden += 1;
                continue;
            }
            if is_system_file(name) {
                skipped.system += 1;
                continue;
            }
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(_) => {
                    skipped.unreadable += 1;
                    continue;
                }
            };
            if file_type.is_symlink() {
                skipped.symlink += 1;
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() {
                if depth >= MAX_DEPTH {
                    skipped.depth += 1;
                } else {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if !file_type.is_file() {
                skipped.unreadable += 1;
                continue;
            }
            if files.len() >= MAX_FILES {
                truncated = true;
                break;
            }
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            files.push(LocalFileEntry {
                name: name.to_string(),
                path: paths::display_path(&path),
                size,
            });
        }
        if truncated {
            break;
        }
    }

    files.sort_by(|left, right| left.path.cmp(&right.path));
    let total = files.len();
    Ok(LocalFilesResult {
        checked_at: checked_at.to_string(),
        root: paths::display_path(&clean),
        files,
        total,
        truncated,
        skipped,
    })
}

#[cfg(test)]
mod tests;
