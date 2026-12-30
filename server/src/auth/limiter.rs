//! In-memory per-IP failed-login limiter with exponential backoff.
//!
//! The first `free_attempts` failures are not delayed. Every further failure sets
//! `next_allowed_at = now + min(base * 2^(failures - free_attempts), max)`.
//! A successful login clears the entry. State is process-local and resets on restart.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginLimitConfig {
    /// Failures allowed without any delay.
    pub free_attempts: u32,
    /// First backoff step (doubles per additional failure).
    pub base_delay_seconds: u64,
    /// Upper bound for the backoff.
    pub max_delay_seconds: u64,
    /// Entries idle for longer than this are pruned.
    pub entry_ttl_seconds: i64,
}

impl Default for LoginLimitConfig {
    fn default() -> Self {
        Self {
            free_attempts: 5,
            base_delay_seconds: 1,
            max_delay_seconds: 300,
            entry_ttl_seconds: 3_600,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Attempt {
    failures: u32,
    next_allowed_at: i64,
    last_failure_at: i64,
}

#[derive(Debug)]
pub struct LoginLimiter {
    config: LoginLimitConfig,
    attempts: Mutex<HashMap<IpAddr, Attempt>>,
}

impl LoginLimiter {
    pub fn new(config: LoginLimitConfig) -> Self {
        Self {
            config,
            attempts: Mutex::new(HashMap::new()),
        }
    }

    /// `Err(retry_after_seconds)` while the caller is inside a backoff window.
    pub fn check(&self, ip: IpAddr, now: i64) -> Result<(), u64> {
        let mut map = self.lock();
        Self::prune(&mut map, now, self.config.entry_ttl_seconds);
        if let Some(attempt) = map.get(&ip) {
            if now < attempt.next_allowed_at {
                return Err((attempt.next_allowed_at - now).max(1) as u64);
            }
        }
        Ok(())
    }

    /// Record one failed password check and arm the exponential backoff.
    pub fn record_failure(&self, ip: IpAddr, now: i64) {
        let mut map = self.lock();
        let attempt = map.entry(ip).or_default();
        attempt.failures = attempt.failures.saturating_add(1);
        attempt.last_failure_at = now;
        if attempt.failures >= self.config.free_attempts {
            let exponent = attempt.failures - self.config.free_attempts;
            let factor = 1u64.checked_shl(exponent.min(30)).unwrap_or(u64::MAX);
            let delay = self
                .config
                .base_delay_seconds
                .max(1)
                .saturating_mul(factor)
                .min(self.config.max_delay_seconds.max(1));
            attempt.next_allowed_at = now.saturating_add(delay as i64);
        }
    }

    /// A successful login clears the IP history.
    pub fn record_success(&self, ip: IpAddr) {
        let mut map = self.lock();
        map.remove(&ip);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<IpAddr, Attempt>> {
        self.attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn prune(map: &mut HashMap<IpAddr, Attempt>, now: i64, ttl: i64) {
        if map.is_empty() {
            return;
        }
        let cutoff = now.saturating_sub(ttl.max(1));
        map.retain(|_, attempt| attempt.last_failure_at >= cutoff || attempt.next_allowed_at > now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, last))
    }

    fn config() -> LoginLimitConfig {
        LoginLimitConfig {
            free_attempts: 3,
            base_delay_seconds: 1,
            max_delay_seconds: 4,
            entry_ttl_seconds: 3600,
        }
    }

    #[test]
    fn backoff_grows_exponentially_and_is_capped() {
        let limiter = LoginLimiter::new(config());
        let addr = ip(1);
        assert!(limiter.check(addr, 100).is_ok());
        limiter.record_failure(addr, 100);
        assert!(limiter.check(addr, 100).is_ok()); // 1 failure: still free
        limiter.record_failure(addr, 100);
        assert!(limiter.check(addr, 100).is_ok()); // 2 failures: still free
        limiter.record_failure(addr, 100); // 3rd failure -> 1s
        assert_eq!(limiter.check(addr, 100), Err(1));
        assert!(limiter.check(addr, 101).is_ok());
        limiter.record_failure(addr, 101); // 4th -> 2s
        assert_eq!(limiter.check(addr, 101), Err(2));
        assert_eq!(limiter.check(addr, 102), Err(1));
        limiter.record_failure(addr, 103); // 5th -> 4s
        assert_eq!(limiter.check(addr, 103), Err(4));
        limiter.record_failure(addr, 107); // 6th -> capped at 4s
        assert_eq!(limiter.check(addr, 107), Err(4));
        assert!(limiter.check(addr, 111).is_ok());
    }

    #[test]
    fn success_resets_and_ips_are_independent() {
        let limiter = LoginLimiter::new(config());
        let a = ip(1);
        let b = ip(2);
        for _ in 0..4 {
            limiter.record_failure(a, 100);
        }
        assert!(limiter.check(a, 100).is_err());
        assert!(limiter.check(b, 100).is_ok());
        limiter.record_success(a);
        assert!(limiter.check(a, 100).is_ok());
        limiter.record_failure(a, 100);
        assert!(limiter.check(a, 100).is_ok()); // counter restarted
    }
}
