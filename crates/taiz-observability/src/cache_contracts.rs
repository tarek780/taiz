//! Cache observability contracts prepared for future `taiz-cache` (`WP-012` §7, `WP-021`/`WP-022`).
//!
//! Strictly avoids cache keys as metric labels to prevent high-cardinality explosion and
//! sensitive key leakage.

use std::time::Duration;

/// Cache storage tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CacheTier {
    /// Process-local in-memory L1 cache.
    L1Memory,
    /// Shared distributed L2 cache.
    L2Distributed,
    /// Persistent disk or external L3 storage tier.
    L3Persistent,
}

impl CacheTier {
    /// Returns a bounded lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::L1Memory => "l1_memory",
            Self::L2Distributed => "l2_distributed",
            Self::L3Persistent => "l3_persistent",
        }
    }
}

/// Bounded cache operation outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CacheOperation {
    /// Cache hit served fresh entry.
    Hit,
    /// Cache miss (forwarded upstream).
    Miss,
    /// Request bypassed cache policy.
    Bypass,
    /// Inserted new entry into cache.
    Write,
    /// Updated existing entry.
    Update,
    /// Evicted entry due to capacity/policy.
    Evict,
    /// Entry expired via TTL.
    Expire,
    /// Explicit invalidation/purge.
    Purge,
    /// Conditional revalidation with upstream.
    Revalidate,
    /// Stale entry served under error/revalidate policy.
    StaleServed,
    /// Cache provider backend failure.
    ProviderError,
    /// Lock contention / coalescing wait on hot key.
    LockContention,
}

impl CacheOperation {
    /// Returns a bounded lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hit => "hit",
            Self::Miss => "miss",
            Self::Bypass => "bypass",
            Self::Write => "write",
            Self::Update => "update",
            Self::Evict => "evict",
            Self::Expire => "expire",
            Self::Purge => "purge",
            Self::Revalidate => "revalidate",
            Self::StaleServed => "stale_served",
            Self::ProviderError => "provider_error",
            Self::LockContention => "lock_contention",
        }
    }
}

/// Optional capability flags allowing heterogeneous cache providers to expose supported metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheProviderCapabilities {
    /// Provider reports byte/entry capacity utilization.
    pub reports_capacity: bool,
    /// Provider reports lock contention events.
    pub reports_lock_contention: bool,
    /// Provider reports health status.
    pub reports_health: bool,
}

/// Trait implemented by observability sinks consuming bounded cache events.
pub trait CacheTelemetrySink: Send + Sync {
    /// Records a bounded cache operation and its duration without cache-key labels.
    fn record_cache_operation(&self, tier: CacheTier, op: CacheOperation, latency: Duration);

    /// Records current cache capacity ratio in basis points (`0..=10000`).
    fn record_cache_capacity_bps(&self, _tier: CacheTier, _utilization_bps: u16) {}
}
