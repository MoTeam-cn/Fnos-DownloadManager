use std::path::PathBuf;

use crate::settings::*;

fn root() -> PathBuf {
    PathBuf::from("/vol1/1000/Downloads")
}

#[test]
fn max_concurrent_defaults_to_two_and_range_is_one_to_five() {
    let authorized = vec![root()];
    assert_eq!(AppSettings::default().max_concurrent, 2);
    assert_eq!(AppSettings::initial(&authorized, 16800).max_concurrent, 2);

    let legacy: AppSettings = serde_json::from_str("{}").expect("legacy JSON with defaults");
    assert_eq!(
        legacy.max_concurrent, 2,
        "missing field falls back to the new default"
    );

    let current = AppSettings::initial(&authorized, 16800);
    for valid in [1, 5] {
        let next = apply_patch(
            &current,
            &SettingsPatch {
                max_concurrent: Some(valid),
                ..Default::default()
            },
            &authorized,
        )
        .expect("1..=5 must be accepted");
        assert_eq!(next.max_concurrent, valid as u32);
    }
    for invalid in [0, 6] {
        let errors = apply_patch(
            &current,
            &SettingsPatch {
                max_concurrent: Some(invalid),
                ..Default::default()
            },
            &authorized,
        )
        .expect_err("outside 1..=5 must be rejected");
        assert_eq!(errors[0].0, "max_concurrent");
        assert!(errors[0].1.contains("1–5"), "message: {}", errors[0].1);
    }

    // Legacy rows above the new upper bound clamp on load; in-range values stay untouched.
    let mut clamped = AppSettings {
        max_concurrent: 9,
        ..AppSettings::default()
    };
    clamp_max_concurrent(&mut clamped);
    assert_eq!(clamped.max_concurrent, 5);
    for kept in [1, 2, 5] {
        let mut settings = AppSettings {
            max_concurrent: kept,
            ..AppSettings::default()
        };
        clamp_max_concurrent(&mut settings);
        assert_eq!(settings.max_concurrent, kept);
    }
}

#[test]
fn patch_validates_ranges_and_origins() {
    let authorized = vec![root()];
    let current = AppSettings::initial(&authorized, 16800);
    let patch = SettingsPatch {
        max_concurrent: Some(6),
        split: Some(0),
        max_connection_per_server: Some(17),
        file_allocation: Some("posix".to_string()),
        listen_port: Some(80),
        allowed_origins: Some(vec!["not-an-origin".to_string()]),
        ..Default::default()
    };
    let errors = apply_patch(&current, &patch, &authorized).unwrap_err();
    let keys: Vec<&str> = errors.iter().map(|(key, _)| *key).collect();
    for expected in [
        "max_concurrent",
        "split",
        "max_connection_per_server",
        "file_allocation",
        "listen_port",
        "allowed_origins",
    ] {
        assert!(
            keys.contains(&expected),
            "missing field error {expected}: {keys:?}"
        );
    }
}

#[test]
fn patch_normalizes_and_validates_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let authorized_root = dir.path().join("Downloads");
    std::fs::create_dir_all(&authorized_root).unwrap();
    let authorized = vec![authorized_root.clone()];
    let current = AppSettings::initial(&authorized, 16800);

    let patch = SettingsPatch {
        default_dir: Some(
            authorized_root
                .join("movies")
                .to_string_lossy()
                .into_owned(),
        ),
        ..Default::default()
    };
    let next = apply_patch(&current, &patch, &authorized).unwrap();
    assert!(next.default_dir.ends_with("movies"));

    let outside = dir.path().join("elsewhere");
    let patch = SettingsPatch {
        default_dir: Some(outside.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let errors = apply_patch(&current, &patch, &authorized).unwrap_err();
    assert_eq!(errors[0].0, "default_dir");

    // No authorized dirs: empty default_dir is allowed, non-empty is rejected.
    let current = AppSettings::initial(&[], 16800);
    let ok = apply_patch(
        &current,
        &SettingsPatch {
            default_dir: Some(String::new()),
            ..Default::default()
        },
        &[],
    )
    .unwrap();
    assert_eq!(ok.default_dir, "");
    assert!(apply_patch(
        &current,
        &SettingsPatch {
            default_dir: Some("/vol1/x".to_string()),
            ..Default::default()
        },
        &[],
    )
    .is_err());
}

#[test]
fn file_allocation_defaults_sanitizes_and_validates() {
    assert_eq!(AppSettings::default().file_allocation, "falloc");
    let legacy: AppSettings = serde_json::from_str("{}").expect("missing field defaults");
    assert_eq!(legacy.file_allocation, "falloc");

    let mut invalid: AppSettings = serde_json::from_str(r#"{"file_allocation":"posix"}"#).unwrap();
    sanitize_file_allocation(&mut invalid);
    assert_eq!(invalid.file_allocation, "falloc");
    let mut none = AppSettings {
        file_allocation: "none".to_string(),
        ..AppSettings::default()
    };
    sanitize_file_allocation(&mut none);
    assert_eq!(none.file_allocation, "none");

    let authorized = vec![root()];
    let current = AppSettings::initial(&authorized, 16800);
    for allocation in ["none", "falloc"] {
        let next = apply_patch(
            &current,
            &SettingsPatch {
                file_allocation: Some(allocation.to_string()),
                ..Default::default()
            },
            &authorized,
        )
        .expect("falloc/none accepted");
        assert_eq!(next.file_allocation, allocation);
    }
    let errors = apply_patch(
        &current,
        &SettingsPatch {
            file_allocation: Some("posix".to_string()),
            ..Default::default()
        },
        &authorized,
    )
    .expect_err("other values rejected");
    assert_eq!(errors[0].0, "file_allocation");
    assert!(errors[0].1.contains("falloc") && errors[0].1.contains("none"));

    let saved_none = AppSettings {
        file_allocation: "none".to_string(),
        ..current.clone()
    };
    assert!(aria2_related_change(&current, &saved_none));
    assert_eq!(
        effective_without_engine(&saved_none, 16999).file_allocation,
        "none"
    );
}

#[test]
fn origin_normalization_matches_web_validation() {
    assert_eq!(
        normalize_origin(" HTTPS://PikPak-Web-8dq.pages.dev/ "),
        Some("https://pikpak-web-8dq.pages.dev".to_string())
    );
    assert_eq!(
        normalize_origin("http://localhost:5173"),
        Some("http://localhost:5173".to_string())
    );
    assert_eq!(normalize_origin("https://example.com/path"), None);
    assert_eq!(normalize_origin("ftp://example.com"), None);
    assert_eq!(normalize_origin(""), None);
}
