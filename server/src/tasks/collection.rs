//! Combine aria2 task lists and aggregate task statistics.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::model::{Task, TaskMeta, TaskStats, CONFIRM_METADATA};
use super::normalize::normalize_task;

/// Combine tellActive/tellWaiting/tellStopped lists, dedupe by gid, active first.
pub fn build_tasks(
    active: &[Value],
    waiting: &[Value],
    stopped: &[Value],
    meta: &HashMap<String, TaskMeta>,
) -> Vec<Task> {
    let hidden = |gid: &str| -> bool {
        matches!(
            meta.get(gid).and_then(|meta| meta.confirm_state.as_deref()),
            Some(CONFIRM_METADATA)
        )
    };
    let mut tasks: Vec<Task> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in active {
        let gid = raw.get("gid").and_then(Value::as_str).unwrap_or("");
        if hidden(gid) {
            continue;
        }
        if let Some(task) = normalize_task(
            raw,
            None,
            meta.get(raw.get("gid").and_then(Value::as_str).unwrap_or("")),
        ) {
            if seen.insert(task.gid.clone()) {
                tasks.push(task);
            }
        }
    }
    for (position, raw) in waiting.iter().enumerate() {
        let gid = raw.get("gid").and_then(Value::as_str).unwrap_or("");
        if hidden(gid) {
            continue;
        }
        let queue_position = if raw.get("status").and_then(Value::as_str) == Some("waiting") {
            Some(position as i64 + 1)
        } else {
            None
        };
        if let Some(task) = normalize_task(raw, queue_position, meta.get(gid)) {
            if seen.insert(task.gid.clone()) {
                tasks.push(task);
            }
        }
    }
    for raw in stopped {
        let gid = raw.get("gid").and_then(Value::as_str).unwrap_or("");
        if hidden(gid) {
            continue;
        }
        if let Some(task) = normalize_task(raw, None, meta.get(gid)) {
            if seen.insert(task.gid.clone()) {
                tasks.push(task);
            }
        }
    }
    tasks
}

pub fn stats(tasks: &[Task]) -> TaskStats {
    let mut stats = TaskStats {
        total: tasks.len() as u32,
        ..TaskStats::default()
    };
    for task in tasks {
        match task.status.as_str() {
            "active" => stats.active += 1,
            "waiting" => stats.waiting += 1,
            "paused" => stats.paused += 1,
            "complete" => stats.complete += 1,
            "error" => stats.error += 1,
            _ => {}
        }
        stats.total_speed = stats.total_speed.saturating_add(task.download_speed);
    }
    stats
}
