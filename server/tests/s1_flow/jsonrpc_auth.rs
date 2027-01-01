use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::common::s1::{rpc_plain, send_raw, Harness};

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
    let body = serde_json::to_vec(&crate::common::s1::rpc_request(
        "aria2.getVersion",
        json!([]),
    ))
    .unwrap();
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
