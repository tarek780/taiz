//! Bounded cache telemetry bridging to `taiz-observability::cache_contracts` (`WP-014`, `WP-015`).
//!
//! Strictly avoids cache keys, raw URLs, query strings, cookies, and authorization headers
//! in metric labels and tracing events.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use taiz_observability::{CacheOperation, CacheTelemetrySink, CacheTier};

/// Atomic bounded counters plus optional [`CacheTelemetrySink`] forwarding.
pub struct CacheMetrics {
    sink: Option<Arc<dyn CacheTelemetrySink>>,
    hits: AtomicU64,
    misses: AtomicU64,
    bypasses: AtomicU64,
    stores: AtomicU64,
    evictions: AtomicU64,
    expired: AtomicU64,
    purges: AtomicU64,
    revalidations: AtomicU64,
    stale_served: AtomicU64,
    provider_errors: AtomicU64,
    coalesced: AtomicU64,
    bytes_served: AtomicU64,
    bytes_stored: AtomicU64,
}

/// Read-only snapshot of [`CacheMetrics`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheMetricsSnapshot {
    /// Fresh cache hits.
    pub hits: u64,
    /// Cache misses.
    pub misses: u64,
    /// Policy or request bypasses.
    pub bypasses: u64,
    /// Stored responses.
    pub stores: u64,
    /// Capacity evictions.
    pub evictions: u64,
    /// Expired entries removed.
    pub expired: u64,
    /// Explicit purges.
    pub purges: u64,
    /// Conditional revalidations / 304 responses.
    pub revalidations: u64,
    /// Stale responses served under SWR / stale-if-error.
    pub stale_served: u64,
    /// Provider backend errors (failed open).
    pub provider_errors: u64,
    /// Requests coalesced by single-flight.
    pub coalesced: u64,
    /// Total response bytes served from cache.
    pub bytes_served: u64,
    /// Total response bytes written to cache.
    pub bytes_stored: u64,
}

impl CacheMetrics {
    /// Creates a new metrics handle with an optional external [`CacheTelemetrySink`].
    #[must_use]
    pub fn new(sink: Option<Arc<dyn CacheTelemetrySink>>) -> Arc<Self> {
        Arc::new(Self {
            sink,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            bypasses: AtomicU64::new(0),
            stores: AtomicU64::new(0),
            evictions: AtomicU64::new(0),
            expired: AtomicU64::new(0),
            purges: AtomicU64::new(0),
            revalidations: AtomicU64::new(0),
            stale_served: AtomicU64::new(0),
            provider_errors: AtomicU64::new(0),
            coalesced: AtomicU64::new(0),
            bytes_served: AtomicU64::new(0),
            bytes_stored: AtomicU64::new(0),
        })
    }

    /// Records a bounded cache operation with zero high-cardinality labels.
    pub fn record(&self, tier: CacheTier, op: CacheOperation, latency: Duration) {
        match op {
            CacheOperation::Hit => {
                self.hits.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::Miss => {
                self.misses.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::Bypass => {
                self.bypasses.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::Write | CacheOperation::Update => {
                self.stores.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::Evict => {
                self.evictions.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::Expire => {
                self.expired.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::Purge => {
                self.purges.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::Revalidate => {
                self.revalidations.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::StaleServed => {
                self.stale_served.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::ProviderError => {
                self.provider_errors.fetch_add(1, Ordering::Relaxed);
            }
            CacheOperation::LockContention => {
                self.coalesced.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Some(ref sink) = self.sink {
            sink.record_cache_operation(tier, op, latency);
        }
    }

    /// Records response body bytes served from cache.
    pub fn record_bytes_served(&self, bytes: u64) {
        self.bytes_served.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Records response body bytes stored in cache.
    pub fn record_bytes_stored(&self, bytes: u64) {
        self.bytes_stored.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Records capacity utilization ratio (`0..=10000` basis points).
    pub fn record_capacity_bps(&self, tier: CacheTier, used: usize, limit: usize) {
        if let Some(ref sink) = self.sink
            && limit > 0
        {
            let bps = ((used as u128 * 10_000) / limit as u128).min(10_000) as u16;
            sink.record_cache_capacity_bps(tier, bps);
        }
    }

    /// Returns a point-in-time snapshot of cache counters.
    #[must_use]
    pub fn snapshot(&self) -> CacheMetricsSnapshot {
        CacheMetricsSnapshot {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            bypasses: self.bypasses.load(Ordering::Relaxed),
            stores: self.stores.load(Ordering::Relaxed),
            evictions: self.evictions.load(Ordering::Relaxed),
            expired: self.expired.load(Ordering::Relaxed),
            purges: self.purges.load(Ordering::Relaxed),
            revalidations: self.revalidations.load(Ordering::Relaxed),
            stale_served: self.stale_served.load(Ordering::Relaxed),
            provider_errors: self.provider_errors.load(Ordering::Relaxed),
            coalesced: self.coalesced.load(Ordering::Relaxed),
            bytes_served: self.bytes_served.load(Ordering::Relaxed),
            bytes_stored: self.bytes_stored.load(Ordering::Relaxed),
        }
    }
}
