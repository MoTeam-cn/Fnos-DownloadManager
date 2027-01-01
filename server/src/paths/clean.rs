//! Lexical path cleaning and display helpers for the authorized-directory allow-list.

use std::path::{Component, Path, PathBuf};

/// Lexically clean an absolute path: reject empty input, relative paths, control characters
/// (including NUL), ANY `..` component and filesystem roots; collapse `.` and duplicate
/// separators. Never touches the filesystem and NEVER trims whitespace: fnOS shared-folder
/// names may legitimately contain leading/trailing, repeated or full-width spaces.
pub fn clean_absolute(input: &str) -> Option<PathBuf> {
    if input.is_empty() || input.chars().any(char::is_control) {
        return None;
    }
    let path = Path::new(input);
    if !path.is_absolute() {
        return None;
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                out.push(component.as_os_str())
            }
            Component::CurDir => {}
            Component::ParentDir => return None,
        }
    }
    // Reject filesystem roots ("/", "C:\\", UNC shares): an authorized root must be a real
    // directory below a root, never the root itself.
    if out.as_os_str().is_empty() || out.parent().is_none() {
        None
    } else {
        Some(out)
    }
}

pub fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn display_list(roots: &[PathBuf]) -> Vec<String> {
    roots.iter().map(|root| display_path(root)).collect()
}

pub fn clean_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for root in roots {
        if let Some(cleaned) = clean_absolute(&root.to_string_lossy()) {
            if !out.contains(&cleaned) {
                out.push(cleaned);
            }
        }
    }
    out
}
