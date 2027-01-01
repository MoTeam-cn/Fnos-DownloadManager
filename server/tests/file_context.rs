//! Integration tests for GET /api/tasks/:gid/file-context (read-only file existence context).

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::s1::Harness;

async fn add_uri_task(h: &Harness, dir: &str, url: &str) -> String {
    let response = h
        .post("/api/tasks/uri")
        .json(json!({ "urls": [url], "dir": dir }))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    response.body[0]["gid"]
        .as_str()
        .expect("outcome gid")
        .to_string()
}

#[tokio::test]
async fn file_context_requires_auth_and_rejects_unknown_tasks() {
    let h = Harness::new().await;
    let root = h.root_text();
    let gid = add_uri_task(&h, &root, "https://example.com/movie.mkv").await;

    let anonymous = h
        .app
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    anonymous.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    anonymous.assert_no_cookie();

    let unknown = h.get("/api/tasks/does-not-exist/file-context").send().await;
    unknown.assert_error(StatusCode::NOT_FOUND, "task_not_found");

    let response = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    response.assert_no_cookie();
    response.assert_no_cors();
    assert_eq!(response.body["gid"], gid.as_str());
    assert_eq!(response.body["taskStatus"], "active");
    assert_eq!(response.body["status"], "unavailable");
    assert_eq!(response.body["reason"], "task_not_complete");
    assert_eq!(response.body["files"], json!([]));
    assert_eq!(response.body["existingFiles"], json!([]));
    assert_eq!(response.body["missingFiles"], json!([]));
    assert!(response.body["openFilePath"].is_null());
    assert!(response.body["fileManagerPath"].is_null());
    assert_eq!(response.body["detailPaths"], json!([]));
    assert!(response.body["checkedAt"].is_string());
}

