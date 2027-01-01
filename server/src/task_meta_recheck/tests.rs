use super::*;
use serde_json::json;

fn record(gid: &str, added_at: &str, dir: &str, out: &str, confirm: Option<&str>) -> TaskMeta {
    record_options(
        gid,
        added_at,
        Some(json!({ "dir": dir, "out": out }).to_string().as_str()),
        confirm,
    )
}

fn record_options(
    gid: &str,
    added_at: &str,
    options_json: Option<&str>,
    confirm: Option<&str>,
) -> TaskMeta {
    TaskMeta {
        gid: gid.to_string(),
        added_at: added_at.to_string(),
        source: Some("http".to_string()),
        options_json: options_json.map(str::to_string),
        confirm_state: confirm.map(str::to_string),
        metadata_gid: None,
    }
}

fn root_of(tmp: &tempfile::TempDir) -> PathBuf {
    let root = tmp.path().join("Downloads");
    std::fs::create_dir_all(root.join("sub")).expect("create root");
    root
}

#[test]
fn classifies_present_missing_and_unchecked_records() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = root_of(&tmp);
    let root_text = paths::display_path(&root);
    std::fs::write(root.join("sub").join("ok.mp4"), b"ok").unwrap();
    let outside = tmp.path().join("Other");
    let outside_text = paths::display_path(&outside);
    let mut records = vec![record(
        "present",
        "2026-12-30T16:30:48Z",
        &paths::display_path(&root.join("sub")),
        "ok.mp4",
        None,
    )];
    records.extend([
        record(
            "missing",
            "2026-12-30T16:31:00Z",
            &paths::display_path(&root.join("sub")),
            "gone.mp4",
            None,
        ),
        record(
            "missing-dir",
            "2026-12-30T16:32:00Z",
            &paths::display_path(&root.join("absent")),
            "ghost.mp4",
            None,
        ),
        record(
            "outside",
            "2026-12-30T16:33:00Z",
            &outside_text,
            "other.mp4",
            None,
        ),
        record_options(
            "no-dir",
            "2026-12-30T16:34:00Z",
            Some(r#"{"out":"x.mp4"}"#),
            None,
        ),
        record_options(
            "no-out",
            "2026-12-30T16:35:00Z",
            Some(&format!(
                r#"{{"dir":"{}"}}"#,
                root_text.replace('\\', "\\\\")
            )),
            None,
        ),
        record(
            "traversal",
            "2026-12-30T16:36:00Z",
            &paths::display_path(&root.join("sub")),
            "../escape.mp4",
            None,
        ),
        record(
            "pending",
            "2026-12-30T16:37:00Z",
            &paths::display_path(&root.join("sub")),
            "wait.mp4",
            Some(CONFIRM_PENDING),
        ),
        record(
            "metadata",
            "2026-12-30T16:38:00Z",
            &paths::display_path(&root.join("sub")),
            "meta.mp4",
            Some(CONFIRM_METADATA),
        ),
    ]);
    let (from, to) =
        parse_range(Some("2026-12-30T16:00:00Z"), Some("2026-12-30T17:00:00Z")).unwrap();
    let result = run_recheck(
        &records,
        std::slice::from_ref(&root),
        from,
        to,
        "2027-01-01T08:00:00Z",
    );
    assert_eq!(result.checked_at, "2027-01-01T08:00:00Z");
    assert_eq!(result.total, 8, "metadata rows are hidden and excluded");
    assert_eq!(result.present, 1);
    assert_eq!(result.missing, 2);
    assert_eq!(result.unchecked, 5);
    let missing_gids: Vec<&str> = result
        .missing_entries
        .iter()
        .map(|e| e.gid.as_str())
        .collect();
    assert_eq!(missing_gids, vec!["missing", "missing-dir"]);
    assert_eq!(result.missing_entries[0].name, "gone.mp4");
    assert_eq!(
        result.missing_entries[0].path,
        paths::display_path(&root.join("sub").join("gone.mp4"))
    );
    let codes: Vec<&str> = result.unchecked_reasons.iter().map(|r| r.code).collect();
    for expected in [
        AWAITING_CONFIRMATION,
        DIR_NOT_AUTHORIZED,
        NO_DIR,
        NO_FILENAME,
        PATH_UNSAFE,
    ] {
        assert!(
            codes.contains(&expected),
            "missing reason {expected}: {codes:?}"
        );
    }
    assert_eq!(
        result
            .unchecked_reasons
            .iter()
            .map(|r| r.count)
            .sum::<usize>(),
        5
    );
    assert_eq!(result.from.as_deref(), Some("2026-12-30T16:00:00Z"));
    assert_eq!(result.to.as_deref(), Some("2026-12-30T17:00:00Z"));
}

