//! Static SPA hosting, CSP/iframe headers, cache policy and path-safety tests.

mod common;

use std::path::{Path, PathBuf};

use axum::http::{Method, StatusCode};
use common::TestApp;

const INDEX_HTML: &str = r#"<!doctype html><html><head><title>MoDL SPA</title></head><body><div id="app">SPA-INDEX</div><script type="module" src="/js/app.abc12345.js"></script></body></html>"#;

struct Site {
    parent: tempfile::TempDir,
    web: PathBuf,
}

fn write_site() -> Site {
    let parent = tempfile::tempdir().expect("site parent tempdir");
    let web = parent.path().join("dist");
    std::fs::create_dir_all(web.join("js")).unwrap();
    std::fs::create_dir_all(web.join("css")).unwrap();
    std::fs::create_dir_all(web.join("assets")).unwrap();
    std::fs::create_dir_all(web.join("fonts")).unwrap();
    std::fs::write(web.join("index.html"), INDEX_HTML).unwrap();
    std::fs::write(
        web.join("js/app.abc12345.js"),
        r#"console.log("hashed-app");"#,
    )
    .unwrap();
    std::fs::write(web.join("js/plain.js"), r#"console.log("plain");"#).unwrap();
    std::fs::write(web.join("js/index-9f8e7d6c.js"), "export default 1;").unwrap();
    std::fs::write(web.join("css/app.1234abcd.css"), "body{color:#000}").unwrap();
    std::fs::write(
        web.join("favicon.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg"></svg>"#,
    )
    .unwrap();
    std::fs::write(web.join("robots.txt"), "User-agent: *\n").unwrap();
    std::fs::write(web.join("data.json"), r#"{"ok":true}"#).unwrap();
    std::fs::write(web.join("assets/logo.png"), [0x89u8, b'P', b'N', b'G']).unwrap();
    std::fs::write(web.join("fonts/inter.woff2"), [0u8; 8]).unwrap();
    std::fs::write(parent.path().join("secret.txt"), "TOP-SECRET-OUTSIDE").unwrap();
    Site { parent, web }
}

async fn app_with(web: &Path, frame_ancestors: Option<&str>) -> TestApp {
    let web = web.to_path_buf();
    let frame_ancestors = frame_ancestors.map(str::to_owned);
    TestApp::new_with(move |config| {
        config.web_dir = Some(web.clone());
        config.frame_ancestors = frame_ancestors.clone();
    })
    .await
}

fn header<'a>(response: &'a common::TestResponse, name: &str) -> &'a str {
    response
        .headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_else(|| panic!("missing header {name}; headers: {:?}", response.headers))
}

#[tokio::test]
async fn serves_index_spa_fallback_with_csp_and_no_store() {
    let site = write_site();
    let app = app_with(&site.web, None).await;

    let r = app.get("/").host("nas.local:16800").send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert!(r.text.contains("SPA-INDEX"));
    assert_eq!(header(&r, "content-type"), "text/html; charset=utf-8");
    let csp = header(&r, "content-security-policy").to_string();
    for directive in [
        "default-src 'self'",
        "script-src 'self'",
        "style-src 'self' 'unsafe-inline'",
        "img-src 'self' data:",
        "font-src 'self'",
        "connect-src 'self'",
        "object-src 'none'",
        "base-uri 'self'",
        "form-action 'self'",
        "frame-ancestors 'self' http://nas.local:* https://nas.local:*",
    ] {
        assert!(csp.contains(directive), "CSP missing {directive}: {csp}");
    }
    assert!(!csp.contains("frame-ancestors 'none'"));
    assert!(
        r.headers.get("x-frame-options").is_none(),
        "no X-Frame-Options must be sent"
    );
    assert_eq!(header(&r, "x-content-type-options"), "nosniff");
    assert_eq!(header(&r, "referrer-policy"), "no-referrer");
    let cache = header(&r, "cache-control");
    assert!(
        cache.contains("no-store") && cache.contains("no-cache"),
        "index cache: {cache}"
    );
    assert!(
        !cache.contains("immutable"),
        "index cache must not be immutable: {cache}"
    );
    r.assert_no_cookie();
    r.assert_no_cors();

    // History fallback for extension-less routes.
    for path in [
        "/downloads",
        "/settings",
        "/rpc",
        "/downloads/abc/def",
        "/deep/path/page",
        "/index.html",
    ] {
        let r = app.get(path).send().await;
        assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.text);
        assert!(r.text.contains("SPA-INDEX"), "{path}");
        assert!(
            header(&r, "content-type").starts_with("text/html"),
            "{path}"
        );
    }
    // Trailing slash on a route still falls back.
    let r = app.get("/downloads/").send().await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.text.contains("SPA-INDEX"));

    // IPv6 Host: brackets are preserved in the CSP source.
    let r = app.get("/").host("[::1]:16800").send().await;
    let csp = header(&r, "content-security-policy");
    assert!(
        csp.contains("frame-ancestors 'self' http://[::1]:* https://[::1]:*"),
        "{csp}"
    );

    // Host without a port still allows any port on that hostname.
    let r = app.get("/").host("nas.local").send().await;
    let csp = header(&r, "content-security-policy");
    assert!(
        csp.contains("http://nas.local:* https://nas.local:*"),
        "{csp}"
    );

    // No Host header: only 'self' (never a wildcard).
    let r = app.get("/").send().await;
    let csp = header(&r, "content-security-policy");
    assert!(csp.contains("frame-ancestors 'self'"), "{csp}");
    assert!(
        !csp.contains("http://") && !csp.contains("*"),
        "unexpected wildcard without Host: {csp}"
    );

    // API responses keep their own rules: no CSP, no CORS, no-store, still JSON.
    let r = app.get("/api/system").send().await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert!(r.headers.get("content-security-policy").is_none());
    assert_eq!(header(&r, "cache-control"), "no-store");
    assert_eq!(header(&r, "content-type"), "application/json");
    r.assert_no_cookie();
    r.assert_no_cors();

    // MODL_FRAME_ANCESTORS override replaces only frame-ancestors.
    let app = app_with(&site.web, Some("'self' https://fnos.example")).await;
    let r = app.get("/").host("nas.local:16800").send().await;
    let csp = header(&r, "content-security-policy");
    assert!(
        csp.contains("frame-ancestors 'self' https://fnos.example"),
        "{csp}"
    );
    assert!(!csp.contains("nas.local"), "override should win: {csp}");
    assert!(csp.contains("default-src 'self'"));
}

