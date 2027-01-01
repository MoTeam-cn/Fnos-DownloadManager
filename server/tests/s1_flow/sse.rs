use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::support::{add_uris, next_sse_event};
use crate::common::s1::Harness;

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
    for (name, value) in crate::common::s1::signature_headers(&h.access, "GET", "/api/events") {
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

#[tokio::test]
async fn sse_stream_ends_when_hub_begins_shutdown() {
    let h = Harness::new().await;
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri("/api/events")
        .header(header::AUTHORIZATION, format!("Bearer {}", h.access))
        .header(header::ACCEPT, "text/event-stream");
    for (name, value) in crate::common::s1::signature_headers(&h.access, "GET", "/api/events") {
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
    let mut body = response.into_body();
    let mut buffer = String::new();
    let snapshot = next_sse_event(&mut body, &mut buffer, "snapshot").await;
    assert_eq!(snapshot["engine"]["available"], true);
    assert_eq!(h.app.state.hub.subscriber_count(), 1);

    h.app.state.hub.begin_shutdown();
    let ended = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match body.frame().await {
                Some(Ok(frame)) => {
                    if let Ok(data) = frame.into_data() {
                        buffer.push_str(&String::from_utf8_lossy(&data));
                    }
                }
                Some(Err(_)) => return false,
                None => return true,
            }
        }
    })
    .await;
    assert_eq!(
        ended,
        Ok(true),
        "SSE stream must end promptly after begin_shutdown"
    );
    for _ in 0..20 {
        if h.app.state.hub.subscriber_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(h.app.state.hub.subscriber_count(), 0);
}
