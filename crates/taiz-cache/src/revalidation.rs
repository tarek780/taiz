//! Bounded background revalidation & RFC 5861 `stale-if-error` helpers (`WP-015` §6).

use std::collections::HashSet;

use parking_lot::Mutex;

use crate::entry::CacheEntry;
use crate::key::CacheKey;
use crate::metadata::FreshnessState;

/// Prevents revalidation stampedes by bounding concurrent background refreshes per key
/// and globally across the process.
pub struct RevalidationGuard {
    max_concurrent: usize,
    inflight: Mutex<HashSet<CacheKey>>,
}

impl RevalidationGuard {
    /// Creates a new [`RevalidationGuard`] capped at `max_concurrent` active refreshes.
    #[must_use]
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            max_concurrent,
            inflight: Mutex::new(HashSet::new()),
        }
    }

    /// Attempts to claim a background refresh slot for `key`.
    /// Returns `Some(RevalidationSlot)` if permitted, or `None` if already refreshing or saturated.
    #[must_use]
    pub fn try_claim(&self, key: CacheKey) -> Option<RevalidationSlot<'_>> {
        let mut set = self.inflight.lock();
        if set.len() >= self.max_concurrent || set.contains(&key) {
            return None;
        }
        set.insert(key.clone());
        Some(RevalidationSlot { guard: self, key })
    }

    /// Returns the number of currently active background revalidations.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.inflight.lock().len()
    }
}

/// RAII token releasing the background revalidation slot on completion or drop.
pub struct RevalidationSlot<'a> {
    guard: &'a RevalidationGuard,
    key: CacheKey,
}

impl Drop for RevalidationSlot<'_> {
    fn drop(&mut self) {
        self.guard.inflight.lock().remove(&self.key);
    }
}

/// Returns `true` if `stale_entry` may legally be served when upstream fails with a
/// transient error or `500`/`502`/`503`/`504` status (RFC 5861 `stale-if-error`).
#[must_use]
pub fn can_serve_stale_if_error(
    allow_policy: bool,
    stale_entry: &CacheEntry,
    now_unix_secs: u64,
    upstream_status: Option<u16>,
) -> bool {
    if !allow_policy {
        return false;
    }
    if let Some(status) = upstream_status
        && !matches!(status, 500 | 502 | 503 | 504)
    {
        return false;
    }
    matches!(
        stale_entry.metadata.freshness_at(now_unix_secs),
        FreshnessState::StaleWhileRevalidate { .. }
            | FreshnessState::Stale {
                allow_stale_if_error: true,
                ..
            }
    )
}
