//! Fake aria2 option and lifecycle methods: changeOption, pause/unpause, remove and purge.

use serde_json::{json, Value};

use super::state::FakeState;

pub(super) fn change_global_option(
    state: &mut FakeState,
    rest: &[Value],
) -> Result<Value, (i64, String)> {
    if let Some(Value::Object(options)) = rest.first() {
        for (key, value) in options {
            state.global.insert(key.clone(), value.clone());
        }
        Ok(json!("OK"))
    } else {
        Err((-32602, "invalid options".into()))
    }
}

pub(super) fn change_option(state: &mut FakeState, rest: &[Value]) -> Result<Value, (i64, String)> {
    let gid = rest.first().and_then(Value::as_str).unwrap_or("");
    if state.tasks.iter().any(|task| task["gid"] == gid) {
        if let Some(Value::Object(options)) = rest.get(1) {
            state
                .options
                .entry(gid.to_string())
                .or_default()
                .extend(options.clone());
            if let Some(select) = options.get("select-file").and_then(Value::as_str) {
                let selected: Vec<&str> = select.split(',').map(str::trim).collect();
                if let Some(task) = state.tasks.iter_mut().find(|task| task["gid"] == gid) {
                    if let Some(files) = task.get_mut("files").and_then(Value::as_array_mut) {
                        for file in files {
                            let index = file["index"].as_str().unwrap_or("");
                            file["selected"] = json!(if selected.contains(&index) {
                                "true"
                            } else {
                                "false"
                            });
                        }
                    }
                }
            }
        }
        Ok(json!("OK"))
    } else {
        Err((1, format!("GID#{gid} is not found")))
    }
}

pub(super) fn pause(state: &mut FakeState, rest: &[Value]) -> Result<Value, (i64, String)> {
    let gid = rest.first().and_then(Value::as_str).unwrap_or("");
    match state.tasks.iter_mut().find(|task| task["gid"] == gid) {
        Some(task) if task["status"] == "active" || task["status"] == "waiting" => {
            task["status"] = json!("paused");
            Ok(json!(gid))
        }
        Some(_) => Err((1, format!("GID#{gid} cannot be paused now"))),
        None => Err((1, format!("GID#{gid} is not found"))),
    }
}

pub(super) fn unpause(state: &mut FakeState, rest: &[Value]) -> Result<Value, (i64, String)> {
    let gid = rest.first().and_then(Value::as_str).unwrap_or("");
    match state.tasks.iter_mut().find(|task| task["gid"] == gid) {
        Some(task) if task["status"] == "paused" => {
            task["status"] = json!("active");
            Ok(json!(gid))
        }
        Some(_) => Err((1, format!("GID#{gid} cannot be unpaused now"))),
        None => Err((1, format!("GID#{gid} is not found"))),
    }
}

pub(super) fn pause_all(state: &mut FakeState) -> Value {
    for task in &mut state.tasks {
        if task["status"] == "active" || task["status"] == "waiting" {
            task["status"] = json!("paused");
        }
    }
    json!("OK")
}

pub(super) fn unpause_all(state: &mut FakeState) -> Value {
    for task in &mut state.tasks {
        if task["status"] == "paused" {
            task["status"] = json!("active");
        }
    }
    json!("OK")
}

pub(super) fn remove(state: &mut FakeState, rest: &[Value]) -> Result<Value, (i64, String)> {
    let gid = rest
        .first()
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if let Some(index) = state.tasks.iter().position(|task| task["gid"] == gid) {
        state.tasks.remove(index);
        Ok(json!(gid))
    } else {
        Err((1, format!("GID#{gid} is not found")))
    }
}

pub(super) fn purge_download_result(state: &mut FakeState) -> Value {
    state.tasks.retain(|task| {
        !matches!(
            task["status"].as_str().unwrap_or(""),
            "complete" | "error" | "removed"
        )
    });
    json!("OK")
}
