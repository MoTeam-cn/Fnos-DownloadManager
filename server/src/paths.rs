//! fnOS authorized directories (`TRIM_DATA_ACCESSIBLE_PATHS`) and safe path resolution.
//!
//! Rules (design §5.4): a download directory is only accepted when it is inside one of the
//! authorized roots, on a component boundary, with no `..` components and no symlink escape.
//! fnOS uses colon-separated paths; on Windows a drive-letter colon ("E:/dir") is not a separator.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirError {
    /// Not absolute, empty, contains NUL or a `..` component.
    Invalid(String),
    /// Outside the authorized roots (or outside the token allowed dirs).
    NotAllowed,
    /// The directory exists but cannot be created/canonicalized.
    Unavailable(String),
}

impl DirError {
    pub fn code(&self) -> &'static str {
        match self {
            DirError::Invalid(_) => "invalid_dir",
            DirError::NotAllowed => "dir_not_allowed",
            DirError::Unavailable(_) => "dir_unavailable",
        }
    }

    pub fn message(&self) -> String {
        match self {
            DirError::Invalid(reason) => format!("下载目录无效：{reason}"),
            DirError::NotAllowed => {
                "下载目录不在 fnOS 授权目录范围内，或允许的目录不包含它。".to_string()
            }
            DirError::Unavailable(reason) => format!("无法创建或访问下载目录：{reason}"),
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_dotdot_and_nul() {
        let base = std::env::temp_dir();
        assert!(clean_absolute("relative/dir").is_none());
        assert!(clean_absolute(&format!("{}/a/../b", base.display())).is_none());
        assert!(clean_absolute("").is_none());
        assert!(clean_absolute(&format!("{}/a\0b", base.display())).is_none());
        let cleaned = clean_absolute(&format!("{}/x//y/./z/", base.display())).unwrap();
        assert_eq!(cleaned, base.join("x").join("y").join("z"));
    }

    #[test]
    fn prefix_sibling_is_not_inside_root() {
        let root = PathBuf::from("/vol1/1000/Downloads");
        let sibling = PathBuf::from("/vol1/1000/Downloads-evil");
        assert!(!sibling.starts_with(&root));
        assert!(PathBuf::from("/vol1/1000/Downloads/sub").starts_with(&root));
    }

    #[cfg(not(windows))]
    #[test]
    fn colon_separated_unix_paths() {
        let roots = parse_authorized_paths("/vol1/1000/Downloads:/vol1/1000/Media:");
        assert_eq!(
            roots,
            vec![
                PathBuf::from("/vol1/1000/Downloads"),
                PathBuf::from("/vol1/1000/Media")
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn drive_letter_colons_are_not_separators() {
        let parts = split_path_list("E:/Workbench/a:C:/Users/x");
        assert_eq!(parts, vec!["E:/Workbench/a", "C:/Users/x"]);
        let roots = parse_authorized_paths("E:\\Workbench\\a;C:\\Users\\x");
        assert_eq!(roots.len(), 2);
        let roots = parse_authorized_paths("E:/Workbench/a:C:/Users/x");
        assert_eq!(
            roots,
            vec![
                PathBuf::from("E:\\Workbench\\a"),
                PathBuf::from("C:\\Users\\x")
            ]
        );
    }

    #[test]
    fn resolve_creates_subdir_inside_root_and_rejects_outside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("authorized");
        std::fs::create_dir_all(&root).unwrap();
        let roots = vec![root.clone()];

        let inside = root.join("new").join("nested");
        let resolved = resolve_dir_in_roots(&inside.to_string_lossy(), &roots, true).unwrap();
        assert!(resolved.starts_with(&root));
        assert!(inside.is_dir());

        // Existing root itself is allowed.
        assert!(resolve_dir_in_roots(&root.to_string_lossy(), &roots, false).is_ok());

        // Sibling prefix and traversal are rejected.
        let sibling = dir.path().join("authorized-evil");
        std::fs::create_dir_all(&sibling).unwrap();
        assert_eq!(
            resolve_dir_in_roots(&sibling.to_string_lossy(), &roots, false),
            Err(DirError::NotAllowed)
        );
        let traversal = format!("{}/../outside", root.to_string_lossy());
        assert!(matches!(
            resolve_dir_in_roots(&traversal, &roots, false),
            Err(DirError::Invalid(_))
        ));
        let relative = "sub/dir";
        assert!(matches!(
            resolve_dir_in_roots(relative, &roots, false),
            Err(DirError::Invalid(_))
        ));
        // No authorized roots at all: nothing is allowed.
        assert_eq!(
            resolve_dir_in_roots(&root.to_string_lossy(), &[], true),
            Err(DirError::NotAllowed)
        );
    }

    #[test]
    fn token_dirs_must_be_inside_both_authorized_and_token_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("authorized");
        let other = dir.path().join("other");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let authorized = vec![root.clone()];
        let token_dirs = vec![root.join("only")];

        let ok = root.join("only").join("sub");
        assert!(
            resolve_dir_for_token(&ok.to_string_lossy(), &authorized, &token_dirs, true).is_ok()
        );

        // Inside authorized but outside this token's allowed dirs.
        let too_wide = root.join("other-sub");
        assert_eq!(
            resolve_dir_for_token(&too_wide.to_string_lossy(), &authorized, &token_dirs, true),
            Err(DirError::NotAllowed)
        );
        // Inside token dirs lexically but not authorized (token dirs list crafted directly).
        let foreign = other.join("x");
        assert_eq!(
            resolve_dir_for_token(
                &foreign.to_string_lossy(),
                &authorized,
                std::slice::from_ref(&other),
                true
            ),
            Err(DirError::NotAllowed)
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escape_is_rejected() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("authorized");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        symlink(&outside, root.join("escape")).unwrap();
        assert_eq!(
            resolve_dir_in_roots(
                &root.join("escape").to_string_lossy(),
                std::slice::from_ref(&root),
                true
            ),
            Err(DirError::NotAllowed)
        );
        assert_eq!(
            resolve_dir_in_roots(
                &root.join("escape").join("x").to_string_lossy(),
                std::slice::from_ref(&root),
                true
            ),
            Err(DirError::NotAllowed)
        );
    }

    #[test]
    fn clean_absolute_preserves_chinese_repeated_and_fullwidth_spaces() {
        let base = std::env::temp_dir();
        let suffix = "我的  下载\u{3000}目录 ";
        let raw = format!("{}/{}", base.display(), suffix);
        let cleaned = clean_absolute(&raw).expect("space-preserving absolute path");
        assert_eq!(cleaned, base.join(suffix));
        assert_eq!(
            cleaned.to_string_lossy(),
            base.join(suffix).to_string_lossy()
        );

        // Leading whitespace inside a component (not around the path) is part of the name too.
        let leading = format!("{}/  leading", base.display());
        assert_eq!(clean_absolute(&leading), Some(base.join("  leading")));

        // A trailing space is significant: it must not be trimmed away.
        let trailing = base.join("trailing ");
        assert_eq!(
            clean_absolute(&trailing.to_string_lossy()),
            Some(trailing.clone())
        );
        assert_ne!(
            clean_absolute(&trailing.to_string_lossy()),
            Some(base.join("trailing"))
        );
    }

    #[test]
    fn clean_absolute_rejects_control_chars_and_roots() {
        let base = std::env::temp_dir();
        assert!(clean_absolute(&format!("{}/bad\tname", base.display())).is_none());
        assert!(clean_absolute(&format!("{}/bad\nname", base.display())).is_none());
        assert!(clean_absolute(&format!("{}/bad\u{7f}name", base.display())).is_none());
        // Filesystem roots are never an acceptable authorized directory.
        assert!(clean_absolute("/").is_none());
        #[cfg(windows)]
        {
            assert!(clean_absolute("C:\\").is_none());
            assert!(clean_absolute("C:/").is_none());
        }
    }

    #[test]
    fn validate_authorized_roots_preserves_spaces_and_dedupes() {
        let base = std::env::temp_dir();
        let spaced = base.join("授权 目录\u{3000} ");
        let text = spaced.to_string_lossy().into_owned();
        let validated = validate_authorized_roots(&[
            PathBuf::from(&text),
            PathBuf::from(format!("{text}/")),
            spaced.clone(),
        ])
        .unwrap();
        assert_eq!(validated, vec![spaced]);

        assert!(validate_authorized_roots(&[PathBuf::from("relative/dir")]).is_err());
        assert!(validate_authorized_roots(&[PathBuf::from(format!("{text}/../evil"))]).is_err());
        assert!(validate_authorized_roots(&[PathBuf::from("/")]).is_err());
        assert!(validate_authorized_roots(&[PathBuf::from(format!("{text}\u{1}"))]).is_err());
    }

    #[test]
    fn resolves_chinese_and_spaced_roots_without_trimming() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("我的  下载\u{3000}目录");
        std::fs::create_dir_all(&root).unwrap();
        let roots = vec![root.clone()];
        let child = root.join("子 目录");
        let resolved = resolve_dir_in_roots(&child.to_string_lossy(), &roots, true).unwrap();
        assert_eq!(resolved, child);
        assert!(child.is_dir());
        // The sibling whose only difference is the trailing space is a different root.
        let other = dir.path().join("我的  下载\u{3000}目录 ");
        assert_eq!(
            resolve_dir_in_roots(&other.join("x").to_string_lossy(), &roots, false),
            Err(DirError::NotAllowed)
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolves_root_whose_name_ends_with_a_space_on_unix() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("下载 ");
        std::fs::create_dir_all(&root).unwrap();
        let roots = vec![root.clone()];
        let child = root.join("子").join("文件");
        let resolved = resolve_dir_in_roots(&child.to_string_lossy(), &roots, true).unwrap();
        assert_eq!(resolved, child);
        assert!(child.is_dir());
    }
}