#[tokio::test]
async fn serves_assets_mime_cache_and_head() {
    let site = write_site();
    let app = app_with(&site.web, None).await;

    let r = app.get("/js/app.abc12345.js").send().await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.text, r#"console.log("hashed-app");"#);
    assert!(
        header(&r, "content-type").starts_with("text/javascript"),
        "{}",
        header(&r, "content-type")
    );
    assert_eq!(
        header(&r, "cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert!(header(&r, "content-security-policy").contains("default-src 'self'"));
    assert_eq!(header(&r, "x-content-type-options"), "nosniff");
    r.assert_no_cookie();
    r.assert_no_cors();

    let r = app.get("/css/app.1234abcd.css").send().await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(header(&r, "content-type").starts_with("text/css"));
    assert_eq!(
        header(&r, "cache-control"),
        "public, max-age=31536000, immutable"
    );

    let r = app.get("/js/index-9f8e7d6c.js").send().await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        header(&r, "cache-control"),
        "public, max-age=31536000, immutable"
    );

    // Un-hashed files must not be marked immutable.
    let r = app.get("/js/plain.js").send().await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.text, r#"console.log("plain");"#);
    assert_eq!(header(&r, "cache-control"), "no-cache");

    let r = app.get("/favicon.svg").send().await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(header(&r, "content-type"), "image/svg+xml");
    let r = app.get("/assets/logo.png").send().await;
    assert_eq!(header(&r, "content-type"), "image/png");
    let r = app.get("/fonts/inter.woff2").send().await;
    assert_eq!(header(&r, "content-type"), "font/woff2");
    let r = app.get("/robots.txt").send().await;
    assert!(header(&r, "content-type").starts_with("text/plain"));
    let r = app.get("/data.json").send().await;
    assert!(header(&r, "content-type").starts_with("application/json"));

    // HEAD: same metadata/headers, empty body, correct Content-Length.
    let file_len = std::fs::metadata(site.web.join("js/app.abc12345.js"))
        .unwrap()
        .len();
    let head = app.req(Method::HEAD, "/js/app.abc12345.js").send().await;
    assert_eq!(head.status, StatusCode::OK);
    assert!(
        head.text.is_empty(),
        "HEAD body must be empty, got {:?}",
        head.text
    );
    assert_eq!(header(&head, "content-length"), file_len.to_string());
    assert!(header(&head, "content-type").starts_with("text/javascript"));
    assert_eq!(
        header(&head, "cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert!(header(&head, "content-security-policy").contains("frame-ancestors"));
    head.assert_no_cookie();

    let head = app
        .req(Method::HEAD, "/downloads")
        .host("nas.local:16800")
        .send()
        .await;
    assert_eq!(head.status, StatusCode::OK);
    assert!(head.text.is_empty());
    assert!(header(&head, "content-type").starts_with("text/html"));
    assert_eq!(
        header(&head, "cache-control"),
        "no-cache, no-store, must-revalidate"
    );
    assert!(header(&head, "content-security-policy").contains("http://nas.local:*"));
}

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

#[tokio::test]
async fn web_dir_absent_or_without_index_keeps_api_only_404() {
    let app = TestApp::new().await;
    for path in ["/", "/downloads", "/index.html", "/js/app.js"] {
        let r = app.get(path).send().await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(r.error_code(), "not_found");
        assert!(header(&r, "content-type").starts_with("application/json"));
        assert!(r.headers.get("content-security-policy").is_none());
        assert_eq!(header(&r, "cache-control"), "no-store");
    }
    let r = app
        .post("/downloads")
        .json(serde_json::json!({}))
        .send()
        .await;
    assert_eq!(
        r.status,
        StatusCode::NOT_FOUND,
        "API-only mode keeps the original 404"
    );

    // A web_dir without index.html is treated as inactive.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("foo.txt"), "no index here").unwrap();
    let app = app_with(dir.path(), None).await;
    for path in ["/", "/foo.txt", "/downloads"] {
        let r = app.get(path).send().await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
        assert!(r.headers.get("content-security-policy").is_none());
    }
}

#[tokio::test]
async fn real_web_dist_smoke() {
    let dist = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web/dist");
    if !dist.join("index.html").is_file() {
        eprintln!("web/dist not built; skipping real SPA smoke");
        return;
    }
    let app = app_with(&dist, None).await;

    let index = app.get("/").host("127.0.0.1:16800").send().await;
    assert_eq!(index.status, StatusCode::OK);
    assert!(
        index.text.contains("<title>MoDL</title>"),
        "built index should be served"
    );
    assert!(header(&index, "content-type").starts_with("text/html"));
    let csp = header(&index, "content-security-policy");
    assert!(
        csp.contains("frame-ancestors 'self' http://127.0.0.1:* https://127.0.0.1:*"),
        "{csp}"
    );
    assert_eq!(
        header(&index, "cache-control"),
        "no-cache, no-store, must-revalidate"
    );
    index.assert_no_cookie();
    index.assert_no_cors();

    let route = app.get("/downloads").host("127.0.0.1:16800").send().await;
    assert_eq!(route.status, StatusCode::OK);
    assert_eq!(route.text, index.text, "SPA route must equal index.html");

    // Pick a real hashed JS chunk from the current build and request it.
    let js_name = std::fs::read_dir(dist.join("js"))
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .find(|name| name.ends_with(".js") && name.contains('.'))
        .expect("at least one built js chunk");
    let asset = app.get(&format!("/js/{js_name}")).send().await;
    assert_eq!(
        asset.status,
        StatusCode::OK,
        "asset {js_name}: {}",
        asset.text
    );
    assert!(
        asset.text.len() > 100,
        "built js chunk should be non-trivial"
    );
    assert!(header(&asset, "content-type").starts_with("text/javascript"));
    assert_eq!(
        header(&asset, "cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert!(header(&asset, "content-security-policy").contains("default-src 'self'"));

    let missing = app.get("/js/definitely-missing.js").send().await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(!missing.text.contains("<title>MoDL</title>"));

    // Real API routes on the same router are not hijacked by the SPA.
    let setup = app.get("/api/setup").send().await;
    assert_eq!(setup.status, StatusCode::OK);
    assert_eq!(setup.body["needsSetup"], true);
    assert!(setup.headers.get("content-security-policy").is_none());
    let system = app.get("/api/system").send().await;
    assert_eq!(system.status, StatusCode::UNAUTHORIZED);
    assert!(!system.text.contains("<title>MoDL</title>"));
    assert!(header(&system, "content-type").starts_with("application/json"));
    let unknown_api = app.get("/api/does-not-exist").send().await;
    assert_eq!(unknown_api.status, StatusCode::NOT_FOUND);
    assert!(!unknown_api.text.contains("<title>MoDL</title>"));
}
