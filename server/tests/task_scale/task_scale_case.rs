use super::*;

#[tokio::test]
async fn snapshot_and_sse_first_frame_handle_600_mixed_tasks() {
    let h = Harness::new().await;
    let root = h.root_text();
    seed_scale_tasks(&h);

    // First snapshot: measure wall time including full body transfer, record bytes.
    let started = Instant::now();
    let first = tokio::time::timeout(Duration::from_secs(10), h.get("/api/snapshot").send())
        .await
        .expect("first snapshot request timed out (outer 10s)");
    let first_ms = started.elapsed().as_millis();
    assert_eq!(
        first.status,
        StatusCode::OK,
        "{}",
        first.text.get(..500).unwrap_or("")
    );
    first.assert_no_cookie();
    first.assert_no_cors();
    assert!(
        first_ms < MAX_SNAPSHOT_MS,
        "first 600-task snapshot took {first_ms} ms (limit {MAX_SNAPSHOT_MS} ms)"
    );
    let first_bytes = first.text.len();
    assert_snapshot_shape(&first.body, &root);

    // A consecutive second snapshot must also be fast and complete.
    let started = Instant::now();
    let second = tokio::time::timeout(Duration::from_secs(10), h.get("/api/snapshot").send())
        .await
        .expect("second snapshot request timed out (outer 10s)");
    let second_ms = started.elapsed().as_millis();
    assert_eq!(second.status, StatusCode::OK);
    assert!(
        second_ms < MAX_SNAPSHOT_MS,
        "second 600-task snapshot took {second_ms} ms (limit {MAX_SNAPSHOT_MS} ms)"
    );
    let second_bytes = second.text.len();
    assert_snapshot_shape(&second.body, &root);

    println!(
        "[task_scale] 600-task snapshot: first={first_ms} ms, second={second_ms} ms, \
         json_bytes={first_bytes} (second={second_bytes}), approx {:.0} B/task",
        first_bytes as f64 / TOTAL_TASKS as f64
    );
    assert!(
        first_bytes > 100_000,
        "600 serialized tasks should be well above 100 KB, got {first_bytes} B"
    );

    // SSE first frame must be a snapshot containing all 600 tasks, within the same loose bound.
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri("/api/events")
        .header(header::AUTHORIZATION, format!("Bearer {}", h.access))
        .header(header::ACCEPT, "text/event-stream");
    for (name, value) in common::s1::signature_headers(&h.access, "GET", "/api/events") {
        builder = builder.header(name, value);
    }
    let request = builder.body(Body::empty()).unwrap();
    let sse_started = Instant::now();
    let response =
        tokio::time::timeout(Duration::from_secs(10), h.app.app.clone().oneshot(request))
            .await
            .expect("SSE headers timed out (outer 10s)")
            .expect("router infallible");
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.starts_with("text/event-stream"),
        "content-type: {content_type}"
    );
    assert!(response.headers().get(header::SET_COOKIE).is_none());
    let mut body = response.into_body();
    let mut buffer = String::new();
    let (raw, snapshot) = next_sse_event(&mut body, &mut buffer, "snapshot").await;
    let sse_ms = sse_started.elapsed().as_millis();
    assert!(
        sse_ms < MAX_SNAPSHOT_MS,
        "SSE first snapshot frame took {sse_ms} ms (limit {MAX_SNAPSHOT_MS} ms)"
    );
    assert_snapshot_shape(&snapshot, &root);
    println!(
        "[task_scale] 600-task SSE first snapshot frame: {sse_ms} ms, raw_data_bytes={}",
        raw.len()
    );
    drop(body);

    // Disconnect must drop the hub subscriber promptly (poller goes idle again).
    for _ in 0..40 {
        if h.app.state.hub.subscriber_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(h.app.state.hub.subscriber_count(), 0);
}
