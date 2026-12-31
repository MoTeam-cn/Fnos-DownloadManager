//! /api/diagnostics: JWT protection, the in-memory debug log ring, clearing, redaction and the
//! redacted ZIP bundle's structure / size budget.

mod common;

use std::io::Read;

use axum::http::{header, StatusCode};
use common::TestApp;
use modl_server::debug_logs;
use modl_server::diagnostics::{self, Bundle, BundleInput};
use serde_json::Value;

const JWT: &str =
    "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhZG1pbiJ9.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
const ROOT: &str = "modl-diagnostics-";

fn zip_entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("valid zip archive");
    let mut out = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).expect("zip entry");
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).expect("read zip entry");
        out.push((name, data));
    }
    out
}

fn file_bytes<'a>(entries: &'a [(String, Vec<u8>)], suffix: &str) -> &'a [u8] {
    entries
        .iter()
        .find(|(name, _)| name.ends_with(suffix))
        .map(|(_, data)| data.as_slice())
        .unwrap_or_else(|| {
            panic!(
                "missing zip entry ending with {suffix}; got {:?}",
                entries.iter().map(|(n, _)| n).collect::<Vec<_>>()
            )
        })
}

async fn build_direct(app: &TestApp, now_unix: i64, max_bytes: usize) -> Bundle {
    let authorized = app.state.authorized_dirs();
    let dirs = modl_server::paths::display_list(&authorized);
    let saved = modl_server::settings::load_settings(
        &app.state.db,
        &authorized,
        app.state.config.listen.port(),
    )
    .await;
    let system = modl_server::handlers::system::collect_system_info(&app.state);
    let ring_entries = debug_logs::snapshot_all();
    let ring_stats = debug_logs::stats();
    let input = BundleInput {
        now_unix,
        system: &system,
        listen_port: app.state.listen_port(),
        pid: 4321,
        data_dir: &app.state.config.data_dir,
        db_size_bytes: 0,
        task_meta_count: 0,
        settings: &saved,
        authorized_dirs: &dirs,
        ring_entries: &ring_entries,
        ring_stats: &ring_stats,
        max_bytes,
    };
    diagnostics::build_bundle(&input).expect("bundle builds")
}

#[tokio::test]
async fn diagnostics_endpoints_require_a_valid_bearer_jwt() {
    let app = TestApp::new().await;
    app.setup_and_login().await;
    for path in [
        "/api/diagnostics/info",
        "/api/diagnostics/logs",
        "/api/diagnostics/bundle",
    ] {
        let response = app.get(path).send().await;
        response.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    }
    let response = app.delete("/api/diagnostics/logs").send().await;
    response.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
}

