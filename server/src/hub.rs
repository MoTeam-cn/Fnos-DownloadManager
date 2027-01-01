//! SSE state hub: polls aria2 at <=1s when subscribers exist, diffs task snapshots and
//! broadcasts `delta` events ({upsert, remove, engine, stats}). No SQLite writes per poll.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, watch, Notify};

use crate::engine::EngineInfo;
use crate::state::AppState;
use crate::tasks::{fetch_snapshot, stats, Task, TaskStats};

pub const POLL_INTERVAL: Duration = Duration::from_secs(1);
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeltaEvent {
    pub upsert: Vec<Task>,
    pub remove: Vec<String>,
    pub engine: EngineInfo,
    pub stats: TaskStats,
}

pub struct Hub {
    tx: broadcast::Sender<DeltaEvent>,
    subscribers: AtomicUsize,
    wake: Notify,
    started: AtomicBool,
    shutdown: watch::Sender<bool>,
}

/// Decrements the subscriber count when the SSE connection task ends.
pub struct HubGuard {
    hub: Arc<Hub>,
}

impl Drop for HubGuard {
    fn drop(&mut self) {
        self.hub.subscribers.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Hub {
    pub fn new() -> Arc<Self> {
        let (tx, _) = broadcast::channel(64);
        let (shutdown, _) = watch::channel(false);
        Arc::new(Self {
            tx,
            subscribers: AtomicUsize::new(0),
            wake: Notify::new(),
            started: AtomicBool::new(false),
            shutdown,
        })
    }

    /// Tell every SSE stream to end so axum graceful shutdown can drain HTTP connections.
    pub fn begin_shutdown(&self) {
        let _ = self.shutdown.send(true);
    }

    /// Receives `true` once the server starts shutting down.
    pub fn shutdown_receiver(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn start(self: &Arc<Self>, state: AppState) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let hub = self.clone();
        tokio::spawn(async move {
            hub.poll_loop(state).await;
        });
    }

    /// Subscribe to deltas. The guard must live as long as the SSE connection.
    pub fn subscribe(self: &Arc<Self>) -> (broadcast::Receiver<DeltaEvent>, HubGuard) {
        self.subscribers.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_one();
        (self.tx.subscribe(), HubGuard { hub: self.clone() })
    }

    pub fn subscriber_count(&self) -> usize {
        self.subscribers.load(Ordering::SeqCst)
    }

    /// Wake the poller immediately after a mutation (best-effort latency improvement).
    pub fn notify(&self) {
        self.wake.notify_one();
    }

    async fn poll_loop(self: Arc<Self>, state: AppState) {
        let mut last_tasks: HashMap<String, String> = HashMap::new();
        let mut last_engine: Option<String> = None;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(POLL_INTERVAL) => {}
                _ = self.wake.notified() => {}
            }
            if self.subscribers.load(Ordering::SeqCst) == 0 {
                continue;
            }
            let snapshot = match fetch_snapshot(&state).await {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    tracing::debug!(error = %error, "SSE poll skipped: snapshot unavailable");
                    continue;
                }
            };
            let engine = snapshot
                .engine
                .clone()
                .unwrap_or_else(|| state.engine.engine_info());
            let engine_signature = serde_json::to_string(&engine).unwrap_or_default();
            let engine_changed = last_engine.as_deref() != Some(engine_signature.as_str());

            let mut upsert: Vec<Task> = Vec::new();
            let mut current: HashMap<String, String> = HashMap::with_capacity(snapshot.tasks.len());
            let mut current_gids: HashSet<String> = HashSet::with_capacity(snapshot.tasks.len());
            for task in &snapshot.tasks {
                let signature = serde_json::to_string(task).unwrap_or_default();
                if last_tasks.get(&task.gid) != Some(&signature) {
                    upsert.push(task.clone());
                }
                current_gids.insert(task.gid.clone());
                current.insert(task.gid.clone(), signature);
            }
            let mut remove: Vec<String> = last_tasks
                .keys()
                .filter(|gid| !current_gids.contains(*gid))
                .cloned()
                .collect();
            remove.sort();
            last_tasks = current;
            last_engine = Some(engine_signature);

            if upsert.is_empty() && remove.is_empty() && !engine_changed {
                continue;
            }
            let delta = DeltaEvent {
                upsert,
                remove,
                engine,
                stats: stats(&snapshot.tasks),
            };
            // No receivers: send fails, which is fine (drop the event).
            let _ = self.tx.send(delta);
        }
    }
}
