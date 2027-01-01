use std::time::Duration;

use axum::body::Body;
use http_body_util::BodyExt;
use serde_json::{json, Value};

use crate::common::s1::{create_token, Harness};
use crate::common::TestResponse;

pub(crate) fn multipart_body(
    boundary: &str,
    file_name: Option<&str>,
    data: &[u8],
    dir: &str,
) -> Vec<u8> {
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

pub(crate) async fn add_uris(
    h: &Harness,
    urls: &[&str],
    dir: Option<&str>,
    options: Option<Value>,
) -> TestResponse {
    let mut body = json!({ "urls": urls });
    if let Some(dir) = dir {
        body["dir"] = json!(dir);
    }
    if let Some(options) = options {
        body["options"] = options;
    }
    h.post("/api/tasks/uri").json(body).send().await
}

pub(crate) fn task_by_gid<'a>(body: &'a Value, gid: &str) -> &'a Value {
    body["tasks"]
        .as_array()
        .expect("tasks array")
        .iter()
        .find(|task| task["gid"] == gid)
        .unwrap_or_else(|| panic!("task {gid} missing from snapshot: {body}"))
}

pub(crate) fn pop_sse_frame(buffer: &mut String) -> Option<String> {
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

pub(crate) fn sse_frame_data(frame: &str, expected: &str) -> Option<String> {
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

pub(crate) async fn next_sse_event(body: &mut Body, buffer: &mut String, expected: &str) -> Value {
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

pub(crate) struct RpcActors {
    pub read: String,
    pub add: String,
    pub control: String,
    pub manage: String,
    pub narrow: String,
    pub narrow_dir: String,
}

pub(crate) async fn create_rpc_actors(h: &Harness) -> RpcActors {
    let root = h.root_text();
    let (_, read) = create_token(h, "Reader", &["read"], std::slice::from_ref(&root), None).await;
    let (_, add) = create_token(h, "Adder", &["add"], std::slice::from_ref(&root), None).await;
    let (_, control) = create_token(
        h,
        "Controller",
        &["control"],
        std::slice::from_ref(&root),
        None,
    )
    .await;
    let (_, manage) =
        create_token(h, "Manager", &["manage"], std::slice::from_ref(&root), None).await;
    let narrow_dir = h.root.join("only").to_string_lossy().into_owned();
    let (_, narrow) = create_token(
        h,
        "Narrow",
        &["add"],
        std::slice::from_ref(&narrow_dir),
        None,
    )
    .await;
    RpcActors {
        read,
        add,
        control,
        manage,
        narrow,
        narrow_dir,
    }
}

pub(crate) fn assert_scope_audit(activity: &[Value]) {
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
