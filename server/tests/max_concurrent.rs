//! Round 11: max_concurrent defaults to 2, accepts 1..=5, and legacy stored values above 5 clamp to 5.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::s1::Harness;

#[tokio::test]
async fn max_concurrent_defaults_to_two_range_one_to_five_and_legacy_values_clamp() {
    let h = Harness::new().await;
    let r = h.get("/api/settings").send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["settings"]["max_concurrent"], 2);
    assert_eq!(r.body["effective"]["max_concurrent"], 2);
    assert_eq!(r.body["restart_required"], false);

    // The new upper bound 5 remains valid.
    let r = h
        .patch("/api/settings")
        .json(json!({"max_concurrent": 5}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["settings"]["max_concurrent"], 5);
    assert_eq!(r.body["effective"]["max_concurrent"], 5);
    let opts = h
        .fake
        .last_call("aria2.changeGlobalOption")
        .expect("changeGlobalOption");
    assert_eq!(opts[0]["max-concurrent-downloads"], "5");

    // 6 is rejected with 422 and leaves stored/effective settings at 5.
    let r = h
        .patch("/api/settings")
        .json(json!({"max_concurrent": 6}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert_eq!(r.error_code(), "validation_error");
    let message = r.body["error"]["fields"]["max_concurrent"]
        .as_str()
        .expect("max_concurrent field error");
    assert!(message.contains("1–5"), "unexpected message: {message}");
    let after = h.get("/api/settings").send().await;
    assert_eq!(after.body["settings"]["max_concurrent"], 5);
    assert_eq!(after.body["effective"]["max_concurrent"], 5);

    // The lower bound 1 is valid.
    let r = h
        .patch("/api/settings")
        .json(json!({"max_concurrent": 1}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["settings"]["max_concurrent"], 1);
    assert_eq!(r.body["effective"]["max_concurrent"], 1);

    // A legacy row above the new limit (8) clamps to 5 when loaded.
    let authorized = h.app.state.config.authorized_dirs.clone();
    let mut legacy =
        modl_server::settings::load_settings(&h.app.state.db, &authorized, 16800).await;
    legacy.max_concurrent = 8;
    modl_server::settings::save_settings(&h.app.state.db, &legacy)
        .await
        .expect("save legacy settings");
    let reloaded = modl_server::settings::load_settings(&h.app.state.db, &authorized, 16800).await;
    assert_eq!(reloaded.max_concurrent, 5, "legacy >5 must clamp to 5");
    let r = h.get("/api/settings").send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(
        r.body["settings"]["max_concurrent"], 5,
        "legacy >5 must clamp to 5: {}",
        r.text
    );

    // An in-range stored value is respected (not reset to the default 2).
    legacy.max_concurrent = 4;
    modl_server::settings::save_settings(&h.app.state.db, &legacy)
        .await
        .expect("save in-range settings");
    let r = h.get("/api/settings").send().await;
    assert_eq!(r.body["settings"]["max_concurrent"], 4, "{}", r.text);
}
