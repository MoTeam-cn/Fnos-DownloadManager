//! Process-wide debug log ring and its convenience accessors.

use std::sync::{Arc, LazyLock};

use super::model::{DebugLogEntry, DebugLogStats, RING_CAPACITY};
use super::ring::DebugLogRing;

static GLOBAL: LazyLock<Arc<DebugLogRing>> =
    LazyLock::new(|| Arc::new(DebugLogRing::new(RING_CAPACITY)));

/// Global ring backing the diagnostics endpoints. Tests can use [`DebugLogRing::new`] directly.
pub fn global() -> Arc<DebugLogRing> {
    Arc::clone(&GLOBAL)
}

pub fn push(level: &str, target: &str, message: &str) -> DebugLogEntry {
    GLOBAL.push(level, target, message)
}

pub fn recent(level: Option<&str>, limit: usize) -> Vec<DebugLogEntry> {
    GLOBAL.recent(level, limit)
}

pub fn snapshot_all() -> Vec<DebugLogEntry> {
    GLOBAL.snapshot_all()
}

pub fn stats() -> DebugLogStats {
    GLOBAL.stats()
}

pub fn clear() -> usize {
    GLOBAL.clear()
}
