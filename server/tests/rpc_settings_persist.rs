//! RPC aria2.changeGlobalOption must persist mapped settings (app_settings) after the engine
//! accepts them, so GET /api/settings and a restart see the same values.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};
use sqlx::sqlite::SqliteConnectOptions;

use common::s1::{create_token, rpc_plain, token_param, Harness};

fn manage_options(root: &str) -> (Value, String) {
    let target = std::path::Path::new(root)
        .join("rpc-downloads")
        .to_string_lossy()
        .into_owned();
    let options = json!({
        "max-concurrent-downloads": "4",
        "max-overall-download-limit": "204800",
        "split": "7",
        "max-connection-per-server": "6",
        "file-allocation": "none",
        "dir": target,
        // Unmapped safe option: must be forwarded but must not touch app_settings.
        "max-overall-upload-limit": "2048"
    });
    (options, target)
}

async fn assert_settings(
    h: &Harness,
    max_concurrent: u64,
    limit_kib: u64,
    split: u64,
    conns: u64,
    dir: &str,
) {
    let r = h.get("/api/settings").send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let settings = &r.body["settings"];
    assert_eq!(
        settings["max_concurrent"], max_concurrent,
        "settings: {}",
        r.text
    );
    assert_eq!(settings["global_download_limit"], limit_kib);
    assert_eq!(settings["split"], split);
    assert_eq!(settings["max_connection_per_server"], conns);
    assert_eq!(settings["default_dir"], dir);
    assert_eq!(
        settings["listen_port"], 16800,
        "listen_port must not be touched by RPC"
    );
    assert_eq!(
        settings["allowed_origins"],
        json!(["https://pikpak-web-8dq.pages.dev"])
    );
    let effective = &r.body["effective"];
    assert_eq!(effective["max_concurrent"], max_concurrent);
    assert_eq!(effective["global_download_limit"], limit_kib);
    assert_eq!(effective["split"], split);
    assert_eq!(effective["max_connection_per_server"], conns);
    assert_eq!(effective["default_dir"], dir);
    assert_eq!(effective["listen_port"], 16800);
    assert_eq!(r.body["restart_required"], false);
}

#[tokio::test]
async fn change_global_option_persists_mapped_settings_and_survives_reload() {
    let h = Harness::new().await;
    let root = h.root_text();
    let (_, manage) = create_token(
        &h,
        "Manager",
        &["manage"],
        std::slice::from_ref(&root),
        None,
    )
    .await;
    let (options, target) = manage_options(&root);

    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), options]),
        None,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["result"], "OK", "{}", r.text);
    assert!(r.body.get("error").is_none());
    assert!(
        std::path::Path::new(&target).is_dir(),
        "dir should be created"
    );

    // The engine (fake) received every option unchanged.
    let sent = h
        .fake
        .last_call("aria2.changeGlobalOption")
        .expect("changeGlobalOption forwarded to engine");
    let sent = sent[0].as_object().expect("options object");
    assert_eq!(sent["max-concurrent-downloads"], "4");
    assert_eq!(sent["max-overall-download-limit"], "204800");
    assert_eq!(sent["split"], "7");
    assert_eq!(sent["max-connection-per-server"], "6");
    assert_eq!(sent["file-allocation"], "none");
    assert_eq!(sent["dir"], target.as_str());
    assert_eq!(sent["max-overall-upload-limit"], "2048");

    // The settings API now reflects both saved settings and live effective values.
    assert_settings(&h, 4, 200, 7, 6, &target).await;
    let current = h.get("/api/settings").send().await;
    assert_eq!(current.body["settings"]["file_allocation"], "none");
    assert_eq!(current.body["effective"]["file_allocation"], "none");

    // The raw app_settings row has the persisted numbers (limit is KiB/s = bytes / 1024).
    let raw: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_one(&h.app.state.db)
        .await
        .expect("app_settings row after RPC change");
    let stored: Value = serde_json::from_str(&raw).expect("app_settings JSON");
    assert_eq!(stored["max_concurrent"], 4);
    assert_eq!(stored["global_download_limit"], 200);
    assert_eq!(stored["split"], 7);
    assert_eq!(stored["max_connection_per_server"], 6);
    assert_eq!(stored["file_allocation"], "none");
    assert_eq!(stored["default_dir"], target.as_str());
    assert_eq!(stored["listen_port"], 16800);

    // Simulated restart: a fresh SQLite connection reads the same row through the startup loader.
    let db_path = h.app.state.config.db_path.clone();
    let authorized = h.app.state.config.authorized_dirs.clone();
    let fresh_pool = sqlx::SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(false),
    )
    .await
    .expect("fresh pool for restart readback");
    let reloaded = modl_server::settings::load_settings(&fresh_pool, &authorized, 16800).await;
    fresh_pool.close().await;
    assert_eq!(reloaded.max_concurrent, 4);
    assert_eq!(reloaded.global_download_limit, 200);
    assert_eq!(reloaded.split, 7);
    assert_eq!(reloaded.max_connection_per_server, 6);
    assert_eq!(reloaded.file_allocation, "none");
    assert_eq!(reloaded.default_dir, target);
    assert_eq!(reloaded.listen_port, 16800);

    // A zero global limit stays 0, and unrelated RPC options do not disturb saved settings.
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([
            token_param(&manage),
            {"max-overall-download-limit": "0", "max-concurrent-downloads": "5"}
        ]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], "OK", "{}", r.text);
    assert_settings(&h, 5, 0, 7, 6, &target).await;

    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"max-overall-upload-limit": "1024"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], "OK", "{}", r.text);
    assert_settings(&h, 5, 0, 7, 6, &target).await;

    let reloaded_pool = sqlx::SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(false),
    )
    .await
    .expect("fresh pool for second reload");
    let reloaded = modl_server::settings::load_settings(&reloaded_pool, &authorized, 16800).await;
    reloaded_pool.close().await;
    assert_eq!(reloaded.max_concurrent, 5);
    assert_eq!(reloaded.global_download_limit, 0);
    assert_eq!(reloaded.split, 7);
    assert_eq!(reloaded.file_allocation, "none");
    assert_eq!(reloaded.default_dir, target);
}

