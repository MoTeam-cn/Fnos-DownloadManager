//! In-memory debug log ring + a `tracing` layer that fills it.
//!
//! `main` attaches [`DebugLogLayer`] to the same subscriber that writes to stdout, so recent
//! log events stay available to the authenticated diagnostics API without changing the existing
//! stdout / `modl.log` pipeline. Entries are capped (a ring of [`RING_CAPACITY`]) and redacted
//! before they enter memory; they are redacted again when exported.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::field::{Field, Visit};
use tracing::Subscriber;
use tracing_subscriber::layer::{Context, Layer};

/// Number of entries kept in the in-memory debug log ring.
pub const RING_CAPACITY: usize = 500;
/// Longest single message kept in memory (characters, after redaction).
pub const MAX_MESSAGE_CHARS: usize = 4000;
const MAX_TARGET_CHARS: usize = 96;

/// Known log levels, from most to least severe.
pub const LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// One in-memory debug log entry. Matches `web/src/types/api.ts` `DebugLogEntry`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DebugLogEntry {
    /// Monotonic sequence number (newest = largest) within the current ring generation.
    pub seq: u64,
    /// Last time this message was seen (RFC 3339 UTC, millisecond precision).
    pub at: String,
    /// First time this message was seen.
    pub first_at: String,
    /// Lower-case level: error | warn | info | debug | trace.
    pub level: String,
    /// Module / tracing target (the `module` of the entry).
    pub target: String,
    /// Redacted message text (other tracing fields are appended as `key=value`).
    pub message: String,
    /// Consecutive identical messages are merged; this is how many occurrences were seen.
    pub repeat_count: u32,
}

/// Ring statistics exposed by `GET /api/diagnostics/logs` and `/api/diagnostics/info`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DebugLogStats {
    pub capacity: usize,
    pub count: usize,
    /// Entries evicted from the front of the ring because it was full (cumulative).
    pub dropped: u64,
    /// Total `push` calls since the ring was created or last cleared.
    pub total_pushed: u64,
    pub next_seq: u64,
    /// Rough memory footprint of the entries (message + target + fixed overhead).
    pub approx_bytes: usize,
    /// Number of ring entries per level (merged repeats count once).
    pub counts_by_level: BTreeMap<String, usize>,
}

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

/// Lower-case canonical level name; unknown values fall back to `info`.
pub fn normalize_level(level: &str) -> String {
    let lower = level.trim().to_ascii_lowercase();
    if LEVELS.contains(&lower.as_str()) {
        lower
    } else {
        "info".to_string()
    }
}

/// True when `level` is one of [`LEVELS`] (case-insensitive).
pub fn is_known_level(level: &str) -> bool {
    LEVELS.contains(&level.trim().to_ascii_lowercase().as_str())
}

fn level_name(level: tracing::Level) -> &'static str {
    match level {
        tracing::Level::ERROR => "error",
        tracing::Level::WARN => "warn",
        tracing::Level::INFO => "info",
        tracing::Level::DEBUG => "debug",
        tracing::Level::TRACE => "trace",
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

/// `tracing` layer capturing events into the global (or a provided) [`DebugLogRing`].
/// It never writes anything itself, so the existing stdout/subscriber formatting is untouched.
#[derive(Clone)]
pub struct DebugLogLayer {
    ring: Arc<DebugLogRing>,
}

impl DebugLogLayer {
    pub fn new() -> Self {
        Self {
            ring: Arc::clone(&GLOBAL),
        }
    }

    pub fn with_ring(ring: Arc<DebugLogRing>) -> Self {
        Self { ring }
    }
}

impl Default for DebugLogLayer {
    fn default() -> Self {
        Self::new()
    }
}

/// Build the layer attached in `main` next to the stdout `fmt` layer.
pub fn capture_layer() -> impl Layer<tracing_subscriber::Registry> + Send + Sync {
    DebugLogLayer::new()
}

impl<S: Subscriber> Layer<S> for DebugLogLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        let metadata = event.metadata();
        let target = metadata.target();
        // Never let diagnostics bookkeeping feed itself.
        if target.starts_with("modl_server::debug_logs") {
            return;
        }
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        let message = visitor.finish();
        let entry = self
            .ring
            .push(level_name(*metadata.level()), target, &message);
        let _ = entry;
    }
}

#[derive(Default)]
struct MessageVisitor {
    message: Option<String>,
    fields: Vec<(String, String)>,
}

impl MessageVisitor {
    fn record(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = Some(value);
        } else {
            self.fields.push((field.name().to_string(), value));
        }
    }

    fn finish(self) -> String {
        let mut out = self.message.unwrap_or_default();
        for (key, value) in self.fields {
            if value.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            let _ = write!(out, "{key}={value}");
        }
        out
    }
}