#[tokio::test]
async fn logs_endpoint_filters_by_level_and_clear_resets_the_ring() {
    let app = TestApp::new().await;
    let tokens = app.setup_and_login().await;
    let marker = "diag-marker-roundtrip-7f3a";
    debug_logs::push("info", "modl_server::diag_test", &format!("hello {marker}"));
    debug_logs::push("error", "modl_server::diag_test", &format!("boom {marker}"));
    // Consecutive identical messages merge into one entry with repeat_count = 2.
    debug_logs::push("error", "modl_server::diag_test", &format!("boom {marker}"));
    debug_logs::push(
        "warn",
        "modl_server::diag_test",
        &format!("secret marker password=hunter2 bearer {JWT} {marker}"),
    );

    let response = app
        .get("/api/diagnostics/logs?level=error&limit=500")
        .bearer(&tokens.access_token)
        .send()
        .await;
    response.assert_status(StatusCode::OK);
    let entries = response.body["entries"].as_array().expect("entries array");
    assert!(!entries.is_empty());
    assert!(entries.iter().all(|entry| entry["level"] == "error"));
    let boom = entries
        .iter()
        .find(|entry| {
            entry["message"]
                .as_str()
                .unwrap_or("")
                .contains(&format!("boom {marker}"))
        })
        .expect("boom entry present in error filter");
    assert_eq!(boom["repeat_count"], 2);
    assert!(boom["target"] == "modl_server::diag_test");
    assert!(boom["at"].as_str().unwrap_or("").ends_with('Z'));
    assert!(entries.iter().all(|entry| {
        !entry["message"]
            .as_str()
            .unwrap_or("")
            .contains(&format!("hello {marker}"))
    }));
    assert_eq!(response.body["stats"]["capacity"], 500);
    assert!(response.body["stats"]["count"].as_u64().unwrap() >= 3);
    assert!(
        response.body["stats"]["counts_by_level"]["error"]
            .as_u64()
            .unwrap()
            >= 1
    );

    // Warning entries are redacted before they enter the ring; the API never sees the secret.
    let warn = app
        .get("/api/diagnostics/logs?level=warn&limit=500")
        .bearer(&tokens.access_token)
        .send()
        .await;
    warn.assert_status(StatusCode::OK);
    let warn_text = warn.text.clone();
    assert!(
        !warn_text.contains("hunter2"),
        "redaction failed: {warn_text}"
    );
    assert!(!warn_text.contains(JWT), "jwt leaked: {warn_text}");
    assert!(warn_text.contains("[REDACTED]"));
    assert!(warn_text.contains(marker));

    // limit is honoured: newest-first ring has at least 3 entries, limit=1 returns one.
    let limited = app
        .get("/api/diagnostics/logs?limit=1")
        .bearer(&tokens.access_token)
        .send()
        .await;
    limited.assert_status(StatusCode::OK);
    assert_eq!(limited.body["entries"].as_array().unwrap().len(), 1);

    // Bad filter values use the JSON error envelope.
    app.get("/api/diagnostics/logs?level=nope")
        .bearer(&tokens.access_token)
        .send()
        .await
        .assert_error(StatusCode::BAD_REQUEST, "bad_request");
    app.get("/api/diagnostics/logs?limit=abc")
        .bearer(&tokens.access_token)
        .send()
        .await
        .assert_error(StatusCode::BAD_REQUEST, "bad_request");

    let cleared = app
        .delete("/api/diagnostics/logs")
        .bearer(&tokens.access_token)
        .send()
        .await;
    cleared.assert_status(StatusCode::OK);
    assert!(cleared.body["cleared"].as_u64().unwrap() >= 3);
    assert_eq!(cleared.body["stats"]["count"], 0);
    assert_eq!(cleared.body["stats"]["dropped"], 0);

    let after = app
        .get("/api/diagnostics/logs")
        .bearer(&tokens.access_token)
        .send()
        .await;
    after.assert_status(StatusCode::OK);
    assert!(after.body["entries"].as_array().unwrap().is_empty());
    assert_eq!(after.body["stats"]["count"], 0);
}

