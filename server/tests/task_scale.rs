//! 600-task scale/stress test against the in-process fake aria2.
//!
//! Seeds 600 tasks in mixed states directly into FakeAria2 (300 active, 150 waiting,
//! 100 paused, 30 complete, 20 error), then measures GET /api/snapshot and the first SSE
//! snapshot frame. No real aria2 subprocess is started.

mod common;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use common::s1::Harness;

const TOTAL_TASKS: usize = 600;
const EXPECTED: [(&str, usize); 5] = [
    ("active", 300),
    ("waiting", 150),
    ("paused", 100),
    ("complete", 30),
    ("error", 20),
];
/// Loose upper bound per request/snapshot: generous to avoid CI jitter flakes while still
/// catching pathological O(n^2) / per-task RPC behaviour.
const MAX_SNAPSHOT_MS: u128 = 5_000;

fn make_raw_task(index: usize, gid: &str, status: &str, dir: &str) -> Value {
    let total = (index as u64 + 1) * 7_168;
    let completed = match status {
        "active" => total / 2,
        "paused" => total / 3,
        "complete" => total,
        _ => 0,
    };
    let speed = if status == "active" {
        128 * (index as u64 % 17 + 1)
    } else {
        0
    };
    let name = format!("scale-{index:04}.bin");
    let path = format!("{}/{}", dir.trim_end_matches(['/', '\\']), name);
    let uri = format!("https://example.com/scale/{name}");
    let mut task = json!({
        "gid": gid,
        "status": status,
        "totalLength": total.to_string(),
        "completedLength": completed.to_string(),
        "downloadSpeed": speed.to_string(),
        "uploadSpeed": "0",
        "connections": if status == "active" { "4" } else { "0" },
        "dir": dir,
        "files": [{
            "index": "1",
            "path": path,
            "length": total.to_string(),
            "completedLength": completed.to_string()
        }],
        "uris": [{ "uri": uri, "status": "used" }],
        "errorCode": "0",
        "errorMessage": ""
    });
    if status == "error" {
        task["errorCode"] = json!("3");
        task["errorMessage"] = json!(format!("simulated aria2 error for task {index}"));
    }
    task
}

/// Inject 600 mixed-state tasks straight into the fake aria2 task list (no RPC round-trips).
fn seed_scale_tasks(h: &Harness) {
    let root = h.root_text();
    h.fake.with_state(|state| {
        state.tasks.clear();
        let mut index = 0usize;
        for (status, count) in EXPECTED {
            for _ in 0..count {
                let gid = format!("scale-{index:04}");
                state.tasks.push(make_raw_task(index, &gid, status, &root));
                index += 1;
            }
        }
        assert_eq!(index, TOTAL_TASKS);
        // Keep future addUri calls away from the seeded gids' namespace.
        state.next_gid = 10_000;
    });
    assert_eq!(h.fake.task_count(), TOTAL_TASKS);
}

/// Validate snapshot shape + mixed states + field presence for all 600 tasks.
fn assert_snapshot_shape(snapshot: &Value, root: &str) {
    assert_eq!(
        snapshot["engine"]["available"], true,
        "engine should be attached"
    );
    assert_eq!(snapshot["engine"]["status"], "running");
    let tasks = snapshot["tasks"].as_array().expect("snapshot.tasks array");
    assert_eq!(
        tasks.len(),
        TOTAL_TASKS,
        "snapshot must return all 600 tasks"
    );

    let required = [
        "gid",
        "name",
        "kind",
        "status",
        "totalBytes",
        "completedBytes",
        "downloadSpeed",
        "uploadSpeed",
        "etaSeconds",
        "connections",
        "dir",
        "errorCode",
        "error",
        "filesCount",
        "files",
        "queuePosition",
        "addedAt",
        "completedAt",
        "uris",
    ];
    let mut gids: HashSet<&str> = HashSet::with_capacity(TOTAL_TASKS);
    let mut names: HashSet<&str> = HashSet::with_capacity(TOTAL_TASKS);
    let mut sizes: HashSet<u64> = HashSet::with_capacity(TOTAL_TASKS);
    let mut status_counts: HashMap<&str, usize> = HashMap::new();
    for task in tasks {
        for key in required {
            assert!(task.get(key).is_some(), "task missing key {key}: {task}");
        }
        let gid = task["gid"].as_str().expect("gid string");
        assert!(!gid.is_empty());
        assert!(gids.insert(gid), "duplicate gid {gid}");
        let name = task["name"].as_str().expect("name string");
        assert!(
            name.starts_with("scale-") && name.ends_with(".bin"),
            "name: {name}"
        );
        assert!(names.insert(name), "duplicate name {name}");
        let size = task["totalBytes"].as_u64().expect("totalBytes number");
        assert!(sizes.insert(size), "duplicate size {size}");
        assert_eq!(task["kind"], "http");
        assert_eq!(task["dir"], root);
        assert_eq!(task["filesCount"], 1);
        let files = task["files"].as_array().expect("files array");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0]["name"], name);
        assert_eq!(files[0]["index"], 1);
        assert_eq!(task["uris"].as_array().expect("uris array").len(), 1);
        assert!(
            task["addedAt"].is_null(),
            "no task_meta was seeded, addedAt should be null"
        );
        assert!(task["completedAt"].is_null());
        *status_counts
            .entry(task["status"].as_str().unwrap())
            .or_default() += 1;
    }
    assert_eq!(gids.len(), TOTAL_TASKS);
    assert_eq!(names.len(), TOTAL_TASKS);
    assert_eq!(sizes.len(), TOTAL_TASKS);
    for (status, count) in EXPECTED {
        assert_eq!(
            status_counts.get(status).copied().unwrap_or(0),
            count,
            "unexpected count for {status}; got {status_counts:?}"
        );
    }
    assert_eq!(status_counts.len(), EXPECTED.len());

    let errors: Vec<&Value> = tasks
        .iter()
        .filter(|task| task["status"] == "error")
        .collect();
    assert_eq!(errors.len(), 20);
    for task in &errors {
        assert_eq!(task["errorCode"], 3);
        assert!(
            task["error"]
                .as_str()
                .map(|text| !text.is_empty())
                .unwrap_or(false),
            "error tasks need an error message: {task}"
        );
    }
    let completed: Vec<&Value> = tasks
        .iter()
        .filter(|task| task["status"] == "complete")
        .collect();
    assert_eq!(completed.len(), 30);
    for task in &completed {
        assert_eq!(task["completedBytes"], task["totalBytes"]);
    }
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

fn sse_frame_data(frame: &str, expected: &str) -> Option<(String, String)> {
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
        let data = data.join("\n");
        let value: Value = serde_json::from_str(&data).ok()?;
        Some((data, value.to_string()))
    } else {
        None
    }
}

/// Read SSE frames until the expected event arrives; returns (raw data, parsed value).
async fn next_sse_event(body: &mut Body, buffer: &mut String, expected: &str) -> (String, Value) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(frame) = pop_sse_frame(buffer) {
            if let Some((raw, parsed)) = sse_frame_data(&frame, expected) {
                return (raw, serde_json::from_str(&parsed).expect("parsed SSE JSON"));
            }
            continue;
        }
        let frame = tokio::time::timeout_at(deadline, body.frame())
            .await
            .expect("timed out waiting for SSE first frame")
            .expect("SSE stream ended before first frame")
            .expect("SSE frame error");
        if let Ok(data) = frame.into_data() {
            buffer.push_str(&String::from_utf8_lossy(&data));
        }
    }
}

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
