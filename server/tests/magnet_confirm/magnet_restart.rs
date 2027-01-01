use super::*;

#[tokio::test]
async fn pending_confirmation_survives_a_server_restart_and_can_still_be_confirmed() {
    let h = Harness::new().await;
    let (mgid, _) = add_magnet(&h).await;
    let dgid = h.fake.resolve_magnet(&mgid);
    let snap = snapshot(&h).await;
    assert_eq!(task(&snap, &dgid)["awaitingConfirmation"], true);

    // A fresh AppState + router over the same SQLite file + aria2 state = a process restart.
    let restarted = restart_app(&h).await;
    let (status, body) = call_json(&restarted, &h.access, Method::GET, "/api/snapshot", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let tasks = body["tasks"].as_array().expect("tasks");
    assert_eq!(tasks.len(), 1, "{body}");
    assert_eq!(tasks[0]["gid"], dgid.as_str());
    assert_eq!(tasks[0]["awaitingConfirmation"], true);
    assert_eq!(tasks[0]["metadataGid"], mgid.as_str());
    assert_eq!(tasks[0]["filesCount"], 3);

    let (status, body) = call_json(
        &restarted,
        &h.access,
        Method::POST,
        &format!("/api/tasks/{dgid}/confirm"),
        Some(json!({ "fileIndexes": [2] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["selectedFiles"], json!([2]));
    assert_eq!(
        h.fake.effective_option(&dgid, "select-file"),
        Some(json!("2"))
    );
    // The original router (the pre-restart instance) reads the same persisted state.
    let snap = snapshot(&h).await;
    assert!(task(&snap, &dgid).get("awaitingConfirmation").is_none());
    assert_eq!(task(&snap, &dgid)["status"], "active");
}
