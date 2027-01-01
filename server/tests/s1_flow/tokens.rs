use axum::http::StatusCode;
use serde_json::json;

use crate::common::s1::{rpc_plain, token_param, Harness};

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
