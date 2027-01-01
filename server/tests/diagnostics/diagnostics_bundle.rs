use super::*;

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
