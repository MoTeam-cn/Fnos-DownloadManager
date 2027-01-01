use axum::http::{Method, StatusCode};
use serde_json::json;

use super::support::{add_uris, multipart_body, task_by_gid};
use crate::common::s1::{send_raw, Harness};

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
