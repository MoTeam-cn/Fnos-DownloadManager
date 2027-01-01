use axum::http::StatusCode;
use serde_json::json;

use crate::common::s1::Harness;
use crate::common::TestApp;

#[tokio::test]
async fn settings_patch_effective_and_restart_required() {
    let h = Harness::new().await;
    let root = h.root_text();
    let r = h.get("/api/settings").send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["authorized_dirs"], json!([root]));
    assert_eq!(r.body["settings"]["default_dir"], root.as_str());
    assert_eq!(r.body["settings"]["max_concurrent"], 2);
    assert_eq!(r.body["settings"]["file_allocation"], "falloc");
    assert_eq!(r.body["settings"]["listen_port"], 16800);
    assert_eq!(
        r.body["settings"]["allowed_origins"],
        json!(["https://pikpak-web-8dq.pages.dev"])
    );
    assert_eq!(r.body["restart_required"], false);
    assert_eq!(r.body["effective"], r.body["settings"]);
    r.assert_no_cookie();
    let system = h.get("/api/system").send().await;
    assert_eq!(system.body["engine"]["available"], true);
    assert_eq!(system.body["engine"]["status"], "running");
    assert_eq!(system.body["engine"]["version"], "1.37.0");
    assert_eq!(system.body["engine"]["restarting"], false);
    assert_eq!(system.body["engine"]["restartCount"], 0);

    let sub = h.root.join("movies");
    let sub_text = sub.to_string_lossy().into_owned();
    let r = h
        .patch("/api/settings")
        .json(json!({
            "default_dir": sub_text, "max_concurrent": 4, "global_download_limit": 100,
            "split": 3, "max_connection_per_server": 4, "file_allocation": "none", "listen_port": 17000,
            "allowed_origins": [" HTTPS://PikPak-Web-8dq.pages.dev/ ", "http://localhost:5173"]
        }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let s = &r.body["settings"];
    assert_eq!(s["default_dir"], sub_text.as_str());
    assert_eq!(s["max_concurrent"], 4);
    assert_eq!(s["global_download_limit"], 100);
    assert_eq!(s["file_allocation"], "none");
    assert_eq!(s["listen_port"], 17000);
    assert_eq!(
        s["allowed_origins"],
        json!(["https://pikpak-web-8dq.pages.dev", "http://localhost:5173"])
    );
    let e = &r.body["effective"];
    assert_eq!(e["default_dir"], sub_text.as_str());
    assert_eq!(e["max_concurrent"], 4);
    assert_eq!(e["global_download_limit"], 100);
    assert_eq!(e["split"], 3);
    assert_eq!(e["max_connection_per_server"], 4);
    assert_eq!(e["file_allocation"], "none");
    assert_eq!(e["listen_port"], 16800);
    assert_eq!(r.body["restart_required"], true);
    let opts = h
        .fake
        .last_call("aria2.changeGlobalOption")
        .expect("changeGlobalOption")
        .remove(0);
    assert_eq!(opts["max-concurrent-downloads"], "4");
    assert_eq!(opts["max-overall-download-limit"], "102400");
    assert_eq!(opts["split"], "3");
    assert_eq!(opts["max-connection-per-server"], "4");
    assert_eq!(opts["file-allocation"], "none");
    assert_eq!(opts["dir"], sub_text.as_str());

    let outside = h.root_dir.path().join("outside");
    let r = h.patch("/api/settings").json(json!({
        "max_concurrent": 6, "split": 0, "file_allocation": "posix", "listen_port": 80, "default_dir": outside.to_string_lossy()
    })).send().await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert_eq!(r.error_code(), "validation_error");
    for field in [
        "max_concurrent",
        "split",
        "file_allocation",
        "listen_port",
        "default_dir",
    ] {
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "missing {field}: {}",
            r.text
        );
    }
    let after = h.get("/api/settings").send().await;
    assert_eq!(after.body["settings"]["max_concurrent"], 4);
    assert_eq!(after.body["settings"]["file_allocation"], "none");
    assert_eq!(after.body["settings"]["default_dir"], sub_text.as_str());
}

#[tokio::test]
async fn no_authorized_dirs_is_empty_and_add_returns_422() {
    let app = TestApp::new().await;
    let tokens = app.setup_and_login().await;
    let r = app
        .get("/api/settings")
        .bearer(&tokens.access_token)
        .send()
        .await;
    assert_eq!(r.body["authorized_dirs"], json!([]));
    assert_eq!(r.body["settings"]["default_dir"], "");
    assert_eq!(r.body["restart_required"], false);
    let r = app
        .get("/api/snapshot")
        .bearer(&tokens.access_token)
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["tasks"], json!([]));
    assert_eq!(r.body["engine"]["status"], "not_configured");
    assert_eq!(r.body["engine"]["available"], false);
    let r = app
        .post("/api/tasks/uri")
        .bearer(&tokens.access_token)
        .json(json!({"urls": ["https://example.com/a.bin"]}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert_eq!(r.error_code(), "no_authorized_dir");
}