#[tokio::test]
async fn file_context_reports_available_partial_and_missing() {
    let h = Harness::new().await;
    let root = h.root_text();
    let a = h.root.join("a.bin");
    let b = h.root.join("b.bin");
    std::fs::write(&a, b"aaaa").unwrap();
    std::fs::write(&b, b"bbbb").unwrap();
    let a_text = a.to_string_lossy().into_owned();
    let b_text = b.to_string_lossy().into_owned();

    let gid = add_uri_task(&h, &root, "https://example.com/a.bin").await;
    h.fake.set_status(&gid, "complete");
    h.fake
        .set_task_files(&gid, &root, &[a_text.clone(), b_text.clone()]);

    let available = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(available.status, StatusCode::OK, "{}", available.text);
    let body = &available.body;
    assert_eq!(body["status"], "available");
    assert!(body["reason"].is_null());
    assert_eq!(body["taskStatus"], "complete");
    assert_eq!(body["dir"], root.as_str());
    assert_eq!(body["dirExists"], true);
    assert_eq!(body["existingFiles"], json!([a_text, b_text]));
    assert_eq!(body["missingFiles"], json!([]));
    assert_eq!(body["files"].as_array().unwrap().len(), 2);
    assert_eq!(body["files"][0]["exists"], true);
    assert_eq!(body["files"][0]["sizeBytes"], 4);
    assert_eq!(body["files"][0]["name"], "a.bin");
    // Multi-file tasks cannot pick one file to open, but the task folder is a target.
    assert!(body["openFilePath"].is_null());
    assert_eq!(body["fileManagerPath"], root.as_str());
    assert_eq!(body["detailPaths"], json!([root]));

    // The check never alters the files.
    assert_eq!(std::fs::read(&a).unwrap(), b"aaaa");
    assert_eq!(std::fs::read(&b).unwrap(), b"bbbb");

    std::fs::remove_file(&b).unwrap();
    let partial = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(partial.status, StatusCode::OK, "{}", partial.text);
    assert_eq!(partial.body["status"], "partial");
    assert_eq!(partial.body["existingFiles"], json!([a_text]));
    assert_eq!(partial.body["missingFiles"], json!([b_text]));
    assert_eq!(partial.body["files"][0]["exists"], true);
    assert_eq!(partial.body["files"][1]["exists"], false);
    assert!(partial.body["files"][1]["sizeBytes"].is_null());
    assert_eq!(partial.body["fileManagerPath"], root.as_str());
    assert!(partial.body["openFilePath"].is_null());

    std::fs::remove_file(&a).unwrap();
    let missing = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(missing.status, StatusCode::OK, "{}", missing.text);
    assert_eq!(missing.body["status"], "missing");
    assert_eq!(missing.body["existingFiles"], json!([]));
    assert_eq!(missing.body["missingFiles"].as_array().unwrap().len(), 2);
    assert_eq!(missing.body["dirExists"], true);
    assert_eq!(missing.body["fileManagerPath"], root.as_str());
    assert_eq!(missing.body["detailPaths"], json!([root]));

    // A single-file task exposes the file as the open / details target.
    let single = h.root.join("single.mkv");
    std::fs::write(&single, b"movie").unwrap();
    let single_text = single.to_string_lossy().into_owned();
    let single_gid = add_uri_task(&h, &root, "https://example.com/single.mkv").await;
    h.fake.set_status(&single_gid, "complete");
    h.fake
        .set_task_files(&single_gid, &root, std::slice::from_ref(&single_text));
    let one = h
        .get(&format!("/api/tasks/{single_gid}/file-context"))
        .send()
        .await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.text);
    assert_eq!(one.body["status"], "available");
    assert_eq!(one.body["openFilePath"], single_text.as_str());
    assert_eq!(one.body["fileManagerPath"], single_text.as_str());
    assert_eq!(one.body["detailPaths"], json!([single_text]));
    assert_eq!(one.body["files"][0]["sizeBytes"], 5);

    std::fs::remove_file(&single).unwrap();
    let gone = h
        .get(&format!("/api/tasks/{single_gid}/file-context"))
        .send()
        .await;
    assert_eq!(gone.body["status"], "missing");
    assert!(gone.body["openFilePath"].is_null());
    // The folder still exists, so it remains safe to open in the file manager.
    assert_eq!(gone.body["fileManagerPath"], root.as_str());
}