#[test]
fn time_range_is_inclusive_and_filters_by_added_at() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = root_of(&tmp);
    let dir = paths::display_path(&root.join("sub"));
    let records = vec![
        record("early", "2026-12-30T16:30:48Z", &dir, "a.mp4", None),
        record("middle", "2026-12-30T18:52:25Z", &dir, "b.mp4", None),
        record("late", "2026-12-30T19:03:53Z", &dir, "c.mp4", None),
    ];
    let (from, to) =
        parse_range(Some("2026-12-30T16:30:48Z"), Some("2026-12-30T18:52:25Z")).unwrap();
    let result = run_recheck(&records, std::slice::from_ref(&root), from, to, "t");
    assert_eq!(result.total, 2);
    assert_eq!(result.missing, 2);
    assert_eq!(
        result
            .missing_entries
            .iter()
            .map(|e| e.gid.as_str())
            .collect::<Vec<_>>(),
        vec!["early", "middle"]
    );

    let (from, to) = parse_range(Some("2026-12-30T18:53:00Z"), None).unwrap();
    let result = run_recheck(&records, std::slice::from_ref(&root), from, to, "t");
    assert_eq!(result.total, 1);
    assert_eq!(result.missing_entries[0].gid, "late");

    let (from, to) = parse_range(None, Some("2026-12-30T16:30:48Z")).unwrap();
    let result = run_recheck(&records, std::slice::from_ref(&root), from, to, "t");
    assert_eq!(result.total, 1);
    assert_eq!(result.missing_entries[0].gid, "early");

    let result = run_recheck(&records, std::slice::from_ref(&root), None, None, "t");
    assert_eq!(result.total, 3);
    assert!(result.from.is_none() && result.to.is_none());
}

#[test]
fn range_parser_accepts_rfc3339_and_rejects_bad_bounds() {
    assert_eq!(parse_range(None, None), Ok((None, None)));
    assert_eq!(parse_range(Some("  "), Some("")), Ok((None, None)));
    assert_eq!(
        parse_range(
            Some("2026-12-30T16:30:48.000Z"),
            Some("2026-12-30T19:03:53Z")
        ),
        Ok((Some(1798648248), Some(1798657433)))
    );
    assert_eq!(
        parse_range(Some("2026-12-30T16:30:48+08:00"), None),
        Ok((Some(1798648248 - 8 * 3600), None))
    );
    assert_eq!(
        parse_range(Some("not-a-time"), None),
        Err(RangeError::InvalidFrom)
    );
    assert_eq!(
        parse_range(None, Some("2026-13-40T00:00:00Z")),
        Err(RangeError::InvalidTo)
    );
    assert_eq!(
        parse_range(Some("2026-12-30T18:00:00Z"), Some("2026-12-30T17:00:00Z")),
        Err(RangeError::Reversed)
    );
    assert_eq!(RangeError::Reversed.message(), "开始时间不能晚于结束时间。");
}

#[test]
fn missing_authorized_roots_make_every_record_unchecked() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = root_of(&tmp);
    let dir = paths::display_path(&root.join("sub"));
    let records = vec![record("a", "2026-12-30T16:30:48Z", &dir, "gone.mp4", None)];
    let result = run_recheck(&records, &[], None, None, "t");
    assert_eq!(result.total, 1);
    assert_eq!(result.missing, 0);
    assert_eq!(result.unchecked, 1);
    assert_eq!(result.unchecked_reasons[0].code, NO_AUTHORIZED_DIR);
}

#[cfg(unix)]
#[test]
fn symlinked_targets_are_unchecked_not_missing() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().expect("tempdir");
    let root = root_of(&tmp);
    let file_target = root.join("sub").join("real.mp4");
    std::fs::write(&file_target, b"real").unwrap();
    symlink(&file_target, root.join("sub").join("link.mp4")).unwrap();
    symlink(root.join("sub"), root.join("linkdir")).unwrap();
    let sub = paths::display_path(&root.join("sub"));
    let linkdir = paths::display_path(&root.join("linkdir"));
    let records = vec![
        record("file-link", "2026-12-30T16:30:48Z", &sub, "link.mp4", None),
        record(
            "dir-link",
            "2026-12-30T16:31:00Z",
            &linkdir,
            "real.mp4",
            None,
        ),
    ];
    let result = run_recheck(&records, std::slice::from_ref(&root), None, None, "t");
    assert_eq!(result.missing, 0);
    assert_eq!(result.present, 0);
    assert_eq!(result.unchecked, 2);
    assert_eq!(result.unchecked_reasons[0].code, PATH_UNSAFE);
    assert_eq!(result.unchecked_reasons[0].count, 2);
}

#[test]
fn ltx_suffix_noise_maps_to_stripped_disk_names() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = root_of(&tmp);
    let sub = root.join("sub");
    std::fs::write(sub.join("plain.mp4"), b"plain").unwrap();
    std::fs::write(sub.join("stripped.mp4"), b"stripped").unwrap();
    let sub_text = paths::display_path(&sub);
    let records = vec![
        record(
            "exact",
            "2026-12-30T16:30:48Z",
            &sub_text,
            "plain.mp4",
            None,
        ),
        record(
            "ltx-space",
            "2026-12-30T16:31:00Z",
            &sub_text,
            "stripped.mp4 LTX",
            None,
        ),
        record(
            "ltx-dot",
            "2026-12-30T16:32:00Z",
            &sub_text,
            "stripped.mp4.ltx",
            None,
        ),
        record(
            "ltx-repeated",
            "2026-12-30T16:33:00Z",
            &sub_text,
            "stripped.mp4_LTX ltx",
            None,
        ),
        record(
            "ltx-missing",
            "2026-12-30T16:34:00Z",
            &sub_text,
            "gone.mp4 LTX",
            None,
        ),
    ];
    let result = run_recheck(&records, std::slice::from_ref(&root), None, None, "t");
    assert_eq!(result.total, 5);
    assert_eq!(result.present, 4);
    assert_eq!(result.missing, 1);
    assert_eq!(result.unchecked, 0);
    assert_eq!(result.missing_entries.len(), 1);
    assert_eq!(result.missing_entries[0].gid, "ltx-missing");
    assert_eq!(result.missing_entries[0].name, "gone.mp4 LTX");
    assert_eq!(
        result.missing_entries[0].path,
        paths::display_path(&sub.join("gone.mp4 LTX"))
    );
}
