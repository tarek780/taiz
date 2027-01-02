//! Deterministic clock abstraction for cache freshness, TTL, and expiry testing (`WP-014`).

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;

/// Time source used by cache metadata and storage providers.
pub trait CacheClock: Send + Sync {
    /// Returns current Unix timestamp in seconds.
    fn now_unix_secs(&self) -> u64;

    /// Returns current Unix timestamp as a [`SystemTime`].
    fn now_system_time(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.now_unix_secs())
    }
}

/// Production clock backed by [`SystemTime::now`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemCacheClock;

impl CacheClock for SystemCacheClock {
    fn now_unix_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    fn now_system_time(&self) -> SystemTime {
        SystemTime::now()
    }
}

/// Deterministic test clock supporting explicit advancement.
#[derive(Debug, Clone)]
pub struct ManualCacheClock {
    now_secs: Arc<Mutex<u64>>,
}

impl ManualCacheClock {
    /// Creates a manual clock initialized to `initial_unix_secs`.
    #[must_use]
    pub fn new(initial_unix_secs: u64) -> Self {
        Self {
            now_secs: Arc::new(Mutex::new(initial_unix_secs)),
        }
    }

    /// Advances the clock forward by `delta`.
    pub fn advance(&self, delta: Duration) {
        let mut guard = self.now_secs.lock();
        *guard = guard.saturating_add(delta.as_secs());
    }

    /// Sets the clock to an exact Unix timestamp in seconds.
    pub fn set(&self, unix_secs: u64) {
        *self.now_secs.lock() = unix_secs;
    }
}

impl CacheClock for ManualCacheClock {
    fn now_unix_secs(&self) -> u64 {
        *self.now_secs.lock()
    }
}
