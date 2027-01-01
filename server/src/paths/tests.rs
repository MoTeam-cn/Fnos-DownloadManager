use std::path::PathBuf;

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
    assert!(resolve_dir_for_token(&ok.to_string_lossy(), &authorized, &token_dirs, true).is_ok());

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
