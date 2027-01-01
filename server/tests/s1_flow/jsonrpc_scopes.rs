use serde_json::json;

use super::support::{assert_scope_audit, create_rpc_actors, RpcActors};
use crate::common::fake_aria2::INTERNAL_SECRET;
use crate::common::s1::{rpc_plain, token_param, Harness};

#[tokio::test]
async fn jsonrpc_scopes_dirs_scrub_hidden_and_multicall() {
    let h = Harness::new().await;
    let root = h.root_text();
    let RpcActors {
        read,
        add,
        control,
        manage,
        narrow,
        narrow_dir,
    } = create_rpc_actors(&h).await;

    let r = rpc_plain(
        &h,
        "aria2.tellActive",
        json!([token_param(&read)]),
        None,
        None,
    )
    .await;
    assert!(r.body["result"].is_array(), "{}", r.text);
    let r = rpc_plain(&h, "aria2.getGlobalOption", json!([]), Some(&read), None).await;
    assert!(!r.text.contains(INTERNAL_SECRET));
    let options = r.body["result"].as_object().expect("options object");
    for key in [
        "dir",
        "max-concurrent-downloads",
        "split",
        "max-connection-per-server",
        "min-split-size",
        "user-agent",
    ] {
        assert!(options.contains_key(key), "missing {key}");
    }
    for key in [
        "rpc-secret",
        "rpc-listen-port",
        "save-session",
        "input-file",
        "http-proxy",
        "all-proxy",
        "dht-file-path",
        "log",
    ] {
        assert!(!options.contains_key(key), "leaked {key}");
    }

    let r = rpc_plain(
        &h,
        "aria2.addUri",
        json!([token_param(&read), ["https://example.com/x.bin"], {"dir": root}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32003);
    assert_eq!(r.body["error"]["data"]["requiredScope"], "add");
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&add), {"max-concurrent-downloads": "2"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["data"]["requiredScope"], "manage");

    let sub = h.root.join("from-rpc");
    let sub_text = sub.to_string_lossy().into_owned();
    let r = rpc_plain(&h, "aria2.addUri", json!([token_param(&add), ["https://example.com/rpc.bin"],
        {"dir": sub_text, "out": "rpc.bin", "split": "8", "max-connection-per-server": "8", "min-split-size": "1M", "user-agent": "PikPakWeb/1.0"}]), None, None).await;
    let gid = r.body["result"].as_str().expect("gid").to_string();
    assert!(sub.is_dir());
    let options = h.fake.last_call("aria2.addUri").unwrap()[1].clone();
    assert_eq!(options["dir"], sub_text.as_str());
    assert_eq!(options["out"], "rpc.bin");
    assert_eq!(options["split"], "8");

    let outside = h.root_dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    for bad_dir in [
        outside.to_string_lossy().into_owned(),
        format!("{root}-evil"),
        format!("{root}/../evil"),
    ] {
        let before = h.fake.task_count();
        let r = rpc_plain(
            &h,
            "aria2.addUri",
            json!([token_param(&add), ["https://example.com/bad.bin"], {"dir": bad_dir}]),
            None,
            None,
        )
        .await;
        assert_eq!(r.body["error"]["code"], -32004, "{}", r.text);
        assert_eq!(h.fake.task_count(), before);
    }
    let r = rpc_plain(
        &h,
        "aria2.addUri",
        json!([token_param(&narrow), ["https://example.com/n.bin"], {"dir": root}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32004);
    let r = rpc_plain(&h, "aria2.addUri", json!([token_param(&narrow), ["https://example.com/n.bin"], {"dir": format!("{narrow_dir}/sub")}]), None, None).await;
    assert!(r.body["result"].is_string(), "{}", r.text);
    let r = rpc_plain(
        &h,
        "aria2.addUri",
        json!([token_param(&add), ["https://example.com/default.bin"], {}]),
        None,
        None,
    )
    .await;
    assert!(r.body["result"].is_string(), "{}", r.text);
    assert_eq!(
        h.fake.last_call("aria2.addUri").unwrap()[1]["dir"],
        root.as_str()
    );
    let r = rpc_plain(
        &h,
        "aria2.addUri",
        json!([token_param(&add), "not-an-array"]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32602);
    let r = rpc_plain(&h, "aria2.addUri", json!([token_param(&add), ["https://example.com/x"], {"out": "../escape.bin", "dir": root}]), None, None).await;
    assert_eq!(r.body["error"]["code"], -32602);

    for hidden in ["aria2.shutdown", "aria2.forceShutdown"] {
        let r = rpc_plain(&h, hidden, json!([token_param(&control)]), None, None).await;
        assert_eq!(r.body["error"]["code"], -32601, "{hidden}: {}", r.text);
    }
    let r = rpc_plain(
        &h,
        "aria2.bogusMethod",
        json!([token_param(&read)]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32601);
    let r = rpc_plain(
        &h,
        "aria2.pause",
        json!([token_param(&control), gid]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], json!(gid), "{}", r.text);
    let r = rpc_plain(
        &h,
        "aria2.pause",
        json!([token_param(&read), gid]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32003);
    let r = rpc_plain(
        &h,
        "aria2.unpause",
        json!([token_param(&control), gid]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], json!(gid));

    for forbidden in [
        json!({"rpc-secret": "hack"}),
        json!({"save-session": "C:/evil"}),
        json!({"input-file": "C:/evil"}),
    ] {
        let r = rpc_plain(
            &h,
            "aria2.changeGlobalOption",
            json!([token_param(&manage), forbidden]),
            None,
            None,
        )
        .await;
        assert_eq!(r.body["error"]["code"], -32602, "{}", r.text);
    }
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"dir": outside.to_string_lossy()}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32004);
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"max-concurrent-downloads": "3"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], json!("OK"), "{}", r.text);
    let settings = h.get("/api/settings").send().await;
    assert_eq!(settings.body["effective"]["max_concurrent"], 3);
    let managed = h.root.join("managed");
    let managed_text = managed.to_string_lossy().into_owned();
    let r = rpc_plain(
        &h,
        "aria2.changeGlobalOption",
        json!([token_param(&manage), {"dir": managed_text}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["result"], json!("OK"), "{}", r.text);
    assert!(managed.is_dir());
    let settings = h.get("/api/settings").send().await;
    assert_eq!(
        settings.body["effective"]["default_dir"],
        managed_text.as_str()
    );

    let r = rpc_plain(
        &h,
        "aria2.changeOption",
        json!([token_param(&manage), gid, {"dir": outside.to_string_lossy()}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32004);
    let r = rpc_plain(
        &h,
        "aria2.changeOption",
        json!([token_param(&manage), gid, {"rpc-secret": "x"}]),
        None,
        None,
    )
    .await;
    assert_eq!(r.body["error"]["code"], -32602);
    let r = rpc_plain(
        &h,
        "aria2.getOption",
        json!([token_param(&read), gid]),
        None,
        None,
    )
    .await;
    let option = r.body["result"].as_object().expect("getOption object");
    assert!(
        option.contains_key("dir")
            && !option.contains_key("rpc-secret")
            && !option.contains_key("http-proxy")
    );

    let multicall = json!([[
        {"methodName": "aria2.tellActive", "params": []},
        {"methodName": "aria2.addUri", "params": [["https://example.com/mc.bin"], {}]},
        {"methodName": "aria2.shutdown", "params": []},
        {"methodName": "aria2.getVersion", "params": []}
    ]]);
    let r = rpc_plain(&h, "system.multicall", multicall, Some(&read), None).await;
    let result = r.body["result"].as_array().expect("multicall result array");
    assert_eq!(result.len(), 4);
    assert!(
        result[0].is_array() && result[0][0].is_array(),
        "tellActive slot: {}",
        result[0]
    );
    assert_eq!(result[1]["error"]["code"], -32003);
    assert_eq!(result[1]["error"]["data"]["requiredScope"], "add");
    assert_eq!(result[2]["error"]["code"], -32601);
    assert_eq!(result[3][0]["version"], "1.37.0");
    let per_subcall = json!([[
        {"methodName": "aria2.tellActive", "params": [token_param(&read)]},
        {"methodName": "aria2.tellActive", "params": []}
    ]]);
    let r = rpc_plain(&h, "system.multicall", per_subcall, None, None).await;
    let result = r.body["result"].as_array().expect("multicall result array");
    assert!(result[0][0].is_array(), "{}", result[0]);
    assert_eq!(result[1]["error"]["code"], -32001);

    let listed = h.get("/api/tokens").send().await;
    assert_scope_audit(listed.body["activity"].as_array().unwrap());
}
