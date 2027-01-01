use super::*;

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
