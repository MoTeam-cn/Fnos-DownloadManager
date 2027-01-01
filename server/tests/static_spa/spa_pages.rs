use super::*;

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
