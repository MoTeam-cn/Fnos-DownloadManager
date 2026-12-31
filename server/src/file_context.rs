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
mod tests {
    use super::*;
    use crate::tasks::TaskFile;

    fn task(dir: &str, status: &str, files: &[(&str, &str)]) -> Task {
        Task {
            gid: "g1".to_string(),
            name: "demo".to_string(),
            kind: "http".to_string(),
            status: status.to_string(),
            total_bytes: 10,
            completed_bytes: 10,
            download_speed: 0,
            upload_speed: 0,
            eta_seconds: None,
            connections: 0,
            dir: dir.to_string(),
            error_code: None,
            error: None,
            files_count: files.len() as u64,
            files: files
                .iter()
                .enumerate()
                .map(|(index, (name, path))| TaskFile {
                    index: index as i64 + 1,
                    path: path.to_string(),
                    name: name.to_string(),
                    length: 10,
                    completed_length: 10,
                    selected: None,
                })
                .collect(),
            queue_position: None,
            added_at: None,
            completed_at: None,
            uris: Vec::new(),
            meta_pending: None,
            awaiting_confirmation: None,
            metadata_gid: None,
        }
    }

    fn text(path: &Path) -> String {
        paths::display_path(path)
    }

    fn write(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, b"data").unwrap();
    }

    #[test]
    fn single_existing_file_exposes_open_targets() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        let file = root.join("movie.mkv");
        write(&file);
        let t = task(&text(&root), "complete", &[("movie.mkv", &text(&file))]);
        let ctx = build_file_context(&t, std::slice::from_ref(&root), "now");
        assert_eq!(ctx.status, FileContextStatus::Available);
        assert_eq!(ctx.reason, None);
        assert!(ctx.dir_exists);
        assert_eq!(ctx.existing_files, vec![text(&file)]);
        assert!(ctx.missing_files.is_empty());
        assert_eq!(ctx.open_file_path.as_deref(), Some(text(&file).as_str()));
        assert_eq!(ctx.file_manager_path.as_deref(), Some(text(&file).as_str()));
        assert_eq!(ctx.detail_paths, vec![text(&file)]);
        assert_eq!(ctx.files[0].size_bytes, Some(4));
        // camelCase wire shape for the web contract.
        let json = serde_json::to_value(&ctx).unwrap();
        assert_eq!(json["existingFiles"][0], text(&file));
        assert_eq!(json["openFilePath"], text(&file));
        assert_eq!(json["taskStatus"], "complete");
        assert_eq!(json["dirExists"], true);
        assert!(json.get("checkedAt").is_some());
    }

    #[test]
    fn partial_and_missing_file_states() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        let a = root.join("a.bin");
        let b = root.join("b.bin");
        write(&a);
        write(&b);
        let t = task(
            &text(&root),
            "complete",
            &[("a.bin", &text(&a)), ("b.bin", &text(&b))],
        );
        let roots = std::slice::from_ref(&root);
        let available = build_file_context(&t, roots, "now");
        assert_eq!(available.status, FileContextStatus::Available);
        assert_eq!(
            available.open_file_path, None,
            "multi-file tasks have no single file to open"
        );
        assert_eq!(
            available.file_manager_path.as_deref(),
            Some(text(&root).as_str())
        );
        assert_eq!(available.detail_paths, vec![text(&root)]);

        std::fs::remove_file(&b).unwrap();
        let partial = build_file_context(&t, roots, "now");
        assert_eq!(partial.status, FileContextStatus::Partial);
        assert_eq!(partial.existing_files, vec![text(&a)]);
        assert_eq!(partial.missing_files, vec![text(&b)]);
        assert_eq!(partial.open_file_path, None);
        assert_eq!(
            partial.file_manager_path.as_deref(),
            Some(text(&root).as_str())
        );
        let flags: Vec<bool> = partial.files.iter().map(|f| f.exists).collect();
        assert_eq!(flags, vec![true, false]);

        std::fs::remove_file(&a).unwrap();
        let missing = build_file_context(&t, roots, "now");
        assert_eq!(missing.status, FileContextStatus::Missing);
        // The folder itself still exists, so it remains a safe file-manager target.
        assert!(missing.dir_exists);
        assert!(missing.existing_files.is_empty());
        assert_eq!(missing.missing_files.len(), 2);
        assert_eq!(
            missing.file_manager_path.as_deref(),
            Some(text(&root).as_str())
        );
        assert_eq!(missing.detail_paths, vec![text(&root)]);
    }

    #[test]
    fn deleted_task_dir_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        std::fs::create_dir_all(&root).unwrap();
        let task_dir = root.join("task");
        let file = task_dir.join("gone.mkv");
        let t = task(&text(&task_dir), "complete", &[("gone.mkv", &text(&file))]);
        let ctx = build_file_context(&t, std::slice::from_ref(&root), "now");
        assert_eq!(ctx.status, FileContextStatus::Missing);
        assert!(!ctx.dir_exists);
        assert_eq!(ctx.missing_files, vec![text(&file)]);
        assert_eq!(ctx.open_file_path, None);
        assert_eq!(ctx.file_manager_path, None);
        assert!(ctx.detail_paths.is_empty());
    }

    #[test]
    fn traversal_outside_root_and_outside_task_dir_are_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        let other = dir.path().join("Downloads-evil");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let outside = other.join("secret.bin");
        write(&outside);
        let roots = std::slice::from_ref(&root);

        // Sibling prefix (Downloads-evil) is not inside the authorized root.
        let t = task(&text(&root), "complete", &[("secret.bin", &text(&outside))]);
        let ctx = build_file_context(&t, roots, "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::PathUnsafe));
        assert!(ctx.files.is_empty());
        assert!(ctx.existing_files.is_empty());
        assert_eq!(ctx.open_file_path, None);
        assert_eq!(ctx.file_manager_path, None);

        // A `..` component is rejected even if it would resolve inside the root.
        let traversal = format!("{}/../Downloads/movie.mkv", text(&root));
        let t = task(&text(&root), "complete", &[("movie.mkv", &traversal)]);
        let ctx = build_file_context(&t, roots, "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::PathUnsafe));
        assert!(ctx.files.is_empty());

        // A file inside the authorized root but outside the task's own directory is unsafe.
        let sibling = root.join("sibling.bin");
        write(&sibling);
        let task_dir = root.join("task");
        std::fs::create_dir_all(&task_dir).unwrap();
        let t = task(
            &text(&task_dir),
            "complete",
            &[("sibling.bin", &text(&sibling))],
        );
        let ctx = build_file_context(&t, roots, "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::PathUnsafe));
        assert!(ctx.files.is_empty());
    }

    #[test]
    fn revoked_root_hides_every_target() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        let remount = dir.path().join("Other");
        let file = root.join("movie.mkv");
        write(&file);
        std::fs::create_dir_all(&remount).unwrap();
        let t = task(&text(&root), "complete", &[("movie.mkv", &text(&file))]);
        let ctx = build_file_context(&t, &[remount], "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::PathUnauthorized));
        assert!(ctx.files.is_empty());
        assert!(ctx.existing_files.is_empty());
        assert_eq!(ctx.open_file_path, None);
        assert_eq!(ctx.file_manager_path, None);
        assert!(ctx.detail_paths.is_empty());
    }

    #[test]
    fn non_complete_and_fileless_tasks_are_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        std::fs::create_dir_all(&root).unwrap();
        let roots = std::slice::from_ref(&root);
        let active = task(&text(&root), "active", &[]);
        let ctx = build_file_context(&active, roots, "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::TaskNotComplete));
        let empty = task(&text(&root), "complete", &[]);
        let ctx = build_file_context(&empty, roots, "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::NoFiles));
        let ctx = build_file_context(&empty, &[], "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::NoFiles));
        let ctx = build_file_context(&active, &[], "now");
        assert_eq!(ctx.reason, Some(FileContextReason::TaskNotComplete));
    }

    #[test]
    fn missing_root_is_dir_unavailable_not_available() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Mounted");
        let file = root.join("x.bin");
        let t = task(&text(&root), "complete", &[("x.bin", &text(&file))]);
        let ctx = build_file_context(&t, std::slice::from_ref(&root), "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::DirUnavailable));
    }

    fn create_symlink(target: &Path, link: &Path, directory: bool) -> bool {
        #[cfg(unix)]
        {
            let _ = directory;
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            if directory {
                std::os::windows::fs::symlink_dir(target, link).is_ok()
            } else {
                std::os::windows::fs::symlink_file(target, link).is_ok()
            }
        }
    }

    #[test]
    fn symlinks_are_never_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let secret = outside.join("secret.bin");
        write(&secret);
        let link = root.join("link.bin");
        if !create_symlink(&secret, &link, false) {
            // Windows without symlink privilege: nothing to exercise here.
            return;
        }
        let t = task(&text(&root), "complete", &[("link.bin", &text(&link))]);
        let ctx = build_file_context(&t, std::slice::from_ref(&root), "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::PathUnsafe));
        assert!(ctx.existing_files.is_empty());
        assert_eq!(ctx.open_file_path, None);

        // A symlinked task directory is rejected even when it points at a real directory.
        let real_dir = root.join("real");
        std::fs::create_dir_all(&real_dir).unwrap();
        let inner = real_dir.join("a.bin");
        write(&inner);
        let dir_link = root.join("alias");
        if !create_symlink(&real_dir, &dir_link, true) {
            return;
        }
        let t = task(
            &text(&dir_link),
            "complete",
            &[("a.bin", &text(&dir_link.join("a.bin")))],
        );
        let ctx = build_file_context(&t, std::slice::from_ref(&root), "now");
        assert_eq!(ctx.status, FileContextStatus::Unavailable);
        assert_eq!(ctx.reason, Some(FileContextReason::PathUnsafe));
        assert!(ctx.files.is_empty());
    }
}
