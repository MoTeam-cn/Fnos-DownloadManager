mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use common::fake_aria2::INTERNAL_SECRET;
use common::s1::{create_token, rpc_plain, send_raw, token_param, Harness};
use common::TestApp;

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

#[tokio::test]
async fn token_lifecycle_rotation_disable_audit_and_one_time_secret() {
    let h = Harness::new().await;
    let root = h.root_text();
    let r = h
        .post("/api/tokens")
        .json(json!({
            "name": "", "scopes": ["bogus"],
            "allowed_dirs": [h.root_dir.path().join("outside").to_string_lossy()],
            "expires_at": "2020-01-01T00:00:00Z"
        }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    for field in ["name", "scopes", "allowed_dirs", "expires_at"] {
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "missing {field}: {}",
            r.text
        );
    }
    let r = h.post("/api/tokens").json(json!({
        "name": "PikPakWeb", "scopes": ["read", "add"], "allowed_dirs": [root], "expires_at": null
    })).send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let id = r.body["token"]["id"].as_str().unwrap().to_string();
    let secret = r.body["secret"].as_str().unwrap().to_string();
    assert!(secret.starts_with("mdl_"));
    assert_eq!(secret.len(), 47);
    assert_eq!(r.body["token"]["token_prefix"], secret[..8]);
    assert_eq!(r.body["token"]["scopes"], json!(["read", "add"]));
    assert_eq!(r.body["token"]["allowed_dirs"], json!([root]));
    assert!(r.body["token"]["last_used_at"].is_null());
    assert_eq!(r.body["token"]["disabled"], false);
    let hash: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM api_tokens WHERE id = ?")
        .bind(&id)
        .fetch_one(&h.app.state.db)
        .await
        .unwrap();
    assert_eq!(hash.len(), 32);
    assert!(!String::from_utf8_lossy(&hash).contains(&secret));

    let listed = h.get("/api/tokens").send().await;
    assert_eq!(listed.body["tokens"].as_array().unwrap().len(), 1);
    assert!(listed.body["tokens"][0].get("secret").is_none());
    assert_eq!(listed.body["activity"][0]["kind"], "token");
    assert_eq!(listed.body["activity"][0]["outcome"], "ok");
    assert_eq!(listed.body["activity"][0]["method"], "token.create");
    assert_eq!(listed.body["activity"][0]["token_name"], "PikPakWeb");
    assert_eq!(listed.body["activity"][0]["ip"], "127.0.0.1");

    let r = h
        .post(&format!("/api/tokens/{id}/rotate"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let new_secret = r.body["secret"].as_str().unwrap().to_string();
    assert_ne!(new_secret, secret);
    assert_eq!(r.body["token"]["token_prefix"], new_secret[..8]);
    let old = rpc_plain(
        &h,
        "aria2.getVersion",
        json!([token_param(&secret)]),
        None,
        None,
    )
    .await;
    assert_eq!(old.body["error"]["code"], -32001);
    let ok = rpc_plain(
        &h,
        "aria2.getVersion",
        json!([token_param(&new_secret)]),
        None,
        None,
    )
    .await;
    assert_eq!(ok.body["result"]["version"], "1.37.0");
    let listed = h.get("/api/tokens").send().await;
    assert!(listed.body["tokens"][0]["last_used_at"].is_string());
    assert_eq!(listed.body["tokens"][0]["last_used_ip"], "127.0.0.1");

    let r = h
        .patch(&format!("/api/tokens/{id}"))
        .json(json!({"disabled": true}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["disabled"], true);
    let denied = rpc_plain(
        &h,
        "aria2.getVersion",
        json!([token_param(&new_secret)]),
        None,
        None,
    )
    .await;
    assert_eq!(denied.body["error"]["code"], -32002);
    let rotate_disabled = h
        .post(&format!("/api/tokens/{id}/rotate"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(rotate_disabled.status, StatusCode::CONFLICT);
    assert_eq!(rotate_disabled.error_code(), "token_disabled");
    let listed = h.get("/api/tokens").send().await;
    let activity = listed.body["activity"].as_array().unwrap();
    assert!(activity.iter().any(|e| e["kind"] == "rpc"
        && e["outcome"] == "denied"
        && e["method"] == "aria2.getVersion"
        && e["token_name"] == "PikPakWeb"
        && e["note"].as_str().unwrap().contains("token disabled")));
    let r = h
        .patch(&format!("/api/tokens/{id}"))
        .json(json!({"disabled": false}))
        .send()
        .await;
    assert_eq!(r.body["disabled"], false);
    let ok = rpc_plain(
        &h,
        "aria2.getVersion",
        json!([token_param(&new_secret)]),
        None,
        None,
    )
    .await;
    assert_eq!(ok.body["result"]["version"], "1.37.0");

    let r = h.delete(&format!("/api/tokens/{id}")).send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert!(
        r.body.is_null(),
        "delete token should have an empty envelope data: {}",
        r.text
    );
    assert_eq!(r.envelope.as_ref().unwrap()["errno"], 0);
    let r = h
        .post(&format!("/api/tokens/{id}/rotate"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.error_code(), "token_not_found");
    let r = h.delete(&format!("/api/tokens/{id}")).send().await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let listed = h.get("/api/tokens").send().await;
    assert_eq!(listed.body["tokens"], json!([]));
    let methods: Vec<&str> = listed.body["activity"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["method"].as_str())
        .collect();
    for expected in [
        "token.create",
        "token.rotate",
        "token.disable",
        "token.enable",
        "token.delete",
    ] {
        assert!(
            methods.contains(&expected),
            "missing audit {expected}: {methods:?}"
        );
    }
}

#[tokio::test]
async fn jsonrpc_cors_anonymous_and_token_auth_errors() {
    let h = Harness::new().await;
    let allowed = "https://pikpak-web-8dq.pages.dev";
    let r = rpc_plain(&h, "aria2.getVersion", json!([]), None, Some(allowed)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["result"]["version"], "1.37.0");
    assert_eq!(
        r.headers.get("access-control-allow-origin").unwrap(),
        allowed
    );
    assert!(r.headers.get("set-cookie").is_none());
    let r = rpc_plain(
        &h,
        "aria2.getVersion",
        json!([]),
        None,
        Some("https://evil.example"),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(r.headers.get("access-control-allow-origin").is_none());
    let r = send_raw(
        &h.app.app,
        Method::OPTIONS,
        "/jsonrpc",
        &[
            ("origin", allowed),
            ("access-control-request-method", "POST"),
            (
                "access-control-request-headers",
                "content-type, authorization",
            ),
        ],
        vec![],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.text);
    assert_eq!(
        r.headers.get("access-control-allow-origin").unwrap(),
        allowed
    );
    assert!(r
        .headers
        .get("access-control-allow-methods")
        .unwrap()
        .to_str()
        .unwrap()
        .contains("POST"));
    assert!(r
        .headers
        .get("access-control-allow-headers")
        .unwrap()
        .to_str()
        .unwrap()
        .to_ascii_lowercase()
        .contains("authorization"));
    let denied = send_raw(
        &h.app.app,
        Method::OPTIONS,
        "/jsonrpc",
        &[
            ("origin", "https://evil.example"),
            ("access-control-request-method", "POST"),
        ],
        vec![],
        None,
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    assert!(denied.headers.get("access-control-allow-origin").is_none());

    let r = rpc_plain(&h, "aria2.tellActive", json!([]), None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["error"]["code"], -32001);
    let body = serde_json::to_vec(&common::s1::rpc_request("aria2.getVersion", json!([]))).unwrap();
    let r = send_raw(
        &h.app.app,
        Method::POST,
        "/jsonrpc",
        &[("content-type", "application/json")],
        body,
        None,
    )
    .await;
    assert_eq!(r.body["result"]["version"], "1.37.0");
    let r = send_raw(
        &h.app.app,
        Method::POST,
        "/jsonrpc",
        &[("content-type", "text/plain")],
        b"{not json".to_vec(),
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32700);
    let r = rpc_plain(&h, "aria2.tellActive", json!("not-an-array"), None, None).await;
    assert_eq!(r.body["error"]["code"], -32600);
    let listed = h.get("/api/tokens").send().await;
    assert!(listed.body["activity"].as_array().unwrap().iter().any(|e| {
        e["kind"] == "rpc"
            && e["outcome"] == "denied"
            && e["method"] == "aria2.tellActive"
            && e["token_name"].is_null()
            && e["note"].as_str().unwrap().contains("unauthorized")
    }));
}

#[tokio::test]
async fn jsonrpc_scopes_dirs_scrub_hidden_and_multicall() {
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
    let narrow_dir = h.root.join("only").to_string_lossy().into_owned();
    let (_, narrow) = create_token(
        &h,
        "Narrow",
        &["add"],
        std::slice::from_ref(&narrow_dir),
        None,
    )
    .await;

    let r = rpc_plain(
        &h,
        "aria2.tellActive",
        json!([token_param(&read)]),
        None,
        None,
    )
    .await;
    assert!(r.body["result"].is_array(), "{}", r.text);
    let r = rpc_plain(&h, "aria2.getGlobalOption", json!([]), Some(&read), None).await;
    assert!(!r.text.contains(INTERNAL_SECRET));
    let options = r.body["result"].as_object().expect("options object");
    for key in [
        "dir",
        "max-concurrent-downloads",
        "split",
        "max-connection-per-server",
        "min-split-size",
        "user-agent",
    ] {
        assert!(options.contains_key(key), "missing {key}");
    }
    for key in [
        "rpc-secret",
        "rpc-listen-port",
        "save-session",
        "input-file",
        "http-proxy",
        "all-proxy",
        "dht-file-path",
        "log",
    ] {
        assert!(!options.contains_key(key), "leaked {key}");
    }

    let r = rpc_plain(
        &h,
        "aria2.addUri",
        json!([token_param(&read), ["https://example.com/x.bin"], {"dir": root}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32003);
    assert_eq!(r.body["error"]["data"]["requiredScope"], "add");
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&add), {"max-concurrent-downloads": "2"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["data"]["requiredScope"], "manage");

    let sub = h.root.join("from-rpc");
    let sub_text = sub.to_string_lossy().into_owned();
    let r = rpc_plain(&h, "aria2.addUri", json!([token_param(&add), ["https://example.com/rpc.bin"],
        {"dir": sub_text, "out": "rpc.bin", "split": "8", "max-connection-per-server": "8", "min-split-size": "1M", "user-agent": "PikPakWeb/1.0"}]), None, None).await;
    let gid = r.body["result"].as_str().expect("gid").to_string();
    assert!(sub.is_dir());
    let options = h.fake.last_call("aria2.addUri").unwrap()[1].clone();
    assert_eq!(options["dir"], sub_text.as_str());
    assert_eq!(options["out"], "rpc.bin");
    assert_eq!(options["split"], "8");

    let outside = h.root_dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    for bad_dir in [
        outside.to_string_lossy().into_owned(),
        format!("{root}-evil"),
        format!("{root}/../evil"),
    ] {
        let before = h.fake.task_count();
        let r = rpc_plain(
            &h,
            "aria2.addUri",
            json!([token_param(&add), ["https://example.com/bad.bin"], {"dir": bad_dir}]),
            None,
            None,
        )
        .await;
        assert_eq!(r.body["error"]["code"], -32004, "{}", r.text);
        assert_eq!(h.fake.task_count(), before);
    }
    let r = rpc_plain(
        &h,
        "aria2.addUri",
        json!([token_param(&narrow), ["https://example.com/n.bin"], {"dir": root}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32004);
    let r = rpc_plain(&h, "aria2.addUri", json!([token_param(&narrow), ["https://example.com/n.bin"], {"dir": format!("{narrow_dir}/sub")}]), None, None).await;
    assert!(r.body["result"].is_string(), "{}", r.text);
    let r = rpc_plain(
        &h,
        "aria2.addUri",
        json!([token_param(&add), ["https://example.com/default.bin"], {}]),
        None,
        None,
    )
    .await;
    assert!(r.body["result"].is_string(), "{}", r.text);
    assert_eq!(
        h.fake.last_call("aria2.addUri").unwrap()[1]["dir"],
        root.as_str()
    );
    let r = rpc_plain(
        &h,
        "aria2.addUri",
        json!([token_param(&add), "not-an-array"]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32602);
    let r = rpc_plain(&h, "aria2.addUri", json!([token_param(&add), ["https://example.com/x"], {"out": "../escape.bin", "dir": root}]), None, None).await;
    assert_eq!(r.body["error"]["code"], -32602);

    for hidden in ["aria2.shutdown", "aria2.forceShutdown"] {
        let r = rpc_plain(&h, hidden, json!([token_param(&control)]), None, None).await;
        assert_eq!(r.body["error"]["code"], -32601, "{hidden}: {}", r.text);
    }
    let r = rpc_plain(
        &h,
        "aria2.bogusMethod",
        json!([token_param(&read)]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32601);
    let r = rpc_plain(
        &h,
        "aria2.pause",
        json!([token_param(&control), gid]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], json!(gid), "{}", r.text);
    let r = rpc_plain(
        &h,
        "aria2.pause",
        json!([token_param(&read), gid]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32003);
    let r = rpc_plain(
        &h,
        "aria2.unpause",
        json!([token_param(&control), gid]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], json!(gid));

    for forbidden in [
        json!({"rpc-secret": "hack"}),
        json!({"save-session": "C:/evil"}),
        json!({"input-file": "C:/evil"}),
    ] {
        let r = rpc_plain(
            &h,
            "aria2.changeGlobalOption",
            json!([token_param(&manage), forbidden]),
            None,
            None,
        )
        .await;
        assert_eq!(r.body["error"]["code"], -32602, "{}", r.text);
    }
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"dir": outside.to_string_lossy()}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32004);
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"max-concurrent-downloads": "3"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], json!("OK"), "{}", r.text);
    let settings = h.get("/api/settings").send().await;
    assert_eq!(settings.body["effective"]["max_concurrent"], 3);
    let managed = h.root.join("managed");
    let managed_text = managed.to_string_lossy().into_owned();
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"dir": managed_text}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], json!("OK"), "{}", r.text);
    assert!(managed.is_dir());
    let settings = h.get("/api/settings").send().await;
    assert_eq!(
        settings.body["effective"]["default_dir"],
        managed_text.as_str()
    );

    let r = rpc_plain(
        &h,
        "aria2.changeOption",
        json!([token_param(&manage), gid, {"dir": outside.to_string_lossy()}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32004);
    let r = rpc_plain(
        &h,
        "aria2.changeOption",
        json!([token_param(&manage), gid, {"rpc-secret": "x"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32602);
    let r = rpc_plain(
        &h,
        "aria2.getOption",
        json!([token_param(&read), gid]),
        None,
        None,
    )
    .await;
    let option = r.body["result"].as_object().expect("getOption object");
    assert!(
        option.contains_key("dir")
            && !option.contains_key("rpc-secret")
            && !option.contains_key("http-proxy")
    );

    let multicall = json!([[
        {"methodName": "aria2.tellActive", "params": []},
        {"methodName": "aria2.addUri", "params": [["https://example.com/mc.bin"], {}]},
        {"methodName": "aria2.shutdown", "params": []},
        {"methodName": "aria2.getVersion", "params": []}
    ]]);
    let r = rpc_plain(&h, "system.multicall", multicall, Some(&read), None).await;
    let result = r.body["result"].as_array().expect("multicall result array");
    assert_eq!(result.len(), 4);
    assert!(
        result[0].is_array() && result[0][0].is_array(),
        "tellActive slot: {}",
        result[0]
    );
    assert_eq!(result[1]["error"]["code"], -32003);
    assert_eq!(result[1]["error"]["data"]["requiredScope"], "add");
    assert_eq!(result[2]["error"]["code"], -32601);
    assert_eq!(result[3][0]["version"], "1.37.0");
    let per_subcall = json!([[
        {"methodName": "aria2.tellActive", "params": [token_param(&read)]},
        {"methodName": "aria2.tellActive", "params": []}
    ]]);
    let r = rpc_plain(&h, "system.multicall", per_subcall, None, None).await;
    let result = r.body["result"].as_array().expect("multicall result array");
    assert!(result[0][0].is_array(), "{}", result[0]);
    assert_eq!(result[1]["error"]["code"], -32001);

    let listed = h.get("/api/tokens").send().await;
    let activity = listed.body["activity"].as_array().unwrap();
    let has = |method: &str, outcome: &str, token: &str, note: &str| {
        activity.iter().any(|e| {
            e["kind"] == "rpc"
                && e["method"] == method
                && e["outcome"] == outcome
                && e["token_name"] == token
                && e["note"].as_str().unwrap_or("").contains(note)
        })
    };
    assert!(has(
        "aria2.addUri",
        "denied",
        "Reader",
        "requires scope add"
    ));
    assert!(has(
        "aria2.addUri",
        "denied",
        "Adder",
        "directory not allowed"
    ));
    assert!(has(
        "aria2.shutdown",
        "error",
        "Controller",
        "method not found"
    ));
    assert!(has("aria2.getGlobalOption", "ok", "Reader", ""));
}

fn multipart_body(boundary: &str, file_name: Option<&str>, data: &[u8], dir: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    if let Some(name) = file_name {
        out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/x-bittorrent\r\n\r\n").as_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"dir\"\r\n\r\n{dir}\r\n")
            .as_bytes(),
    );
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

async fn add_uris(
    h: &Harness,
    urls: &[&str],
    dir: Option<&str>,
    options: Option<Value>,
) -> common::TestResponse {
    let mut body = json!({ "urls": urls });
    if let Some(dir) = dir {
        body["dir"] = json!(dir);
    }
    if let Some(options) = options {
        body["options"] = options;
    }
    h.post("/api/tasks/uri").json(body).send().await
}

fn task_by_gid<'a>(body: &'a Value, gid: &str) -> &'a Value {
    body["tasks"]
        .as_array()
        .expect("tasks array")
        .iter()
        .find(|task| task["gid"] == gid)
        .unwrap_or_else(|| panic!("task {gid} missing from snapshot: {body}"))
}

#[tokio::test]
async fn tasks_rest_flow_validation_retry_delete_and_torrent() {
    let h = Harness::new().await;
    let root = h.root_text();
    let snap = h.get("/api/snapshot").send().await;
    assert_eq!(snap.body["tasks"], json!([]));
    assert_eq!(snap.body["engine"]["available"], true);
    assert!(snap.body["serverTime"].is_string());

    let r = add_uris(
        &h,
        &["https://example.com/x.bin"],
        Some("relative/path"),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert!(matches!(r.error_code(), "invalid_dir" | "dir_not_allowed"));

    let r = add_uris(
        &h,
        &[
            "https://example.com/movie.bin",
            "ftp://example.com/archive.tar",
            "magnet:?xt=urn:btih:abcdef0123456789&dn=movie",
            "not-a-url",
            "magnet:?dn=missing-xt",
        ],
        Some(&root),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let outcomes = r.body.as_array().expect("AddUriOutcome[]");
    assert_eq!(outcomes.len(), 5);
    let find = |input: &str| {
        outcomes
            .iter()
            .find(|o| o["input"] == input)
            .unwrap_or_else(|| panic!("no outcome for {input}"))
    };
    let movie = find("https://example.com/movie.bin");
    assert_eq!(movie["ok"], true);
    let movie_gid = movie["gid"].as_str().unwrap().to_string();
    assert_eq!(movie["task"]["name"], "movie.bin");
    assert_eq!(movie["task"]["kind"], "http");
    assert_eq!(movie["task"]["status"], "active");
    assert_eq!(movie["task"]["totalBytes"], 1000);
    assert_eq!(movie["task"]["dir"], root.as_str());
    assert_eq!(
        movie["task"]["uris"],
        json!(["https://example.com/movie.bin"])
    );
    assert!(movie["task"]["addedAt"].is_string());
    assert_eq!(movie["task"]["filesCount"], 1);
    assert_eq!(movie["task"]["files"][0]["name"], "movie.bin");
    let ftp = find("ftp://example.com/archive.tar");
    let ftp_gid = ftp["gid"].as_str().unwrap().to_string();
    assert_eq!(ftp["task"]["kind"], "ftp");
    let magnet = find("magnet:?xt=urn:btih:abcdef0123456789&dn=movie");
    let magnet_gid = magnet["gid"].as_str().unwrap().to_string();
    assert_eq!(magnet["task"]["kind"], "magnet");
    assert_eq!(magnet["task"]["metaPending"], true);
    assert_eq!(magnet["task"]["name"], "");
    assert_eq!(magnet["task"]["filesCount"], 0);
    for bad in ["not-a-url", "magnet:?dn=missing-xt"] {
        assert_eq!(find(bad)["ok"], false);
        assert_eq!(find(bad)["error"]["code"], "unsupported_url");
    }
    assert_eq!(h.fake.task_count(), 3);

    let extra_dir = h.root.join("sub dir");
    let extra_text = extra_dir.to_string_lossy().into_owned();
    let r = add_uris(&h, &["https://example.com/opt.bin"], Some(&extra_text),
        Some(json!({"split": 3, "max_connection_per_server": 2, "max_download_limit": 100, "user_agent": "UA/1"}))).await;
    assert_eq!(r.body[0]["ok"], true, "{}", r.text);
    assert!(extra_dir.is_dir());
    let options = h.fake.last_call("aria2.addUri").unwrap()[1].clone();
    assert_eq!(options["dir"], extra_text.as_str());
    assert_eq!(options["split"], "3");
    assert_eq!(options["max-connection-per-server"], "2");
    assert_eq!(options["max-download-limit"], "102400");
    assert_eq!(options["user-agent"], "UA/1");
    let r = add_uris(
        &h,
        &["https://example.com/x.bin"],
        Some(&root),
        Some(json!({"split": 99})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body["error"]["fields"]["options.split"].is_string());

    let snap = h.get("/api/snapshot").send().await;
    assert_eq!(snap.body["tasks"].as_array().unwrap().len(), 4);
    assert_eq!(task_by_gid(&snap.body, &movie_gid)["name"], "movie.bin");
    assert_eq!(task_by_gid(&snap.body, &magnet_gid)["metaPending"], true);
    let r = h.get(&format!("/api/tasks/{movie_gid}")).send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["gid"], movie_gid.as_str());
    let r = h.get("/api/tasks/does-not-exist").send().await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.error_code(), "task_not_found");

    let r = h
        .post(&format!("/api/tasks/{movie_gid}/pause"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(
        h.get(&format!("/api/tasks/{movie_gid}")).send().await.body["status"],
        "paused"
    );
    let r = h
        .post(&format!("/api/tasks/{movie_gid}/pause"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.error_code(), "task_state_conflict");
    let r = h
        .post(&format!("/api/tasks/{movie_gid}/unpause"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let r = h
        .post(&format!("/api/tasks/{movie_gid}/unpause"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);

    let r = h.post("/api/tasks/pause-all").json(json!({})).send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let snap = h.get("/api/snapshot").send().await;
    assert!(snap.body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["status"] == "paused"));
    let r = h
        .post("/api/tasks/unpause-all")
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let snap = h.get("/api/snapshot").send().await;
    assert!(snap.body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["status"] == "active"));

    let r = h
        .post(&format!("/api/tasks/{ftp_gid}/retry"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.text);
    h.fake.set_error(&ftp_gid, 3, "Resource not found");
    let r = h
        .post(&format!("/api/tasks/{ftp_gid}/retry"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let new_gid = r.body["gid"].as_str().expect("retry gid").to_string();
    assert_ne!(new_gid, ftp_gid);
    let snap = h.get("/api/snapshot").send().await;
    assert!(!snap.body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["gid"] == ftp_gid.as_str()));
    let retried = task_by_gid(&snap.body, &new_gid);
    assert_eq!(retried["status"], "active");
    assert_eq!(retried["kind"], "ftp");
    assert_eq!(retried["uris"], json!(["ftp://example.com/archive.tar"]));

    let boundary = "----modl-test-boundary";
    let body = multipart_body(
        boundary,
        Some("test.torrent"),
        b"d4:infod4:name4:teste",
        &root,
    );
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let r = send_raw(
        &h.app.app,
        Method::POST,
        "/api/tasks/torrent",
        &[("content-type", content_type.as_str())],
        body,
        Some(&h.access),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["ok"], true, "{}", r.text);
    assert_eq!(r.body["file_name"], "test.torrent");
    assert_eq!(r.body["task"]["kind"], "torrent");
    let torrent_gid = r.body["gid"].as_str().unwrap().to_string();
    let snap = h.get("/api/snapshot").send().await;
    let torrent = task_by_gid(&snap.body, &torrent_gid);
    assert_eq!(torrent["name"], "torrent-task");
    assert_eq!(torrent["filesCount"], 1);

    let body = multipart_body(boundary, Some("notes.txt"), b"hello", &root);
    let r = send_raw(
        &h.app.app,
        Method::POST,
        "/api/tasks/torrent",
        &[("content-type", content_type.as_str())],
        body,
        Some(&h.access),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["ok"], false);
    assert_eq!(r.body["error"]["code"], "invalid_torrent");
    let body = multipart_body(boundary, None, b"", &root);
    let r = send_raw(
        &h.app.app,
        Method::POST,
        "/api/tasks/torrent",
        &[("content-type", content_type.as_str())],
        body,
        Some(&h.access),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.error_code(), "validation_error");

    let movie_file = h.root.join("movie.bin");
    let keep_file = h.root.join("keep.txt");
    std::fs::write(&movie_file, b"movie").unwrap();
    std::fs::write(&keep_file, b"keep").unwrap();
    let r = h
        .delete(&format!("/api/tasks/{movie_gid}?deleteFiles=true"))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert!(!movie_file.exists());
    assert!(keep_file.exists());
    let snap = h.get("/api/snapshot").send().await;
    assert!(!snap.body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["gid"] == movie_gid.as_str()));

    let outside_file = h.root_dir.path().join("outside-secret.txt");
    std::fs::write(&outside_file, b"secret").unwrap();
    h.fake.set_task_files(
        &magnet_gid,
        &root,
        &[outside_file.to_string_lossy().into_owned()],
    );
    let r = h
        .delete(&format!("/api/tasks/{magnet_gid}?deleteFiles=true"))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.text);
    assert_eq!(r.error_code(), "delete_files_unsafe");
    assert!(outside_file.exists());
    let snap = h.get("/api/snapshot").send().await;
    assert!(snap.body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["gid"] == magnet_gid.as_str()));

    let r = add_uris(&h, &["https://example.com/keepme.bin"], Some(&root), None).await;
    let keep_gid = r.body[0]["gid"].as_str().unwrap().to_string();
    let keepme = h.root.join("keepme.bin");
    std::fs::write(&keepme, b"keepme").unwrap();
    let r = h
        .post("/api/tasks/bulk")
        .json(json!({"action": "remove", "gids": [keep_gid]}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body[0]["ok"], true);
    assert!(keepme.exists(), "remove without deleteFiles keeps the file");

    let r = add_uris(&h, &["https://example.com/bulkdel.bin"], Some(&root), None).await;
    let bulkdel_gid = r.body[0]["gid"].as_str().unwrap().to_string();
    let bulkdel = h.root.join("bulkdel.bin");
    std::fs::write(&bulkdel, b"bye").unwrap();
    let r = h
        .post("/api/tasks/bulk")
        .json(json!({"action": "delete", "gids": [bulkdel_gid, "missing-gid"]}))
        .send()
        .await;
    let outcomes = r.body.as_array().expect("BulkOutcome[]");
    assert_eq!(outcomes[0]["ok"], true);
    assert_eq!(outcomes[1]["ok"], false);
    assert!(outcomes[1]["message"].is_string());
    assert!(!bulkdel.exists(), "bulk delete removes the task file");
    let r = h
        .post("/api/tasks/bulk")
        .json(json!({"action": "explode", "gids": [new_gid]}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

fn pop_sse_frame(buffer: &mut String) -> Option<String> {
    let crlf = buffer.find("\r\n\r\n");
    let lf = buffer.find("\n\n");
    let (index, length) = match (crlf, lf) {
        (Some(a), Some(b)) if a < b => (a, 4),
        (Some(a), None) => (a, 4),
        (Some(_), Some(b)) => (b, 2),
        (None, Some(b)) => (b, 2),
        (None, None) => return None,
    };
    let frame = buffer[..index].to_string();
    buffer.drain(..index + length);
    Some(frame)
}

fn sse_frame_data(frame: &str, expected: &str) -> Option<String> {
    let mut event = "message";
    let mut data: Vec<&str> = Vec::new();
    for line in frame.lines() {
        if let Some(rest) = line.strip_prefix("event:") {
            event = rest.trim();
        } else if let Some(rest) = line.strip_prefix("data:") {
            data.push(rest.trim_start());
        }
    }
    if event == expected && !data.is_empty() {
        Some(data.join("\n"))
    } else {
        None
    }
}

async fn next_sse_event(body: &mut Body, buffer: &mut String, expected: &str) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(frame) = pop_sse_frame(buffer) {
            if let Some(data) = sse_frame_data(&frame, expected) {
                return serde_json::from_str(&data).unwrap_or(Value::Null);
            }
            continue;
        }
        let frame = tokio::time::timeout_at(deadline, body.frame())
            .await
            .expect("timed out waiting for SSE event")
            .expect("SSE stream ended")
            .expect("SSE frame error");
        if let Ok(data) = frame.into_data() {
            buffer.push_str(&String::from_utf8_lossy(&data));
        }
    }
}

#[tokio::test]
async fn sse_snapshot_then_delta_and_auth_required() {
    let h = Harness::new().await;
    let root = h.root_text();
    let r = h.app.get("/api/events").send().await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.error_code(), "invalid_token");
    let r = add_uris(&h, &["https://example.com/first.bin"], Some(&root), None).await;
    let first_gid = r.body[0]["gid"].as_str().unwrap().to_string();
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri("/api/events")
        .header(header::AUTHORIZATION, format!("Bearer {}", h.access))
        .header(header::ACCEPT, "text/event-stream");
    for (name, value) in common::s1::signature_headers(&h.access, "GET", "/api/events") {
        builder = builder.header(name, value);
    }
    let request = builder.body(Body::empty()).unwrap();
    let response = h
        .app
        .app
        .clone()
        .oneshot(request)
        .await
        .expect("router infallible");
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.starts_with("text/event-stream"),
        "content-type: {content_type}"
    );
    let mut body = response.into_body();
    let mut buffer = String::new();
    let snapshot = next_sse_event(&mut body, &mut buffer, "snapshot").await;
    assert_eq!(snapshot["engine"]["available"], true);
    assert!(snapshot["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["gid"] == first_gid.as_str()));

    let r = add_uris(&h, &["https://example.com/second.bin"], Some(&root), None).await;
    let second_gid = r.body[0]["gid"].as_str().unwrap().to_string();
    let mut saw_upsert = false;
    let mut saw_stats = false;
    for _ in 0..8 {
        let delta = next_sse_event(&mut body, &mut buffer, "delta").await;
        if delta["upsert"]
            .as_array()
            .map(|items| items.iter().any(|t| t["gid"] == second_gid.as_str()))
            .unwrap_or(false)
        {
            saw_upsert = true;
            saw_stats = delta["stats"].is_object() && delta["engine"].is_object();
            break;
        }
    }
    assert!(saw_upsert, "never received a delta upserting the new task");
    assert!(saw_stats, "delta should include engine + stats");
    let r = h.delete(&format!("/api/tasks/{second_gid}")).send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let mut saw_remove = false;
    for _ in 0..8 {
        let delta = next_sse_event(&mut body, &mut buffer, "delta").await;
        if delta["remove"]
            .as_array()
            .map(|items| items.iter().any(|g| g == second_gid.as_str()))
            .unwrap_or(false)
        {
            saw_remove = true;
            break;
        }
    }
    assert!(
        saw_remove,
        "never received a delta removing the deleted task"
    );
    drop(body);
    for _ in 0..20 {
        if h.app.state.hub.subscriber_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(h.app.state.hub.subscriber_count(), 0);
}
