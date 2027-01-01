use axum::http::{Method, StatusCode};
use modl_server::auth::TokenResponse;
use serde_json::json;

use crate::common::*;

#[tokio::test]
async fn origin_guard_blocks_cross_origin_writes_without_cors() {
    let app = TestApp::new().await;
    let evil = "http://evil.example";
    let host = "127.0.0.1:16800";
    let same = "http://127.0.0.1:16800";

    // Cross-origin setup is refused and creates nothing.
    let r = app
        .post("/api/setup")
        .origin(evil)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin")
        .assert_no_cors();
    let r = app.get("/api/setup").send().await;
    assert_eq!(r.body["needsSetup"], true);

    // Reads are not Origin-gated (browsers still cannot send Bearer cross-origin without CORS).
    let r = app.get("/api/setup").origin(evil).host(host).send().await;
    r.assert_status(StatusCode::OK).assert_no_cors();

    // Same-origin setup and login work.
    let r = app
        .post("/api/setup")
        .origin(same)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::CREATED);
    let r = app
        .post("/api/auth/login")
        .origin(evil)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");
    let r = app
        .post("/api/auth/login")
        .origin(same)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);
    let t: TokenResponse = serde_json::from_value(r.body).unwrap();

    // A protected write with a valid Bearer token is still refused cross-origin; the token survives.
    let r = app
        .post("/api/auth/logout")
        .bearer(&t.access_token)
        .origin(evil)
        .host(host)
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");
    app.me(&t.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Same-origin logout succeeds.
    let r = app
        .post("/api/auth/logout")
        .bearer(&t.access_token)
        .origin(same)
        .host(host)
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // "null" Origin is never treated as same-origin.
    let r = app
        .post("/api/auth/login")
        .origin("null")
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");

    // OPTIONS preflight is not answered and no CORS headers are emitted.
    let r = app
        .req(Method::OPTIONS, "/api/auth/login")
        .origin(evil)
        .host(host)
        .header("access-control-request-method", "POST")
        .header(
            "access-control-request-headers",
            "authorization,content-type",
        )
        .send()
        .await;
    assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED);
    r.assert_no_cors();
    assert!(!r.headers.contains_key("access-control-allow-methods"));
    assert!(!r.headers.contains_key("access-control-allow-headers"));
}

#[tokio::test]
async fn configured_allowed_origins_are_accepted_for_writes() {
    let app = TestApp::new_with(|cfg| {
        cfg.allowed_origins = vec!["http://localhost:5173".to_string()];
    })
    .await;
    let dev_origin = "http://localhost:5173";
    let host = "127.0.0.1:16800";

    let r = app
        .post("/api/setup")
        .origin(dev_origin)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::CREATED);
    let r = app
        .post("/api/auth/login")
        .origin(dev_origin)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // A different origin is still refused.
    let r = app
        .post("/api/auth/login")
        .origin("http://localhost:5174")
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");
}

#[tokio::test]
async fn fnos_gateway_origin_mismatch_accepts_only_trusted_proofs() {
    let app = TestApp::new().await;
    let external = "https://demo.app.5ddd.com:37773";
    let relay_host = "localhost";

    // FN Connect 中继实测形态：Host 被改写成 localhost，Origin 还是外网入口域名。
    // 浏览器自己标记 Sec-Fetch-Site: same-origin 时，写请求不再被当成跨站。
    let r = app
        .post("/api/setup")
        .origin(external)
        .host(relay_host)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::CREATED).assert_no_cors();

    // 飞牛统一网关形态：Host 是局域网 IP，Origin 是外网域名，网关注入 X-Trim-Userid。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host("192.168.1.50:16800")
        .header("x-trim-userid", "1000")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // 常见反代：X-Forwarded-Host（可逗号列表）中任一项与 Origin 的 host:port 一致即可。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host("127.0.0.1:16800")
        .header(
            "x-forwarded-host",
            "example.invalid, demo.app.5ddd.com:37773",
        )
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // 跨站页面发来的请求带 Sec-Fetch-Site: cross-site，仍然拒绝。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host(relay_host)
        .header("sec-fetch-site", "cross-site")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");

    // 既不同源、也没有任何网关同源证明时，继续按原来的严格规则拒绝。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host(relay_host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");

    // 空 X-Trim-Userid 不算网关证明。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host("192.168.1.50:16800")
        .header("x-trim-userid", "   ")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");

    // Origin: null 即使带 same-origin 也不豁免。
    let r = app
        .post("/api/auth/login")
        .origin("null")
        .host(relay_host)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");
}
