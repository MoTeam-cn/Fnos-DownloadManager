//! Fixed-capacity ring of redacted debug log entries.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use super::model::{
    normalize_level, DebugLogEntry, DebugLogStats, LEVELS, MAX_MESSAGE_CHARS, MAX_TARGET_CHARS,
};

struct RingState {
    entries: VecDeque<DebugLogEntry>,
    next_seq: u64,
    dropped: u64,
    total_pushed: u64,
}

/// Fixed-capacity ring of redacted debug log entries. Cheap to share behind an `Arc`.
pub struct DebugLogRing {
    capacity: usize,
    state: Mutex<RingState>,
}

impl DebugLogRing {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            state: Mutex::new(RingState {
                entries: VecDeque::new(),
                next_seq: 0,
                dropped: 0,
                total_pushed: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RingState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Append one entry. Consecutive identical `(level, target, message)` entries are merged
    /// into the previous row by incrementing `repeat_count` and refreshing `at`.
    pub fn push(&self, level: &str, target: &str, message: &str) -> DebugLogEntry {
        let level = normalize_level(level);
        let target = truncate_chars(target.trim(), MAX_TARGET_CHARS);
        let message = truncate_chars(&crate::diagnostics::redact_text(message), MAX_MESSAGE_CHARS);
        let now = now_rfc3339();
        let mut state = self.lock();
        state.total_pushed = state.total_pushed.saturating_add(1);
        if let Some(last) = state.entries.back_mut() {
            if last.level == level && last.target == target && last.message == message {
                last.repeat_count = last.repeat_count.saturating_add(1);
                last.at = now;
                return last.clone();
            }
        }
        state.next_seq = state.next_seq.saturating_add(1);
        let entry = DebugLogEntry {
            seq: state.next_seq,
            at: now.clone(),
            first_at: now,
            level,
            target,
            message,
            repeat_count: 1,
        };
        if state.entries.len() >= self.capacity {
            state.entries.pop_front();
            state.dropped = state.dropped.saturating_add(1);
        }
        state.entries.push_back(entry.clone());
        entry
    }

    /// Newest-first snapshot, optionally filtered to one exact level.
    pub fn recent(&self, level: Option<&str>, limit: usize) -> Vec<DebugLogEntry> {
        let wanted = level.map(normalize_level);
        let state = self.lock();
        state
            .entries
            .iter()
            .rev()
            .filter(|entry| wanted.as_deref().is_none_or(|l| entry.level == l))
            .take(limit)
            .cloned()
            .collect()
    }

    /// All entries, newest first.
    pub fn snapshot_all(&self) -> Vec<DebugLogEntry> {
        let state = self.lock();
        state.entries.iter().rev().cloned().collect()
    }

    pub fn stats(&self) -> DebugLogStats {
        let state = self.lock();
        let mut counts_by_level: BTreeMap<String, usize> =
            LEVELS.iter().map(|l| (l.to_string(), 0)).collect();
        let mut approx_bytes = 0usize;
        for entry in &state.entries {
            *counts_by_level.entry(entry.level.clone()).or_insert(0) += 1;
            approx_bytes = approx_bytes
                .saturating_add(entry.message.len())
                .saturating_add(entry.target.len())
                .saturating_add(64);
        }
        DebugLogStats {
            capacity: self.capacity,
            count: state.entries.len(),
            dropped: state.dropped,
            total_pushed: state.total_pushed,
            next_seq: state.next_seq,
            approx_bytes,
            counts_by_level,
        }
    }

    /// Drop every in-memory entry and reset the counters. Returns how many entries were removed.
    pub fn clear(&self) -> usize {
        let mut state = self.lock();
        let cleared = state.entries.len();
        state.entries.clear();
        state.next_seq = 0;
        state.dropped = 0;
        state.total_pushed = 0;
        cleared
    }
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        value.to_string()
    } else {
        let mut out: String = value.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// RFC 3339 UTC timestamp with millisecond precision, e.g. `2026-12-31T04:20:00.123Z`.
fn now_rfc3339() -> String {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let base = crate::clock::format_rfc3339(elapsed.as_secs() as i64);
    let trimmed = base.strip_suffix('Z').unwrap_or(&base);
    format!("{trimmed}.{:03}Z", elapsed.subsec_millis())
}