#[tokio::test]
async fn change_global_option_scope_denial_and_invalid_values_leave_settings_unchanged() {
    let h = Harness::new().await;
    let root = h.root_text();
    let (_, read) = create_token(&h, "Reader", &["read"], std::slice::from_ref(&root), None).await;
    let (_, add) = create_token(&h, "Adder", &["add"], std::slice::from_ref(&root), None).await;
    let (_, control) = create_token(
        &h,
        "Controller",
        &["control"],
        std::slice::from_ref(&root),
        None,
    )
    .await;
    let (_, manage) = create_token(
        &h,
        "Manager",
        &["manage"],
        std::slice::from_ref(&root),
        None,
    )
    .await;

    let baseline = h.get("/api/settings").send().await;
    assert_eq!(baseline.status, StatusCode::OK, "{}", baseline.text);
    let baseline_settings = baseline.body["settings"].clone();
    let denied_dir = std::path::Path::new(&root).join("should-not-exist");
    let attempt = json!({
        "max-concurrent-downloads": "5",
        "max-overall-download-limit": "102400",
        "dir": denied_dir.to_string_lossy()
    });

    for (name, secret) in [("read", &read), ("add", &add), ("control", &control)] {
        let r = rpc_plain(
            &h,
            "aria2.changeGlobalOption",
            json!([token_param(secret), attempt]),
            None,
            None,
        )
        .await;
        assert_eq!(r.body["error"]["code"], -32003, "{name}: {}", r.text);
        assert_eq!(r.body["error"]["data"]["requiredScope"], "manage");
    }
    // Anonymous is unauthorized too.
    let r = rpc_plain(&h, "aria2.changeGlobalOption", json!([attempt]), None, None).await;
    assert_eq!(r.body["error"]["code"], -32001);
    assert!(
        h.fake.last_call("aria2.changeGlobalOption").is_none(),
        "denied callers must not reach the engine"
    );
    assert!(!denied_dir.exists());
    let after = h.get("/api/settings").send().await;
    assert_eq!(
        after.body["settings"], baseline_settings,
        "denied calls must not change settings"
    );

    // A manage token with an out-of-range mapped value is rejected before the engine is called.
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"max-concurrent-downloads": "6"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32602, "{}", r.text);
    assert!(
        h.fake.last_call("aria2.changeGlobalOption").is_none(),
        "invalid mapped value must be rejected before calling aria2"
    );
    assert_eq!(
        h.get("/api/settings").send().await.body["settings"],
        baseline_settings
    );

    // Invalid RPC file-allocation is rejected before the engine and persists nothing.
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"file-allocation": "posix"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32602, "{}", r.text);
    assert!(h.fake.last_call("aria2.changeGlobalOption").is_none());
    assert_eq!(
        h.get("/api/settings").send().await.body["settings"],
        baseline_settings
    );

    // Dir outside the token allowed dirs is still -32004 and persists nothing.
    let outside = h.root_dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"dir": outside.to_string_lossy()}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32004, "{}", r.text);
    assert!(h.fake.last_call("aria2.changeGlobalOption").is_none());
    assert_eq!(
        h.get("/api/settings").send().await.body["settings"],
        baseline_settings
    );

    // Sanity: the manage token itself can still change a mapped value after all denials.
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"max-concurrent-downloads": "5"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], "OK", "{}", r.text);
    let after = h.get("/api/settings").send().await;
    assert_eq!(after.body["settings"]["max_concurrent"], 5);
    assert_eq!(after.body["settings"]["default_dir"], root.as_str());
}
