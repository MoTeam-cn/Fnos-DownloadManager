//! Read-only file existence context for completed tasks.
//!
//! Given a task from aria2 and the current fnOS authorized roots, check on disk whether the
//! task's files still exist. The check is strictly read-only and never follows symlinks: a
//! symlinked target, a path with `..`, or a path outside the task dir / authorized roots
//! makes the whole context `unavailable` so no unsafe target is ever handed to the host.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;
use crate::tasks::Task;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileContextStatus {
    Available,
    Partial,
    Missing,
    Unavailable,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileContextReason {
    TaskNotComplete,
    NoFiles,
    NoAuthorizedDir,
    PathUnauthorized,
    PathUnsafe,
    DirUnavailable,
    CheckFailed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileContextFile {
    pub index: i64,
    pub name: String,
    pub path: String,
    pub exists: bool,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskFileContext {
    pub gid: String,
    pub status: FileContextStatus,
    pub reason: Option<FileContextReason>,
    pub task_status: String,
    /// The task directory as reported by aria2 (the task's own path, never a scanned sibling).
    pub dir: String,
    pub dir_exists: bool,
    pub files: Vec<FileContextFile>,
    pub existing_files: Vec<String>,
    pub missing_files: Vec<String>,
    /// Only set for single-file tasks whose file exists.
    pub open_file_path: Option<String>,
    /// Single existing file, else the existing task directory.
    pub file_manager_path: Option<String>,
    pub detail_paths: Vec<String>,
    pub checked_at: String,
}

impl TaskFileContext {
    fn unavailable(task: &Task, reason: FileContextReason, checked_at: &str) -> Self {
        Self {
            gid: task.gid.clone(),
            status: FileContextStatus::Unavailable,
            reason: Some(reason),
            task_status: task.status.clone(),
            dir: task.dir.clone(),
            dir_exists: false,
            files: Vec::new(),
            existing_files: Vec::new(),
            missing_files: Vec::new(),
            open_file_path: None,
            file_manager_path: None,
            detail_paths: Vec::new(),
            checked_at: checked_at.to_string(),
        }
    }
}

/// Inspect a task's files without modifying anything. `authorized_roots` is the live fnOS
/// allow-list; `checked_at` is an RFC3339 timestamp supplied by the caller's clock.
pub fn build_file_context(
    task: &Task,
    authorized_roots: &[PathBuf],
    checked_at: &str,
) -> TaskFileContext {
    if task.status != "complete" {
        return TaskFileContext::unavailable(task, FileContextReason::TaskNotComplete, checked_at);
    }
    if task.files.is_empty() {
        return TaskFileContext::unavailable(task, FileContextReason::NoFiles, checked_at);
    }

    let roots = paths::clean_roots(authorized_roots);
    if roots.is_empty() {
        return TaskFileContext::unavailable(task, FileContextReason::NoAuthorizedDir, checked_at);
    }
    let Some(dir) = paths::clean_absolute(&task.dir) else {
        return TaskFileContext::unavailable(task, FileContextReason::PathUnsafe, checked_at);
    };
    if !roots.iter().any(|root| dir.starts_with(root)) {
        return TaskFileContext::unavailable(task, FileContextReason::PathUnauthorized, checked_at);
    }
    let real_roots: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .filter(|root| root.is_dir())
        .collect();
    if real_roots.is_empty() {
        return TaskFileContext::unavailable(task, FileContextReason::DirUnavailable, checked_at);
    }

    // Validate every file path lexically before touching the filesystem: any traversal or
    // escape rejects the whole context without echoing a single target.
    let mut targets: Vec<(usize, PathBuf)> = Vec::with_capacity(task.files.len());
    for (position, file) in task.files.iter().enumerate() {
        let Some(cleaned) = paths::clean_absolute(&file.path) else {
            return TaskFileContext::unavailable(task, FileContextReason::PathUnsafe, checked_at);
        };
        if cleaned == dir
            || !cleaned.starts_with(&dir)
            || !roots.iter().any(|root| cleaned.starts_with(root))
        {
            return TaskFileContext::unavailable(task, FileContextReason::PathUnsafe, checked_at);
        }
        targets.push((position, cleaned));
    }

    // Inspect the task dir itself (symlink-aware).
    let mut real_dir: Option<PathBuf> = None;
    let mut dir_exists = false;
    match std::fs::symlink_metadata(&dir) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return TaskFileContext::unavailable(
                    task,
                    FileContextReason::PathUnsafe,
                    checked_at,
                );
            }
            let Ok(canonical_dir) = std::fs::canonicalize(&dir) else {
                return TaskFileContext::unavailable(
                    task,
                    FileContextReason::DirUnavailable,
                    checked_at,
                );
            };
            if !real_roots
                .iter()
                .any(|root| canonical_dir.starts_with(root))
            {
                return TaskFileContext::unavailable(
                    task,
                    FileContextReason::PathUnauthorized,
                    checked_at,
                );
            }
            dir_exists = true;
            real_dir = Some(canonical_dir);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => {
            return TaskFileContext::unavailable(
                task,
                FileContextReason::DirUnavailable,
                checked_at,
            )
        }
    }

    let mut files: Vec<FileContextFile> = Vec::with_capacity(targets.len());
    let mut existing_files: Vec<String> = Vec::new();
    let mut missing_files: Vec<String> = Vec::new();
    for (position, cleaned) in targets {
        let file = &task.files[position];
        let path_text = paths::display_path(&cleaned);
        let name = if file.name.is_empty() {
            crate::tasks::base_name(&file.path)
        } else {
            file.name.clone()
        };
        let mut exists = false;
        let mut size_bytes = None;
        match std::fs::symlink_metadata(&cleaned) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                return TaskFileContext::unavailable(
                    task,
                    FileContextReason::CheckFailed,
                    checked_at,
                )
            }
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return TaskFileContext::unavailable(
                        task,
                        FileContextReason::PathUnsafe,
                        checked_at,
                    );
                }
                if metadata.is_file() {
                    let Ok(real) = std::fs::canonicalize(&cleaned) else {
                        return TaskFileContext::unavailable(
                            task,
                            FileContextReason::CheckFailed,
                            checked_at,
                        );
                    };
                    let inside_root = real_roots.iter().any(|root| real.starts_with(root));
                    let inside_dir = real_dir
                        .as_ref()
                        .map(|canonical_dir| real.starts_with(canonical_dir))
                        .unwrap_or(false);
                    if !inside_root || !inside_dir {
                        return TaskFileContext::unavailable(
                            task,
                            FileContextReason::PathUnsafe,
                            checked_at,
                        );
                    }
                    exists = true;
                    size_bytes = Some(metadata.len());
                }
                // A directory or other non-regular entry at a file path is not the task file.
            }
        }
        if exists {
            existing_files.push(path_text.clone());
        } else {
            missing_files.push(path_text.clone());
        }
        files.push(FileContextFile {
            index: file.index,
            name,
            path: path_text,
            exists,
            size_bytes,
        });
    }

    let status = if missing_files.is_empty() {
        FileContextStatus::Available
    } else if existing_files.is_empty() {
        FileContextStatus::Missing
    } else {
        FileContextStatus::Partial
    };
    let single_exists = files.len() == 1 && files[0].exists;
    let dir_text = paths::display_path(&dir);
    let open_file_path = if single_exists {
        Some(files[0].path.clone())
    } else {
        None
    };
    // A single existing file is highlighted in the file manager; otherwise open the task dir
    // (even when files are missing, so the user can look at the folder).
    let file_manager_path = if single_exists {
        open_file_path.clone()
    } else if dir_exists {
        Some(dir_text.clone())
    } else {
        None
    };
    let detail_paths = if single_exists {
        vec![files[0].path.clone()]
    } else if dir_exists {
        vec![dir_text]
    } else {
        Vec::new()
    };

    TaskFileContext {
        gid: task.gid.clone(),
        status,
        reason: None,
        task_status: task.status.clone(),
        dir: task.dir.clone(),
        dir_exists,
        files,
        existing_files,
        missing_files,
        open_file_path,
        file_manager_path,
        detail_paths,
        checked_at: checked_at.to_string(),
    }
}

#[cfg(test)]
mod tests;
