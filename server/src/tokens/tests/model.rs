use crate::tokens::*;

#[test]
fn record_expiry_and_disabled_flags() {
    let mut record = TokenRecord {
        id: "tok_x".into(),
        name: "n".into(),
        token_prefix: "mdl_abcd".into(),
        token_hash: vec![0; 32],
        scopes: vec!["read".into()],
        allowed_dirs: vec!["/x".into()],
        expires_at: Some("2027-01-01T00:00:00Z".into()),
        last_used_at: None,
        last_used_ip: None,
        created_at: "2026-01-01T00:00:00Z".into(),
        revoked_at: None,
    };
    assert!(!record.is_expired(1_798_000_000));
    assert!(record.is_expired(1_800_000_000));
    assert!(!record.is_disabled());
    record.revoked_at = Some("2026-01-02T00:00:00Z".into());
    assert!(record.is_disabled());
    assert!(record.to_api().disabled);
}
