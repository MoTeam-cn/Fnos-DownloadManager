use super::*;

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
