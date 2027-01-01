use crate::tokens::*;

#[test]
fn token_validation_requires_scope_dir_and_future_expiry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Downloads");
    std::fs::create_dir_all(&root).unwrap();
    let authorized = vec![root.clone()];
    let now = 1_800_000_000i64;

    let mut fields: Vec<(&'static str, String)> = Vec::new();
    assert!(validate_name("  ", &mut fields).is_none());
    assert!(validate_name(&"x".repeat(41), &mut fields).is_none());
    assert!(validate_scopes(&[], &mut fields).is_none());
    assert!(validate_scopes(&["read".into(), "bogus".into()], &mut fields).is_none());
    assert_eq!(
        validate_scopes(
            &["manage".into(), "read".into(), "read".into()],
            &mut fields
        )
        .unwrap(),
        vec!["read".to_string(), "manage".to_string()]
    );
    assert!(validate_allowed_dirs(&[], &authorized, &mut fields).is_none());
    assert!(validate_allowed_dirs(
        &[dir.path().join("outside").to_string_lossy().into_owned()],
        &authorized,
        &mut fields
    )
    .is_none());
    assert!(validate_allowed_dirs(
        &[root.to_string_lossy().into_owned()],
        &authorized,
        &mut fields
    )
    .is_some());
    assert!(validate_expires_at(Some("2020-01-01T00:00:00Z"), now, &mut fields).is_none());
    assert_eq!(validate_expires_at(None, now, &mut fields), Some(None));
    assert!(fields.len() >= 6);
}
