use super::*;

fn allowed() -> Vec<String> {
    vec!["http://localhost:5173".to_string()]
}

#[test]
fn same_origin_authority_matches_host() {
    assert!(origin_is_allowed(
        &[],
        "http://127.0.0.1:16800",
        Some("127.0.0.1:16800")
    ));
    assert!(origin_is_allowed(
        &[],
        "http://nas.local:16800",
        Some("NAS.LOCAL:16800")
    ));
    assert!(origin_is_allowed(
        &[],
        "http://nas.local",
        Some("nas.local")
    ));
    assert!(origin_is_allowed(
        &[],
        "https://nas.local",
        Some("nas.local")
    ));
    assert!(origin_is_allowed(
        &[],
        "http://nas.local:80",
        Some("nas.local")
    ));
    assert!(origin_is_allowed(
        &[],
        "https://nas.local:443",
        Some("nas.local")
    ));
    assert!(origin_is_allowed(
        &[],
        "http://[::1]:16800",
        Some("[::1]:16800")
    ));
    // The external scheme is unknown behind a TLS-terminating reverse proxy; host:port decides.
    assert!(origin_is_allowed(
        &[],
        "https://nas.local:16800",
        Some("nas.local:16800")
    ));
}

#[test]
fn cross_origin_is_rejected() {
    assert!(!origin_is_allowed(
        &[],
        "http://evil.example",
        Some("nas.local:16800")
    ));
    assert!(!origin_is_allowed(
        &[],
        "http://nas.local:16801",
        Some("nas.local:16800")
    ));
    assert!(!origin_is_allowed(
        &[],
        "http://nas.local:16800",
        Some("nas.local")
    ));
    assert!(!origin_is_allowed(
        &[],
        "https://nas.local",
        Some("nas.local:16800")
    ));
    assert!(!origin_is_allowed(&[], "null", Some("nas.local:16800")));
    assert!(!origin_is_allowed(
        &[],
        "http://nas.local:16800/path",
        Some("nas.local:16800")
    ));
    assert!(!origin_is_allowed(
        &[],
        "file:///etc/passwd",
        Some("nas.local:16800")
    ));
    assert!(!origin_is_allowed(&[], "http://nas.local:16800", None));
    assert!(!origin_is_allowed(&[], "", Some("nas.local:16800")));
}

#[test]
fn explicitly_allowed_origin_passes() {
    assert!(origin_is_allowed(
        &allowed(),
        "http://localhost:5173",
        Some("127.0.0.1:16800")
    ));
    assert!(origin_is_allowed(
        &allowed(),
        "http://localhost:5173/",
        Some("127.0.0.1:16800")
    ));
    assert!(!origin_is_allowed(
        &allowed(),
        "http://localhost:5174",
        Some("127.0.0.1:16800")
    ));
}
