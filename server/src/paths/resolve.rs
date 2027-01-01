//! Authorized-directory resolution with lexical and symlink-escape checks.

use std::path::{Path, PathBuf};

use super::clean::{clean_absolute, clean_roots};
use super::error::DirError;

/// Resolve a directory for the admin API: it must be lexically inside one of `roots`.
/// With `create = true` the directory (and missing parents) is created, then re-verified.
pub fn resolve_dir_in_roots(
    raw: &str,
    roots: &[PathBuf],
    create: bool,
) -> Result<PathBuf, DirError> {
    let candidate = clean_absolute(raw)
        .ok_or_else(|| DirError::Invalid("必须是绝对路径，且不能包含 ..".to_string()))?;
    let cleaned_roots = clean_roots(roots);
    if cleaned_roots.is_empty() || !cleaned_roots.iter().any(|root| candidate.starts_with(root)) {
        return Err(DirError::NotAllowed);
    }
    precheck_existing_ancestor(&candidate, &cleaned_roots)?;
    if create {
        std::fs::create_dir_all(&candidate).map_err(|e| DirError::Unavailable(e.to_string()))?;
        verify_canonical(&candidate, &cleaned_roots)?;
    }
    Ok(candidate)
}

/// Resolve a directory for an RPC token: inside an authorized root AND inside one of the
/// token's own allowed dirs (both checks include symlink-escape protection).
pub fn resolve_dir_for_token(
    raw: &str,
    authorized: &[PathBuf],
    token_dirs: &[PathBuf],
    create: bool,
) -> Result<PathBuf, DirError> {
    let candidate = clean_absolute(raw)
        .ok_or_else(|| DirError::Invalid("必须是绝对路径，且不能包含 ..".to_string()))?;
    let auth = clean_roots(authorized);
    let tok = clean_roots(token_dirs);
    if auth.is_empty() || !auth.iter().any(|root| candidate.starts_with(root)) {
        return Err(DirError::NotAllowed);
    }
    let matching_token_roots: Vec<PathBuf> = tok
        .iter()
        .filter(|root| candidate.starts_with(root))
        .cloned()
        .collect();
    if matching_token_roots.is_empty() {
        return Err(DirError::NotAllowed);
    }
    precheck_existing_ancestor(&candidate, &auth)?;
    precheck_existing_ancestor(&candidate, &matching_token_roots)?;
    if create {
        std::fs::create_dir_all(&candidate).map_err(|e| DirError::Unavailable(e.to_string()))?;
        verify_canonical(&candidate, &auth)?;
        verify_canonical(&candidate, &matching_token_roots)?;
    }
    Ok(candidate)
}

fn nearest_existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut current = Some(path);
    while let Some(candidate) = current {
        if std::fs::symlink_metadata(candidate).is_ok() {
            return Some(candidate.to_path_buf());
        }
        current = candidate.parent();
    }
    None
}

/// Before creating anything: the nearest existing ancestor (canonicalized, i.e. symlinks
/// resolved) must be inside at least one canonical root. If the candidate does not exist and
/// the root does not exist yet, only the lexical check applies (nothing to traverse yet).
fn precheck_existing_ancestor(candidate: &Path, roots: &[PathBuf]) -> Result<(), DirError> {
    let Some(nearest) = nearest_existing_ancestor(candidate) else {
        return Ok(());
    };
    let real_nearest =
        std::fs::canonicalize(&nearest).map_err(|e| DirError::Unavailable(e.to_string()))?;
    let mut any_existing_root = false;
    for root in roots {
        match std::fs::canonicalize(root) {
            Ok(real_root) => {
                any_existing_root = true;
                if real_nearest.starts_with(&real_root) {
                    return Ok(());
                }
            }
            Err(_) => {
                // Root not created yet; if the candidate is absent too there is no symlink to follow.
                if !candidate.exists() {
                    return Ok(());
                }
            }
        }
    }
    if any_existing_root || candidate.exists() {
        Err(DirError::NotAllowed)
    } else {
        Ok(())
    }
}

fn verify_canonical(candidate: &Path, roots: &[PathBuf]) -> Result<(), DirError> {
    let real_candidate =
        std::fs::canonicalize(candidate).map_err(|e| DirError::Unavailable(e.to_string()))?;
    let is_dir = std::fs::metadata(candidate)
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if !is_dir {
        return Err(DirError::NotAllowed);
    }
    for root in roots {
        if let Ok(real_root) = std::fs::canonicalize(root) {
            if real_candidate.starts_with(&real_root) {
                return Ok(());
            }
        }
    }
    Err(DirError::NotAllowed)
}
