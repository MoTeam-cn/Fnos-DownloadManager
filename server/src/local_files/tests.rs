use super::*;

use std::fs;

use tempfile::tempdir;

fn setup() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempdir().expect("tempdir");
    let root = tmp.path().join("Share");
    fs::create_dir_all(root.join("合集")).expect("create dirs");
    fs::write(root.join("a.mp4"), b"aaa").expect("write a");
    fs::write(root.join("合集").join("b.mp4"), b"bbbbb").expect("write b");
    fs::write(root.join("合集").join(".hidden"), b"x").expect("write hidden");
    fs::write(root.join("合集").join("Thumbs.db"), b"x").expect("write thumbs");
    fs::write(root.join("合集").join("download.aria2"), b"x").expect("write aria2");
    fs::write(root.join("desktop.ini"), b"x").expect("write desktop.ini");
    (tmp, root)
}

#[test]
fn scans_nested_files_and_skips_hidden_and_system_files() {
    let (tmp, root) = setup();
    let result = scan_local_files(
        &paths::display_path(&root),
        std::slice::from_ref(&root),
        "2027-01-01T00:00:00Z",
    )
    .expect("scan");
    assert_eq!(result.total, 2);
    assert_eq!(result.files.len(), 2);
    let names: Vec<&str> = result.files.iter().map(|file| file.name.as_str()).collect();
    assert!(names.contains(&"a.mp4"), "{names:?}");
    assert!(names.contains(&"b.mp4"), "{names:?}");
    let a = result
        .files
        .iter()
        .find(|file| file.name == "a.mp4")
        .unwrap();
    assert_eq!(a.size, 3);
    assert_eq!(a.path, paths::display_path(&root.join("a.mp4")));
    let b = result
        .files
        .iter()
        .find(|file| file.name == "b.mp4")
        .unwrap();
    assert_eq!(b.size, 5);
    assert_eq!(result.skipped.hidden, 1);
    assert_eq!(result.skipped.system, 3);
    assert!(!result.truncated);
    let _ = tmp;

    // Scanning a subdirectory is allowed and only returns files under it.
    let sub = root.join("合集");
    let result = scan_local_files(&paths::display_path(&sub), std::slice::from_ref(&root), "t")
        .expect("scan sub");
    assert_eq!(result.total, 1);
    assert_eq!(result.files[0].name, "b.mp4");
    assert_eq!(result.skipped.hidden, 1);
}

#[test]
fn rejects_unauthorized_missing_and_non_directory_paths() {
    let (tmp, root) = setup();
    let outside = tmp.path().join("Other");
    fs::create_dir_all(&outside).expect("create outside");
    assert_eq!(
        scan_local_files(
            &paths::display_path(&outside),
            std::slice::from_ref(&root),
            "t"
        ),
        Err(ScanError::NotAuthorized)
    );
    assert_eq!(
        scan_local_files(&paths::display_path(&root), &[], "t"),
        Err(ScanError::NotAuthorized)
    );
    assert_eq!(
        scan_local_files(
            &paths::display_path(&root.join("missing")),
            std::slice::from_ref(&root),
            "t"
        ),
        Err(ScanError::NotFound)
    );
    assert_eq!(
        scan_local_files(
            &paths::display_path(&root.join("a.mp4")),
            std::slice::from_ref(&root),
            "t"
        ),
        Err(ScanError::NotDir)
    );
    assert_eq!(
        scan_local_files("relative/path", std::slice::from_ref(&root), "t"),
        Err(ScanError::Invalid)
    );
    let traversal = format!("{}/../Share", paths::display_path(&root));
    assert_eq!(
        scan_local_files(&traversal, std::slice::from_ref(&root), "t"),
        Err(ScanError::Invalid)
    );
    assert_eq!(scan_local_files("", &[root], "t"), Err(ScanError::Invalid));
}

#[cfg(unix)]
#[test]
fn skips_symlink_entries_and_rejects_symlink_scan_root() {
    use std::os::unix::fs::symlink;

    let (tmp, root) = setup();
    let outside = tmp.path().join("Outside");
    fs::create_dir_all(&outside).expect("create outside");
    fs::write(outside.join("secret.mp4"), b"secret").expect("write secret");
    symlink(outside.join("secret.mp4"), root.join("link.mp4")).expect("symlink file");
    symlink(&outside, root.join("linkdir")).expect("symlink dir");
    let result = scan_local_files(
        &paths::display_path(&root),
        std::slice::from_ref(&root),
        "t",
    )
    .expect("scan");
    assert_eq!(result.total, 2);
    assert_eq!(result.skipped.symlink, 2);
    assert!(result.files.iter().all(|file| !file.name.contains("link")));

    let link_root = tmp.path().join("LinkShare");
    symlink(&root, &link_root).expect("symlink root");
    assert_eq!(
        scan_local_files(
            &paths::display_path(&link_root),
            &[tmp.path().to_path_buf()],
            "t"
        ),
        Err(ScanError::Unsafe)
    );
}