impl Visit for MessageVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.record(field, value.to_string());
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.record(field, value.to_string());
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.record(field, value.to_string());
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.record(field, value.to_string());
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.record(field, value.to_string());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record(field, format!("{value:?}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_evicts_oldest_when_full() {
        let ring = DebugLogRing::new(3);
        for index in 0..5 {
            ring.push("info", "diag::test", &format!("message {index}"));
        }
        let entries = ring.recent(None, 10);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].message, "message 4");
        assert_eq!(entries[2].message, "message 2");
        let stats = ring.stats();
        assert_eq!(stats.capacity, 3);
        assert_eq!(stats.dropped, 2);
        assert_eq!(stats.total_pushed, 5);
        assert_eq!(stats.next_seq, 5);
    }

    #[test]
    fn consecutive_identical_messages_merge_with_repeat_count() {
        let ring = DebugLogRing::new(10);
        ring.push("warn", "diag::test", "engine hiccup");
        ring.push("warn", "diag::test", "engine hiccup");
        ring.push("info", "diag::test", "other");
        ring.push("warn", "diag::test", "engine hiccup");
        let entries = ring.recent(None, 10);
        assert_eq!(entries.len(), 3);
        let merged = entries
            .iter()
            .find(|e| e.message == "engine hiccup" && e.repeat_count == 2)
            .unwrap();
        assert_eq!(merged.repeat_count, 2);
        // The later, non-consecutive occurrence is a separate entry (no merge across `other`).
        assert_eq!(
            entries
                .iter()
                .filter(|e| e.message == "engine hiccup")
                .count(),
            2
        );
        let stats = ring.stats();
        assert_eq!(stats.count, 3);
        assert_eq!(stats.total_pushed, 4);
        assert_eq!(stats.counts_by_level["warn"], 2);
        assert_eq!(stats.counts_by_level["info"], 1);
        assert_eq!(stats.counts_by_level["error"], 0);
    }

    #[test]
    fn recent_filters_by_exact_level_and_keeps_newest_first() {
        let ring = DebugLogRing::new(10);
        ring.push("info", "diag::a", "one");
        ring.push("error", "diag::a", "boom");
        ring.push("info", "diag::b", "two");
        let errors = ring.recent(Some("error"), 10);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "boom");
        let info = ring.recent(Some("INFO"), 10);
        assert_eq!(info.len(), 2);
        assert_eq!(info[0].message, "two");
        assert_eq!(info[1].message, "one");
        assert_eq!(ring.recent(None, 1).len(), 1);
    }

    #[test]
    fn messages_are_redacted_before_entering_the_ring() {
        let ring = DebugLogRing::new(10);
        let entry = ring.push(
            "info",
            "diag::test",
            "login password=hunter2 token=mdl_abcdefghijklmnopqrstuvwxyz012345",
        );
        assert!(!entry.message.contains("hunter2"));
        assert!(!entry
            .message
            .contains("mdl_abcdefghijklmnopqrstuvwxyz012345"));
        assert!(entry.message.contains("[REDACTED]"));
    }

    #[test]
    fn clear_resets_entries_and_counters() {
        let ring = DebugLogRing::new(2);
        ring.push("info", "diag::test", "a");
        ring.push("info", "diag::test", "b");
        ring.push("info", "diag::test", "c");
        assert_eq!(ring.clear(), 2);
        let stats = ring.stats();
        assert_eq!(stats.count, 0);
        assert_eq!(stats.dropped, 0);
        assert_eq!(stats.total_pushed, 0);
        assert_eq!(stats.next_seq, 0);
        assert!(ring.recent(None, 10).is_empty());
    }

    #[test]
    fn long_messages_are_truncated_without_splitting_utf8() {
        let ring = DebugLogRing::new(4);
        let huge = "测".repeat(MAX_MESSAGE_CHARS + 100);
        let entry = ring.push("info", "diag::test", &huge);
        assert!(entry.message.chars().count() <= MAX_MESSAGE_CHARS);
        assert!(entry.message.ends_with('…'));
    }

    #[test]
    fn tracing_layer_captures_events_into_a_ring_without_stdout() {
        use tracing_subscriber::layer::SubscriberExt;
        let ring = Arc::new(DebugLogRing::new(16));
        let subscriber =
            tracing_subscriber::registry().with(DebugLogLayer::with_ring(ring.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "modl_server::diag_test", answer = 42, "layer captured");
            tracing::error!(target: "modl_server::diag_test", "layer failed");
        });
        let entries = ring.recent(None, 10);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].level, "error");
        assert_eq!(entries[0].message, "layer failed");
        assert_eq!(entries[1].level, "info");
        assert_eq!(entries[1].target, "modl_server::diag_test");
        assert!(entries[1].message.contains("layer captured"));
        assert!(entries[1].message.contains("answer=42"));
    }
}
