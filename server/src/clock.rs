//! Time helpers. All persisted timestamps are RFC 3339 UTC strings; comparisons use unix seconds.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// Injectable clock so tests can exercise expiry without sleeping.
pub trait Clock: Send + Sync {
    fn now_unix(&self) -> i64;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

/// Manually controlled clock for tests.
#[derive(Debug)]
pub struct ManualClock {
    now: AtomicI64,
}

impl ManualClock {
    pub fn new(now_unix: i64) -> Self {
        Self {
            now: AtomicI64::new(now_unix),
        }
    }

    pub fn advance(&self, seconds: i64) {
        self.now.fetch_add(seconds, Ordering::SeqCst);
    }

    pub fn set(&self, now_unix: i64) {
        self.now.store(now_unix, Ordering::SeqCst);
    }

    pub fn now_unix(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}

impl Clock for ManualClock {
    fn now_unix(&self) -> i64 {
        ManualClock::now_unix(self)
    }
}

/// Format unix seconds as RFC 3339 UTC, e.g. `2026-12-30T09:00:00Z`.
pub fn format_rfc3339(unix_seconds: i64) -> String {
    OffsetDateTime::from_unix_timestamp(unix_seconds)
        .expect("unix timestamp out of range")
        .format(&Rfc3339)
        .expect("RFC 3339 formatting cannot fail")
}

/// Parse an RFC 3339 timestamp into unix seconds.
pub fn parse_rfc3339(value: &str) -> Option<i64> {
    OffsetDateTime::parse(value, &Rfc3339)
        .ok()
        .map(|dt| dt.unix_timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_utc_timestamps() {
        let ts = 1_800_000_123;
        let text = format_rfc3339(ts);
        assert_eq!(text, "2027-01-15T08:02:03Z");
        assert_eq!(parse_rfc3339(&text), Some(ts));
    }

    #[test]
    fn rejects_garbage_timestamps() {
        assert_eq!(parse_rfc3339("not a date"), None);
        assert_eq!(parse_rfc3339(""), None);
    }

    #[test]
    fn manual_clock_moves() {
        let clock = ManualClock::new(100);
        assert_eq!(clock.now_unix(), 100);
        clock.advance(25);
        assert_eq!(clock.now_unix(), 125);
        clock.set(7);
        assert_eq!(clock.now_unix(), 7);
    }
}
