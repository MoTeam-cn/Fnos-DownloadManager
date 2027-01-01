use super::*;

#[test]
fn api_space_detection() {
    for path in [
        "/api",
        "/api/",
        "/api/nope",
        "/api/tasks/x",
        "/jsonrpc",
        "/jsonrpc/",
        "/jsonrpc/x",
    ] {
        assert!(is_api_path(path), "{path} should be API space");
    }
    for path in ["/", "/downloads", "/apiary", "/jsonrpcx", "/js/app.js"] {
        assert!(!is_api_path(path), "{path} should be SPA space");
    }
}

#[test]
fn path_decoding_is_repeated_and_rejects_traversal() {
    assert_eq!(decode_path("/js/app.js").as_deref(), Some("/js/app.js"));
    assert_eq!(decode_path("/js/a%20b.js").as_deref(), Some("/js/a b.js"));
    assert_eq!(
        decode_path("/%2e%2e/secret.txt").as_deref(),
        Some("/../secret.txt")
    );
    assert_eq!(
        decode_path("/%252e%252e%252fsecret.txt").as_deref(),
        Some("/../secret.txt")
    );
    assert_eq!(decode_path("/%2525252e/x"), None);
    assert!(sanitize_decoded("/").unwrap().is_empty());
    assert_eq!(sanitize_decoded("/js/app.js").as_deref(), Some("js/app.js"));
    assert_eq!(sanitize_decoded("/a//b.js").as_deref(), Some("a/b.js"));
    // "/etc/passwd" is just a file named etc/passwd inside the web root; an encoded or doubled
    // leading slash ("/%2fetc/passwd" -> "//etc/passwd") is absolute and rejected below.
    assert_eq!(
        sanitize_decoded("/etc/passwd").as_deref(),
        Some("etc/passwd")
    );
    for bad in [
        "/../secret.txt",
        "/js/../secret.txt",
        "/..",
        "/%2e%2e/secret.txt",
        "//etc/passwd",
        "/C:/Windows/win.ini",
        "/a\\b.txt",
        "/index.html%00.txt",
        "/js/../api/snapshot",
    ] {
        let decoded = decode_path(bad).unwrap_or_default();
        assert!(
            sanitize_decoded(&decoded).is_none(),
            "{bad} should be rejected"
        );
    }
}

#[test]
fn hashed_asset_detection() {
    assert!(hashed_name("js/app.5973b82f.js"));
    assert!(hashed_name("js/runtime.65a1f8c8.js"));
    assert!(hashed_name("css/188.c11b4205.css"));
    assert!(hashed_name("assets/index-9f8e7d6c.js"));
    assert!(!hashed_name("js/plain.js"));
    assert!(!hashed_name("favicon.svg"));
    assert!(!hashed_name("js/app.min.js"));
}

#[test]
fn mime_types() {
    assert!(mime_for(Path::new("a.html")).starts_with("text/html"));
    assert!(mime_for(Path::new("a.js")).contains("javascript"));
    assert!(mime_for(Path::new("a.css")).starts_with("text/css"));
    assert_eq!(mime_for(Path::new("a.svg")), "image/svg+xml");
    assert_eq!(mime_for(Path::new("a.woff2")), "font/woff2");
    assert_eq!(mime_for(Path::new("a.ico")), "image/x-icon");
    assert_eq!(mime_for(Path::new("a.bin")), "application/octet-stream");
}

#[test]
fn frame_ancestors_from_host() {
    assert_eq!(
        frame_ancestors_for_host(Some("nas.local:16800")),
        "'self' http://nas.local:* https://nas.local:*"
    );
    assert_eq!(
        frame_ancestors_for_host(Some("127.0.0.1:16800")),
        "'self' http://127.0.0.1:* https://127.0.0.1:*"
    );
    assert_eq!(
        frame_ancestors_for_host(Some("[::1]:16800")),
        "'self' http://[::1]:* https://[::1]:*"
    );
    assert_eq!(
        frame_ancestors_for_host(Some("example.com")),
        "'self' http://example.com:* https://example.com:*"
    );
    for bad in [
        None,
        Some(""),
        Some("bad host:1"),
        Some("nas.local:16800 evil"),
    ] {
        assert_eq!(frame_ancestors_for_host(bad), "'self'");
    }
}
