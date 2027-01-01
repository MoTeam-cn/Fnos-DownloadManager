//! `GET /api/local-files`: safe local file listing for the PikPakWeb gap comparison.

mod common;

use axum::http::StatusCode;

use common::s1::Harness;

fn encode_query(raw: &str) -> String {
    let mut out = String::new();
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[tokio::test]
async fn local_files_scan_lists_files_and_rejects_unsafe_paths() {
    let h = Harness::new().await;
    let sub = h.root.join("合集");
    std::fs::create_dir_all(&sub).expect("create sub dir");
    std::fs::write(h.root.join("a.mp4"), b"aaa").expect("write a");
    std::fs::write(sub.join("b.mp4"), b"bbbbb").expect("write b");
    std::fs::write(sub.join(".hidden"), b"x").expect("write hidden");
    std::fs::write(sub.join("Thumbs.db"), b"x").expect("write thumbs");
    std::fs::write(sub.join("x.aria2"), b"x").expect("write aria2");
    let root_text = h.root_text();
    let sub_text = sub.to_string_lossy().into_owned();

    let r = h
        .get(&format!(
            "/api/local-files?dir={}",
            encode_query(&root_text)
        ))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["root"], root_text.as_str());
    assert_eq!(r.body["total"], 2);
    assert_eq!(r.body["truncated"], false);
    assert_eq!(r.body["skipped"]["hidden"], 1);
    assert_eq!(r.body["skipped"]["system"], 2);
    let files = r.body["files"].as_array().expect("files array");
    let names: Vec<&str> = files
        .iter()
        .filter_map(|file| file["name"].as_str())
        .collect();
    assert!(names.contains(&"a.mp4"), "{names:?}");
    assert!(names.contains(&"b.mp4"), "{names:?}");
    let a = files.iter().find(|file| file["name"] == "a.mp4").unwrap();
    assert_eq!(a["size"], 3);
    assert_eq!(a["path"], h.root.join("a.mp4").to_string_lossy().as_ref());

    // Subdirectories inside an authorized root can be scanned directly.
    let r = h
        .get(&format!("/api/local-files?dir={}", encode_query(&sub_text)))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["total"], 1);
    assert_eq!(r.body["files"][0]["name"], "b.mp4");

    // A directory outside the authorized roots is refused.
    let outside = h.root_dir.path().join("Elsewhere");
    std::fs::create_dir_all(&outside).expect("create outside");
    let outside_text = outside.to_string_lossy().into_owned();
    let r = h
        .get(&format!(
            "/api/local-files?dir={}",
            encode_query(&outside_text)
        ))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.text);
    assert_eq!(r.error_code(), "dir_not_authorized");

    let missing = h.root.join("nope").to_string_lossy().into_owned();
    let r = h
        .get(&format!("/api/local-files?dir={}", encode_query(&missing)))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.text);
    assert_eq!(r.error_code(), "dir_not_found");

    // Missing / relative / file paths fail validation with 422.
    for path in [
        "/api/local-files",
        "/api/local-files?dir=",
        "/api/local-files?dir=relative",
    ] {
        let r = h.get(path).send().await;
        assert_eq!(
            r.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{path}: {}",
            r.text
        );
        assert_eq!(r.error_code(), "invalid_dir");
    }
    let file_path = h.root.join("a.mp4").to_string_lossy().into_owned();
    let r = h
        .get(&format!(
            "/api/local-files?dir={}",
            encode_query(&file_path)
        ))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert_eq!(r.error_code(), "invalid_dir");

    // Protected route: anonymous requests are rejected.
    let anonymous = h
        .app
        .get(&format!(
            "/api/local-files?dir={}",
            encode_query(&root_text)
        ))
        .send()
        .await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        anonymous.text
    );
}
