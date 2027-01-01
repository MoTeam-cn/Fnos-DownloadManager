//! Unit tests for the debug log ring, truncation and tracing capture.

use std::sync::Arc;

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
    let subscriber = tracing_subscriber::registry().with(DebugLogLayer::with_ring(ring.clone()));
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