#[tokio::test]
async fn file_context_rejects_traversal_outside_roots_and_revoked_dirs() {
    let h = Harness::new().await;
    let root = h.root_text();
    let outside_dir = h.root_dir.path().join("outside");
    std::fs::create_dir_all(&outside_dir).unwrap();
    let secret = outside_dir.join("secret.bin");
    std::fs::write(&secret, b"top-secret").unwrap();
    let secret_text = secret.to_string_lossy().into_owned();

    let gid = add_uri_task(&h, &root, "https://example.com/movie.mkv").await;
    h.fake.set_status(&gid, "complete");

    // A file outside the authorized root is never checked or echoed.
    h.fake
        .set_task_files(&gid, &root, std::slice::from_ref(&secret_text));
    let outside = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(outside.status, StatusCode::OK, "{}", outside.text);
    assert_eq!(outside.body["status"], "unavailable");
    assert_eq!(outside.body["reason"], "path_unsafe");
    assert_eq!(outside.body["files"], json!([]));
    assert_eq!(outside.body["existingFiles"], json!([]));
    assert_eq!(outside.body["missingFiles"], json!([]));
    assert!(outside.body["openFilePath"].is_null());
    assert!(outside.body["fileManagerPath"].is_null());
    assert_eq!(outside.body["detailPaths"], json!([]));
    assert!(
        !outside.text.contains("secret.bin"),
        "unauthorized target leaked: {}",
        outside.text
    );

    // `..` is rejected even when it would resolve inside the root.
    let traversal = format!("{root}/../outside/secret.bin");
    h.fake
        .set_task_files(&gid, &root, std::slice::from_ref(&traversal));
    let escaped = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(escaped.status, StatusCode::OK, "{}", escaped.text);
    assert_eq!(escaped.body["status"], "unavailable");
    assert_eq!(escaped.body["reason"], "path_unsafe");
    assert_eq!(escaped.body["files"], json!([]));
    assert!(
        !escaped.text.contains("../"),
        "traversal leaked: {}",
        escaped.text
    );

    // A sibling-prefix directory (Downloads-evil) is not inside the authorized root.
    let sibling = h.root_dir.path().join("Downloads-evil");
    std::fs::create_dir_all(&sibling).unwrap();
    let sibling_file = sibling.join("evil.bin");
    std::fs::write(&sibling_file, b"nope").unwrap();
    h.fake
        .set_task_files(&gid, &root, &[sibling_file.to_string_lossy().into_owned()]);
    let prefix = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(prefix.body["status"], "unavailable");
    assert_eq!(prefix.body["reason"], "path_unsafe");
    assert!(prefix.body["files"].as_array().unwrap().is_empty());

    // A valid file inside the task dir works, then vanishes when the root is revoked.
    let good = h.root.join("good.bin");
    std::fs::write(&good, b"ok").unwrap();
    let good_text = good.to_string_lossy().into_owned();
    h.fake
        .set_task_files(&gid, &root, std::slice::from_ref(&good_text));
    let before = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(before.body["status"], "available");
    h.app.state.replace_authorized_dirs(Vec::new());
    let revoked = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.text);
    assert_eq!(revoked.body["status"], "unavailable");
    assert_eq!(revoked.body["reason"], "no_authorized_dir");
    assert_eq!(revoked.body["files"], json!([]));
    assert_eq!(revoked.body["existingFiles"], json!([]));
    assert!(revoked.body["openFilePath"].is_null());
    assert!(revoked.body["fileManagerPath"].is_null());
    assert_eq!(revoked.body["detailPaths"], json!([]));
    assert!(
        !revoked.text.contains("good.bin"),
        "revoked target leaked: {}",
        revoked.text
    );
    // The file itself was never touched by the check.
    assert_eq!(std::fs::read(&good).unwrap(), b"ok");
}

#[tokio::test]
async fn file_context_handles_fileless_and_magnet_tasks() {
    let h = Harness::new().await;
    let root = h.root_text();
    let magnet_gid = add_uri_task(
        &h,
        &root,
        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Demo",
    )
    .await;
    h.fake.set_status(&magnet_gid, "complete");

    let magnet = h
        .get(&format!("/api/tasks/{magnet_gid}/file-context"))
        .send()
        .await;
    assert_eq!(magnet.status, StatusCode::OK, "{}", magnet.text);
    assert_eq!(magnet.body["status"], "unavailable");
    assert_eq!(magnet.body["reason"], "no_files");
    assert_eq!(magnet.body["taskStatus"], "complete");
    assert_eq!(magnet.body["files"], json!([]));
    assert!(magnet.body["openFilePath"].is_null());
    assert!(magnet.body["fileManagerPath"].is_null());
    assert_eq!(magnet.body["detailPaths"], json!([]));

    // A completed task whose directory no longer exists is `missing`, not `available`.
    let deleted_dir = h.root.join("deleted-task");
    let gid = add_uri_task(&h, &root, "https://example.com/gone.mkv").await;
    h.fake.set_status(&gid, "complete");
    h.fake.set_task_files(
        &gid,
        &deleted_dir.to_string_lossy(),
        &[deleted_dir.join("gone.mkv").to_string_lossy().into_owned()],
    );
    let missing = h
        .get(&format!("/api/tasks/{gid}/file-context"))
        .send()
        .await;
    assert_eq!(missing.status, StatusCode::OK, "{}", missing.text);
    assert_eq!(missing.body["status"], "missing");
    assert_eq!(missing.body["dirExists"], false);
    assert!(missing.body["openFilePath"].is_null());
    assert!(missing.body["fileManagerPath"].is_null());
    assert_eq!(missing.body["detailPaths"], json!([]));
}