#[tokio::test]
async fn info_reports_runtime_log_stats_and_bundle_limits() {
    let app = TestApp::new().await;
    let tokens = app.setup_and_login().await;
    let data_dir = app.state.config.data_dir.clone();
    std::fs::write(data_dir.join("modl.log"), "hello log\nsecond line\n").unwrap();
    std::fs::write(data_dir.join("aria2.log"), "aria2 line\n").unwrap();
    std::fs::write(data_dir.join("notes.txt"), "not a log\n").unwrap();

    let response = app
        .get("/api/diagnostics/info")
        .bearer(&tokens.access_token)
        .send()
        .await;
    response.assert_status(StatusCode::OK);
    assert_eq!(
        response.body["system"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(response.body["system"]["engine"]["name"], "aria2");
    assert_eq!(response.body["bundle"]["format"], "zip");
    assert_eq!(response.body["bundle"]["max_bytes"], 8 * 1024 * 1024);
    assert_eq!(response.body["bundle"]["per_file_tail_bytes"], 512 * 1024);
    assert_eq!(response.body["bundle"]["max_log_files"], 6);
    assert_eq!(response.body["bundle"]["max_ring_entries"], 500);
    assert_eq!(response.body["logs"]["stats"]["capacity"], 500);
    assert_eq!(response.body["process"]["pid"], std::process::id());
    assert_eq!(
        response.body["process"]["listen_port"],
        app.state.listen_port()
    );
    assert!(response.body["db_size_bytes"].as_u64().unwrap() > 0);
    assert_eq!(response.body["data_dir"], data_dir.display().to_string());
    let files = response.body["logs"]["files"]
        .as_array()
        .expect("log files");
    let modl = files
        .iter()
        .find(|file| file["name"] == "modl.log")
        .expect("modl.log listed");
    assert_eq!(modl["size_bytes"], 22);
    assert_eq!(modl["tail_bytes"], 22);
    assert_eq!(modl["included"], true);
    let aria = files
        .iter()
        .find(|file| file["name"] == "aria2.log")
        .expect("aria2.log listed");
    assert_eq!(aria["included"], true);
    assert!(files.iter().all(|file| file["name"] != "notes.txt"));
    assert_eq!(response.body["logs"]["file_count"], 2);
    assert_eq!(response.body["logs"]["total_bytes"], 22 + 11);
}

#[tokio::test]
async fn bundle_download_is_a_redacted_zip_with_attachment_headers() {
    let app = TestApp::new().await;
    let tokens = app.setup_and_login().await;
    let data_dir = app.state.config.data_dir.clone();
    let log_text = format!(
        "start marker\nAuthorization: Bearer {JWT}\nCookie: session=cookie-secret-42; HttpOnly\nhttps://alice:s3cr3t@example.com/x?token=tok123&ok=1\npassword=hunter2\nend marker\n"
    );
    std::fs::write(data_dir.join("modl.log"), &log_text).unwrap();
    std::fs::write(data_dir.join("aria2.log"), "aria2 line\n").unwrap();
    std::fs::write(data_dir.join("secret.txt"), "do-not-include-this-marker\n").unwrap();
    let signing_key_before = std::fs::read(&app.state.config.jwt_key_path).unwrap();
    assert_eq!(signing_key_before.len(), 32);

    let response = app
        .get("/api/diagnostics/bundle")
        .bearer(&tokens.access_token)
        .send()
        .await;
    response.assert_status(StatusCode::OK);
    assert_eq!(
        response.headers.get(header::CONTENT_TYPE).unwrap(),
        "application/zip"
    );
    assert_eq!(
        response.headers.get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    assert!(response.headers.get(header::SET_COOKIE).is_none());
    let disposition = response
        .headers
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        disposition.starts_with("attachment; filename=\"modl-diagnostics-"),
        "{disposition}"
    );
    assert!(disposition.ends_with(".zip\""), "{disposition}");
    assert!(response.bytes.len() <= diagnostics::MAX_BUNDLE_BYTES);
    assert_eq!(&response.bytes[..2], b"PK");

    let entries = zip_entries(&response.bytes);
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    let roots: std::collections::BTreeSet<&str> = names
        .iter()
        .map(|name| name.split('/').next().unwrap_or(""))
        .collect();
    assert_eq!(roots.len(), 1, "single root folder expected: {names:?}");
    let root = roots.into_iter().next().unwrap();
    assert!(root.starts_with(ROOT), "unexpected root: {root}");
    assert_eq!(disposition, format!("attachment; filename=\"{root}.zip\""));
    assert!(names
        .iter()
        .all(|name| name.starts_with(&format!("{root}/"))));

    // Required members.
    let readme = String::from_utf8_lossy(file_bytes(&entries, "/README.txt")).to_string();
    assert!(readme.contains("诊断包"));
    assert!(readme.contains("脱敏"));
    assert!(readme.contains("logs/modl.log.tail"));
    let summary_bytes = file_bytes(&entries, "/summary.json");
    let summary: Value = serde_json::from_slice(summary_bytes).expect("summary.json is valid JSON");
    assert_eq!(summary["app"], "MoDL");
    assert_eq!(summary["version"], env!("CARGO_PKG_VERSION"));
    assert!(summary["build"]["sha"].is_string());
    assert!(summary["build"]["target"].is_string());
    assert_eq!(summary["engine"]["name"], "aria2");
    assert_eq!(summary["runtime"]["pid"], std::process::id());
    assert_eq!(summary["runtime"]["listen_port"], app.state.listen_port());
    assert_eq!(summary["state"]["log_ring"]["capacity"], 500);
    assert_eq!(summary["bundle"]["format"], "zip");
    assert_eq!(summary["bundle"]["max_bytes"], 8 * 1024 * 1024);
    let listed: Vec<&str> = summary["bundle"]["files"]
        .as_array()
        .expect("bundle.files")
        .iter()
        .map(|file| file["name"].as_str().unwrap_or(""))
        .collect();
    for expected in [
        "settings.redacted.json",
        "logs/in-memory-debug.log",
        "logs/modl.log.tail",
        "logs/aria2.log.tail",
    ] {
        assert!(
            listed.contains(&expected),
            "summary.files missing {expected}: {listed:?}"
        );
    }
    assert_eq!(summary["state"]["log_ring"]["capacity"], 500);
    assert!(summary["state"]["log_files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|file| file["name"] == "modl.log" && file["included"] == true));

    // Settings are an allow-listed, redacted projection.
    let settings_bytes = file_bytes(&entries, "/settings.redacted.json");
    let settings_text = String::from_utf8_lossy(settings_bytes).to_string();
    let settings: Value =
        serde_json::from_str(&settings_text).expect("settings.redacted.json is valid JSON");
    assert!(settings["settings"]["listen_port"].is_number());
    assert!(settings["settings"]["allowed_origins"].is_array());
    assert!(settings["authorized_dirs"].is_array());
    assert_eq!(settings["redaction"]["applied"], true);
    assert!(settings["settings"].get("password").is_none());
    assert!(settings["settings"].get("refresh_token").is_none());
    assert!(!settings_text.contains("jwt-signing"));
    assert!(!settings_text.contains("password_hash"));
    assert!(!settings_text.contains(JWT));

    // Log tails: present, and every secret is gone.
    let modl_tail =
        String::from_utf8_lossy(file_bytes(&entries, "/logs/modl.log.tail")).to_string();
    assert!(modl_tail.contains("start marker"));
    assert!(modl_tail.contains("end marker"));
    assert!(modl_tail.contains("[REDACTED]"));
    assert!(
        modl_tail.contains("https://[REDACTED]@example.com/x?token=[REDACTED]&ok=1"),
        "{modl_tail}"
    );
    assert!(modl_tail.contains("Cookie: [REDACTED]"), "{modl_tail}");
    assert!(
        modl_tail.contains("Authorization: [REDACTED]"),
        "{modl_tail}"
    );
    assert!(!modl_tail.contains(JWT));
    assert!(!modl_tail.contains("alice"));
    assert!(!modl_tail.contains("s3cr3t"));
    assert!(!modl_tail.contains("tok123"));
    assert!(!modl_tail.contains("hunter2"));
    assert!(!modl_tail.contains("cookie-secret-42"));
    let aria_tail =
        String::from_utf8_lossy(file_bytes(&entries, "/logs/aria2.log.tail")).to_string();
    assert!(aria_tail.contains("aria2 line"));
    let ring_log =
        String::from_utf8_lossy(file_bytes(&entries, "/logs/in-memory-debug.log")).to_string();
    assert!(ring_log.contains("MoDL in-memory debug log"));
    assert!(ring_log.contains("capacity: 500"));

    // Nothing that was not a log file, and no secret anywhere in the archive.
    assert!(names.iter().all(|name| !name.contains("secret.txt")));
    assert!(names.iter().all(|name| !name.contains("jwt-signing")));
    assert!(names.iter().all(|name| !name.contains("modl.db")));
    let marker = b"do-not-include-this-marker";
    let key_before = signing_key_before.clone();
    for (name, data) in &entries {
        assert!(
            !data.windows(marker.len()).any(|window| window == marker),
            "{name} leaked non-log file content"
        );
        assert!(
            !data
                .windows(key_before.len())
                .any(|window| window == key_before.as_slice()),
            "{name} leaked the signing key"
        );
        let text = String::from_utf8_lossy(data);
        assert!(!text.contains(JWT), "{name} leaked the JWT");
        assert!(!text.contains("hunter2"), "{name} leaked a password");
        assert!(!text.contains("s3cr3t"), "{name} leaked URL userinfo");
        assert!(!text.contains("tok123"), "{name} leaked a URL token");
        assert!(!text.contains("cookie-secret-42"), "{name} leaked a cookie");
    }
}

#[tokio::test]
async fn bundle_builder_enforces_tail_limits_and_total_budget() {
    let app = TestApp::new().await;
    let data_dir = app.state.config.data_dir.clone();
    let line = "X".repeat(1024);
    let mut big = String::new();
    for index in 0..6000 {
        big.push_str(&format!("line {index} {line}\n"));
    }
    big.push_str("TAIL-MARKER-END\n");
    assert!(big.len() > 5 * 1024 * 1024);
    std::fs::write(data_dir.join("modl.log"), &big).unwrap();
    for name in [
        "a.log", "b.log", "c.log", "d.log", "e.log", "f.log", "g.log",
    ] {
        std::fs::write(data_dir.join(name), format!("{name} content\n")).unwrap();
    }

    let bundle = build_direct(&app, 1_800_000_000, diagnostics::MAX_BUNDLE_BYTES).await;
    assert!(
        bundle.bytes.len() <= diagnostics::MAX_BUNDLE_BYTES,
        "bundle is {} bytes (limit {})",
        bundle.bytes.len(),
        diagnostics::MAX_BUNDLE_BYTES
    );
    assert_eq!(bundle.filename, "modl-diagnostics-20270115-080000.zip");
    let entries = zip_entries(&bundle.bytes);
    let modl_tail = file_bytes(&entries, "/logs/modl.log.tail");
    assert!(
        modl_tail.len() <= diagnostics::MAX_LOG_TAIL_BYTES + 512,
        "modl.log tail is too large: {}",
        modl_tail.len()
    );
    let tail_text = String::from_utf8_lossy(modl_tail);
    assert!(
        tail_text.contains("TAIL-MARKER-END"),
        "newest lines must be kept"
    );
    assert!(
        tail_text.contains("earlier content omitted"),
        "truncation must be signposted"
    );
    let tails: Vec<&String> = entries
        .iter()
        .map(|(name, _)| name)
        .filter(|name| name.ends_with(".tail"))
        .collect();
    assert!(
        tails.len() <= diagnostics::MAX_LOG_FILES,
        "too many log tails: {tails:?}"
    );
    assert!(
        tails.len() >= 2,
        "expected modl.log plus at least one other tail: {tails:?}"
    );
    assert!(bundle
        .files
        .iter()
        .any(|file| file.name == "logs/modl.log.tail" && file.truncated));
    assert!(
        bundle
            .warnings
            .iter()
            .any(|warning| warning.contains("8 个日志文件")),
        "{:?}",
        bundle.warnings
    );

    // A tighter budget must still yield a valid, self-contained bundle under the limit.
    let small = build_direct(&app, 1_800_000_000, 512 * 1024).await;
    assert!(
        small.bytes.len() <= 512 * 1024,
        "small bundle is {} bytes",
        small.bytes.len()
    );
    let small_entries = zip_entries(&small.bytes);
    for suffix in [
        "/README.txt",
        "/summary.json",
        "/settings.redacted.json",
        "/logs/in-memory-debug.log",
    ] {
        file_bytes(&small_entries, suffix);
    }
    if let Some(tail) = small_entries
        .iter()
        .find(|(name, _)| name.ends_with("/logs/modl.log.tail"))
    {
        assert!(tail.1.len() <= diagnostics::MAX_LOG_TAIL_BYTES + 512);
        let text = String::from_utf8_lossy(&tail.1);
        assert!(text.contains("TAIL-MARKER-END"));
    }
    let small_summary: Value = serde_json::from_slice(file_bytes(&small_entries, "/summary.json"))
        .expect("small summary JSON");
    assert_eq!(small_summary["bundle"]["max_bytes"], 512 * 1024);
    assert!(small_summary["bundle"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|file| file["size_bytes"].as_u64().unwrap() <= 512 * 1024));
}
