//! Engine-neutral cache store contract, capabilities, health, and bounded stats (`WP-014`).

use crate::entry::CacheEntry;
use crate::errors::CacheError;
use crate::key::CacheKey;
use crate::lookup::CacheLookup;

/// Provider health reported to operational diagnostics (never breaks Data Plane by itself).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheProviderHealth {
    /// Operating normally.
    Healthy,
    /// Experiencing transient errors or capacity pressure.
    Degraded,
    /// Currently unreachable or shut down.
    Unavailable,
}

/// Capabilities declared by a [`CacheStore`] implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheStoreCapabilities {
    /// Supports persistent storage across process restarts.
    pub persistent: bool,
    /// Shared across multiple proxy instances (distributed).
    pub distributed: bool,
    /// Supports explicit exact-key deletion.
    pub exact_purge: bool,
    /// Supports tag-based invalidation.
    pub tag_purge: bool,
    /// Supports namespace prefix invalidation.
    pub namespace_purge: bool,
    /// Enforces hard byte capacity bounds.
    pub bounded_bytes: bool,
    /// Enforces hard entry count bounds.
    pub bounded_entries: bool,
    /// Supports streaming bodies without full buffering.
    pub streaming_body: bool,
    /// Maximum single object body size accepted (bytes), when bounded.
    pub max_object_bytes: Option<usize>,
}

/// Bounded snapshot of store counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStoreStats {
    /// Current number of live entries.
    pub entries: usize,
    /// Current accounted bytes (metadata + body).
    pub bytes_used: usize,
    /// Total evictions since startup.
    pub evictions: u64,
    /// Total expired entries discarded on lookup/sweep.
    pub expirations: u64,
}

/// Engine-neutral storage backend contract (zero Pingora/Tokio coupling).
pub trait CacheStore: Send + Sync {
    /// Short bounded provider name (e.g. `"memory_l1"`, `"disk_l3"`).
    fn name(&self) -> &'static str;

    /// Declares supported provider capabilities.
    fn capabilities(&self) -> CacheStoreCapabilities;

    /// Reports current provider health.
    fn health(&self) -> CacheProviderHealth {
        CacheProviderHealth::Healthy
    }

    /// Looks up a cached entry by opaque [`CacheKey`].
    fn get(&self, key: &CacheKey) -> Result<CacheLookup, CacheError>;

    /// Atomically inserts or replaces an entry for `key`.
    fn put(&self, key: CacheKey, entry: CacheEntry) -> Result<(), CacheError>;

    /// Deletes an exact entry if present; returns `true` when removed.
    fn delete(&self, key: &CacheKey) -> Result<bool, CacheError>;

    /// Clears all entries belonging to `namespace`; returns count removed.
    fn purge_namespace(&self, namespace: &str) -> Result<u64, CacheError>;

    /// Removes entries carrying `tag` within `namespace` if supported; returns count removed.
    fn purge_tag(&self, _namespace: &str, _tag: &str) -> Result<u64, CacheError> {
        Ok(0)
    }

    /// Removes hard-expired entries and returns count purged.
    fn purge_expired(&self) -> Result<u64, CacheError> {
        Ok(0)
    }

    /// Returns bounded capacity/usage statistics.
    fn stats(&self) -> CacheStoreStats {
        CacheStoreStats::default()
    }

    /// Gracefully flushes or closes resources held by the store.
    fn shutdown(&self) -> Result<(), CacheError> {
        Ok(())
    }
}
