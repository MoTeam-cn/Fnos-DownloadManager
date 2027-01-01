//! `GET /api/task-meta/recheck`: time-range filtering, on-disk existence, and skipped reasons.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::s1::Harness;

async fn insert_record(
    h: &Harness,
    gid: &str,
    added_at: &str,
    dir: &str,
    out: Option<&str>,
    confirm_state: Option<&str>,
) {
    let options = match out {
        Some(out) => json!({ "dir": dir, "out": out }).to_string(),
        None => json!({ "dir": dir }).to_string(),
    };
    sqlx::query(
        "INSERT INTO task_meta (gid, added_at, source, options_json, confirm_state) \
         VALUES (?, ?, 'http', ?, ?)",
    )
    .bind(gid)
    .bind(added_at)
    .bind(options)
    .bind(confirm_state)
    .execute(&h.app.state.db)
    .await
    .expect("insert task_meta");
}

#[tokio::test]
async fn recheck_reports_missing_files_within_time_range_and_skips_safely() {
    let h = Harness::new().await;
    let sub = h.root.join("sub");
    std::fs::create_dir_all(&sub).expect("create sub dir");
    std::fs::write(sub.join("ok.mp4"), b"present").expect("write ok file");
    let root_text = h.root_text();
    let sub_text = sub.to_string_lossy().into_owned();
    let outside = h.root_dir.path().join("Elsewhere");
    let outside_text = outside.to_string_lossy().into_owned();

    insert_record(
        &h,
        "present",
        "2026-12-30T16:30:48Z",
        &sub_text,
        Some("ok.mp4"),
        None,
    )
    .await;
    insert_record(
        &h,
        "missing",
        "2026-12-30T16:31:00Z",
        &sub_text,
        Some("gone.mp4"),
        None,
    )
    .await;
    insert_record(
        &h,
        "outside",
        "2026-12-30T16:32:00Z",
        &outside_text,
        Some("away.mp4"),
        None,
    )
    .await;
    insert_record(
        &h,
        "pending",
        "2026-12-30T16:33:00Z",
        &sub_text,
        Some("wait.mp4"),
        Some("pending"),
    )
    .await;
    insert_record(
        &h,
        "metadata",
        "2026-12-30T16:34:00Z",
        &sub_text,
        Some("hidden.mp4"),
        Some("metadata"),
    )
    .await;
    insert_record(
        &h,
        "later",
        "2026-12-30T19:03:53Z",
        &sub_text,
        Some("later.mp4"),
        None,
    )
    .await;

    let r = h
        .get("/api/task-meta/recheck?from=2026-12-30T16:00:00Z&to=2026-12-30T17:00:00Z")
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["from"], "2026-12-30T16:00:00Z");
    assert_eq!(r.body["to"], "2026-12-30T17:00:00Z");
    assert_eq!(r.body["total"], 4);
    assert_eq!(r.body["present"], 1);
    assert_eq!(r.body["missing"], 1);
    assert_eq!(r.body["unchecked"], 2);
    let missing = r.body["missingEntries"]
        .as_array()
        .expect("missingEntries array");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0]["gid"], "missing");
    assert_eq!(missing[0]["name"], "gone.mp4");
    assert_eq!(missing[0]["addedAt"], "2026-12-30T16:31:00Z");
    assert_eq!(missing[0]["source"], "http");
    let expected_path = std::path::PathBuf::from(&sub_text).join("gone.mp4");
    assert_eq!(missing[0]["path"], expected_path.to_string_lossy().as_ref());
    let reasons = r.body["uncheckedReasons"]
        .as_array()
        .expect("uncheckedReasons array");
    let codes: Vec<&str> = reasons
        .iter()
        .filter_map(|item| item["code"].as_str())
        .collect();
    assert!(codes.contains(&"dir_not_authorized"), "codes: {codes:?}");
    assert!(codes.contains(&"awaiting_confirmation"), "codes: {codes:?}");
    let total_unchecked: u64 = reasons
        .iter()
        .filter_map(|item| item["count"].as_u64())
        .sum();
    assert_eq!(total_unchecked, 2);

    // Without bounds every retained non-metadata record (including the out-of-range one) is checked.
    let r = h.get("/api/task-meta/recheck").send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert!(r.body["from"].is_null() && r.body["to"].is_null());
    assert_eq!(r.body["total"], 5);
    assert_eq!(r.body["present"], 1);
    assert_eq!(r.body["missing"], 2);
    let gids: Vec<&str> = r.body["missingEntries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["gid"].as_str())
        .collect();
    assert_eq!(gids, vec!["missing", "later"]);
    let _ = root_text;
}

#[tokio::test]
async fn recheck_rejects_bad_or_reversed_time_range() {
    let h = Harness::new().await;
    let r = h.get("/api/task-meta/recheck?from=not-a-time").send().await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert_eq!(r.error_code(), "invalid_time_range");
    let r = h
        .get("/api/task-meta/recheck?from=2026-12-30T18:00:00Z&to=2026-12-30T17:00:00Z")
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert_eq!(r.error_code(), "invalid_time_range");
    assert!(r.body["error"]["message"]
        .as_str()
        .unwrap_or("")
        .contains("开始时间不能晚于结束时间"));

    // The route requires the admin session like every other protected API.
    let anonymous = h.app.get("/api/task-meta/recheck").send().await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        anonymous.text
    );
}
