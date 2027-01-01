use serde_json::Value;

use crate::settings::*;

#[test]
fn aria2_option_mapping_round_trips() {
    let settings = AppSettings {
        default_dir: "/vol1/1000/Downloads".to_string(),
        max_concurrent: 4,
        global_download_limit: 100,
        split: 8,
        max_connection_per_server: 6,
        file_allocation: "falloc".to_string(),
        listen_port: 16800,
        allowed_origins: vec![PIKPAK_DEFAULT_ORIGIN.to_string()],
    };
    let options = aria2_global_options(&settings);
    assert_eq!(options["max-concurrent-downloads"], "4");
    assert_eq!(options["max-overall-download-limit"], "102400");
    assert_eq!(options["split"], "8");
    assert_eq!(options["max-connection-per-server"], "6");
    assert_eq!(options["file-allocation"], "falloc");
    assert_eq!(options["dir"], "/vol1/1000/Downloads");

    let mut global = serde_json::Map::new();
    global.insert("max-concurrent-downloads".into(), Value::String("3".into()));
    global.insert(
        "max-overall-download-limit".into(),
        Value::String("2048".into()),
    );
    global.insert("split".into(), Value::String("2".into()));
    global.insert(
        "max-connection-per-server".into(),
        Value::String("4".into()),
    );
    global.insert("file-allocation".into(), Value::String("none".into()));
    global.insert(
        "dir".into(),
        Value::String("/vol1/1000/Downloads/actual".into()),
    );
    let effective = effective_from_global_option(&settings, &global, 16999);
    assert_eq!(effective.max_concurrent, 3);
    assert_eq!(effective.global_download_limit, 2);
    assert_eq!(effective.split, 2);
    assert_eq!(effective.max_connection_per_server, 4);
    assert_eq!(effective.file_allocation, "none");
    assert_eq!(effective.default_dir, "/vol1/1000/Downloads/actual");
    assert_eq!(effective.listen_port, 16999);
    assert_eq!(effective.allowed_origins, settings.allowed_origins);

    // An invalid engine value never overrides the saved value.
    global.insert("file-allocation".into(), Value::String("posix".into()));
    let fallback = effective_from_global_option(&settings, &global, 16999);
    assert_eq!(fallback.file_allocation, "falloc");
}

#[test]
fn rpc_global_options_map_to_settings_patch() {
    let options = serde_json::json!({
        "max-concurrent-downloads": "5",
        "max-overall-download-limit": "204800",
        "max-connection-per-server": 6,
        "file-allocation": "none",
        "dir": "/vol1/1000/Downloads/rpc",
        "max-overall-upload-limit": "1024"
    });
    let patch = settings_patch_from_rpc_global_options(options.as_object().unwrap())
        .expect("mapped options")
        .expect("some settings patch");
    assert_eq!(patch.max_concurrent, Some(5));
    assert_eq!(patch.global_download_limit, Some(200));
    assert_eq!(patch.split, None);
    assert_eq!(patch.max_connection_per_server, Some(6));
    assert_eq!(patch.file_allocation.as_deref(), Some("none"));
    assert_eq!(
        patch.default_dir.as_deref(),
        Some("/vol1/1000/Downloads/rpc")
    );
    assert_eq!(patch.listen_port, None);
    assert_eq!(patch.allowed_origins, None);

    let zero = serde_json::json!({"max-overall-download-limit": "0"});
    let patch = settings_patch_from_rpc_global_options(zero.as_object().unwrap())
        .expect("mapped zero")
        .expect("some settings patch");
    assert_eq!(patch.global_download_limit, Some(0));

    let unrelated = serde_json::json!({"max-overall-upload-limit": "1024", "user-agent": "UA"});
    assert!(
        settings_patch_from_rpc_global_options(unrelated.as_object().unwrap())
            .expect("no mapped fields")
            .is_none()
    );

    let bad = serde_json::json!({"max-concurrent-downloads": "abc"});
    assert!(settings_patch_from_rpc_global_options(bad.as_object().unwrap()).is_err());

    let bad_allocation = serde_json::json!({"file-allocation": "posix"});
    let errors = settings_patch_from_rpc_global_options(bad_allocation.as_object().unwrap())
        .expect_err("invalid file-allocation must be a field error");
    assert_eq!(errors[0].0, "file_allocation");
    let bad_type = serde_json::json!({"file-allocation": 1});
    assert!(settings_patch_from_rpc_global_options(bad_type.as_object().unwrap()).is_err());
}
