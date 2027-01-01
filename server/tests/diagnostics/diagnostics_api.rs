use super::*;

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
