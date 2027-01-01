use super::*;

#[tokio::test]
async fn missing_assets_404_and_api_paths_are_never_hijacked() {
    let site = write_site();
    let app = app_with(&site.web, None).await;

    // Missing files with an extension are 404 (never index.html).
    for path in [
        "/missing.js",
        "/js/missing.js",
        "/assets/nope.css",
        "/favicon.ico",
        "/x/y/z.woff2",
        "/downloads/data.json",
    ] {
        let r = app.get(path).send().await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}: {}", r.text);
        assert!(
            !r.text.contains("SPA-INDEX"),
            "{path} must not fall back to index"
        );
        assert_eq!(r.error_code(), "not_found");
        assert!(
            header(&r, "content-type").starts_with("application/json"),
            "{path}"
        );
        assert_eq!(header(&r, "cache-control"), "no-store");
        assert!(
            header(&r, "content-security-policy").contains("frame-ancestors"),
            "{path}"
        );
        r.assert_no_cookie();
        r.assert_no_cors();
    }

    // API space: unknown API routes remain JSON 404s, not the SPA and not CSP-bearing HTML.
    for path in [
        "/api/nope",
        "/api",
        "/api/",
        "/api/tasks/nope/extra/segments",
        "/jsonrpc/unknown",
        "/jsonrpc/",
    ] {
        let r = app.get(path).send().await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}: {}", r.text);
        assert!(!r.text.contains("SPA-INDEX"));
        assert!(header(&r, "content-type").starts_with("application/json"));
        assert!(r.headers.get("content-security-policy").is_none(), "{path}");
        assert_eq!(header(&r, "cache-control"), "no-store");
        r.assert_no_cors();
    }
    // Unknown API path with a write method is still JSON 404.
    let r = app
        .post("/api/nope")
        .json(serde_json::json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(!r.text.contains("SPA-INDEX"));
    let r = app
        .post("/jsonrpc/unknown")
        .json(serde_json::json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(!r.text.contains("SPA-INDEX"));

    // /jsonrpc keeps its own method handling (GET -> 405 JSON, no SPA).
    let r = app.get("/jsonrpc").send().await;
    assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(!r.text.contains("SPA-INDEX"));
    assert!(header(&r, "content-type").starts_with("application/json"));

    // Encoded API lookalike is decoded first, so it never gets the SPA either.
    let r = app.get("/api%2fnope").send().await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(!r.text.contains("SPA-INDEX"));
    assert!(header(&r, "content-type").starts_with("application/json"));

    // Non-GET/HEAD on static-looking paths: 405, never index 200.
    for (method, path) in [
        (Method::POST, "/downloads"),
        (Method::PUT, "/settings"),
        (Method::DELETE, "/js/app.abc12345.js"),
    ] {
        let r = app
            .req(method, path)
            .json(serde_json::json!({}))
            .send()
            .await;
        assert_eq!(
            r.status,
            StatusCode::METHOD_NOT_ALLOWED,
            "{path}: {}",
            r.text
        );
        assert!(!r.text.contains("SPA-INDEX"));
        assert_eq!(r.error_code(), "method_not_allowed");
        assert_eq!(header(&r, "allow"), "GET, HEAD");
        assert_eq!(header(&r, "cache-control"), "no-store");
    }

    // Existing static files still work.
    assert_eq!(app.get("/robots.txt").send().await.status, StatusCode::OK);
}

#[tokio::test]
async fn path_traversal_and_symlink_escape_are_refused() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_file;
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_dir;
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let site = write_site();
    let app = app_with(&site.web, None).await;

    for path in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/%2e%2e%2fsecret.txt",
        "/js/%2e%2e/%2e%2e/secret.txt",
        "/%252e%252e%252fsecret.txt",
        "/%2e%2e%5csecret.txt",
        "/..%5csecret.txt",
        "/%2fetc%2fpasswd",
        "/C:%5cWindows%5cwin.ini",
        "/index.html%00.txt",
        "/%2e%2e",
        "/js/..%2f..%2fsecret.txt",
    ] {
        let r = app.get(path).send().await;
        assert!(
            r.status == StatusCode::NOT_FOUND || r.status == StatusCode::BAD_REQUEST,
            "{path} -> {} body={}",
            r.status,
            r.text
        );
        assert!(
            !r.text.contains("TOP-SECRET-OUTSIDE"),
            "leaked outside content via {path}"
        );
        assert!(
            !r.text.contains("SPA-INDEX"),
            "{path} must not fall back to index"
        );
        assert!(
            header(&r, "content-type").starts_with("application/json"),
            "{path}"
        );
    }

    // Normal files still work after the traversal attempts.
    let r = app.get("/robots.txt").send().await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.text, "User-agent: *\n");

    // Symlink escaping the web root is refused (skip when the OS does not allow symlinks).
    let leak_link = site.web.join("leak.txt");
    if symlink_file(site.parent.path().join("secret.txt"), &leak_link).is_ok() {
        let r = app.get("/leak.txt").send().await;
        assert_eq!(
            r.status,
            StatusCode::NOT_FOUND,
            "symlink escape must be 404: {}",
            r.text
        );
        assert!(!r.text.contains("TOP-SECRET-OUTSIDE"));
    }
    let leak_dir = site.web.join("leakdir");
    if symlink_dir(site.parent.path(), &leak_dir).is_ok() {
        let r = app.get("/leakdir/secret.txt").send().await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert!(!r.text.contains("TOP-SECRET-OUTSIDE"));
    }
    // A symlink whose target stays inside the root is allowed.
    let alias = site.web.join("alias.txt");
    if symlink_file(site.web.join("robots.txt"), &alias).is_ok() {
        let r = app.get("/alias.txt").send().await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text);
        assert_eq!(r.text, "User-agent: *\n");
    }
}
