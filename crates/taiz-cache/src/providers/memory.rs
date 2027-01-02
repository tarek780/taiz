//! Bounded L1 in-memory cache store with pluggable [`EvictionStrategy`] (`WP-014`).

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::RwLock;

use crate::clock::{CacheClock, SystemCacheClock};
use crate::entry::CacheEntry;
use crate::errors::{CacheError, CacheErrorCode};
use crate::eviction::{EvictionPolicy, EvictionStrategy};
use crate::key::CacheKey;
use crate::lookup::CacheLookup;
use crate::store::{CacheProviderHealth, CacheStore, CacheStoreCapabilities, CacheStoreStats};

/// Capacity and eviction settings for [`MemoryCacheStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryCacheConfig {
    /// Maximum number of live entries permitted.
    pub max_entries: usize,
    /// Maximum total accounted bytes (metadata + body).
    pub max_bytes: usize,
    /// Maximum single object body size (bytes).
    pub max_object_bytes: usize,
    /// Pluggable victim-selection algorithm.
    pub eviction_policy: EvictionPolicy,
}

impl Default for MemoryCacheConfig {
    fn default() -> Self {
        Self {
            max_entries: 4096,
            max_bytes: 64 * 1024 * 1024, // 64 MiB
            max_object_bytes: 1024 * 1024,
            eviction_policy: EvictionPolicy::Lru,
        }
    }
}

struct StoredItem {
    entry: CacheEntry,
    size_bytes: usize,
}

struct MemoryState {
    entries: HashMap<CacheKey, StoredItem>,
    eviction: Box<dyn EvictionStrategy>,
    bytes_used: usize,
    evictions: u64,
    expirations: u64,
    shutdown: bool,
}

/// Real bounded L1 in-memory cache store parameterized by [`EvictionStrategy`].
pub struct MemoryCacheStore {
    config: MemoryCacheConfig,
    clock: Arc<dyn CacheClock>,
    state: RwLock<MemoryState>,
}

impl MemoryCacheStore {
    /// Creates a new L1 store with [`SystemCacheClock`] and the configured [`EvictionPolicy`].
    #[must_use]
    pub fn new(config: MemoryCacheConfig) -> Self {
        let strategy = config.eviction_policy.build();
        Self::with_clock_and_strategy(config, Arc::new(SystemCacheClock), strategy)
    }

    /// Creates a new L1 store with a custom [`CacheClock`] (for deterministic tests).
    #[must_use]
    pub fn with_clock(config: MemoryCacheConfig, clock: Arc<dyn CacheClock>) -> Self {
        let strategy = config.eviction_policy.build();
        Self::with_clock_and_strategy(config, clock, strategy)
    }

    /// Creates a new L1 store with an injected custom [`EvictionStrategy`].
    #[must_use]
    pub fn with_clock_and_strategy(
        config: MemoryCacheConfig,
        clock: Arc<dyn CacheClock>,
        strategy: Box<dyn EvictionStrategy>,
    ) -> Self {
        Self {
            config,
            clock,
            state: RwLock::new(MemoryState {
                entries: HashMap::new(),
                eviction: strategy,
                bytes_used: 0,
                evictions: 0,
                expirations: 0,
                shutdown: false,
            }),
        }
    }

    /// Returns the active eviction algorithm name (e.g. `"lru"`).
    #[must_use]
    pub fn eviction_algorithm(&self) -> &'static str {
        self.state.read().eviction.name()
    }
}

impl CacheStore for MemoryCacheStore {
    fn name(&self) -> &'static str {
        "memory_l1"
    }

    fn capabilities(&self) -> CacheStoreCapabilities {
        CacheStoreCapabilities {
            persistent: false,
            distributed: false,
            exact_purge: true,
            tag_purge: true,
            namespace_purge: true,
            bounded_bytes: true,
            bounded_entries: true,
            streaming_body: false,
            max_object_bytes: Some(self.config.max_object_bytes),
        }
    }

    fn health(&self) -> CacheProviderHealth {
        if self.state.read().shutdown {
            CacheProviderHealth::Unavailable
        } else {
            CacheProviderHealth::Healthy
        }
    }

    fn get(&self, key: &CacheKey) -> Result<CacheLookup, CacheError> {
        let now = self.clock.now_unix_secs();
        let mut guard = self.state.write();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "memory cache store is shut down",
            ));
        }
        let Some(item) = guard.entries.get(key) else {
            return Ok(CacheLookup::NotFound);
        };
        if now >= item.entry.metadata.hard_expiry_unix_secs() {
            if let Some(removed) = guard.entries.remove(key) {
                guard.bytes_used = guard.bytes_used.saturating_sub(removed.size_bytes);
                guard.eviction.on_remove(key);
                guard.expirations = guard.expirations.saturating_add(1);
            }
            return Ok(CacheLookup::NotFound);
        }
        let cloned = item.entry.clone();
        guard.eviction.on_access(key);
        Ok(CacheLookup::Found(cloned))
    }

    fn put(&self, key: CacheKey, entry: CacheEntry) -> Result<(), CacheError> {
        if entry.body.len() > self.config.max_object_bytes {
            return Err(CacheError::new(
                CacheErrorCode::CapacityExceeded,
                "cache object body exceeded max_object_bytes",
            ));
        }
        let size_bytes = entry.total_bytes();
        if size_bytes > self.config.max_bytes || self.config.max_entries == 0 {
            return Err(CacheError::new(
                CacheErrorCode::CapacityExceeded,
                "cache entry exceeded configured L1 memory limit",
            ));
        }

        let mut guard = self.state.write();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "memory cache store is shut down",
            ));
        }

        if let Some(prev) = guard.entries.remove(&key) {
            guard.bytes_used = guard.bytes_used.saturating_sub(prev.size_bytes);
            guard.eviction.on_remove(&key);
        }

        while guard.entries.len() >= self.config.max_entries
            || guard.bytes_used.saturating_add(size_bytes) > self.config.max_bytes
        {
            let Some(victim) = guard.eviction.pop_victim() else {
                break;
            };
            if let Some(removed) = guard.entries.remove(&victim) {
                guard.bytes_used = guard.bytes_used.saturating_sub(removed.size_bytes);
                guard.evictions = guard.evictions.saturating_add(1);
            }
        }

        guard.eviction.on_insert(key.clone(), size_bytes);
        guard.entries.insert(key, StoredItem { entry, size_bytes });
        guard.bytes_used = guard.bytes_used.saturating_add(size_bytes);
        Ok(())
    }

    fn delete(&self, key: &CacheKey) -> Result<bool, CacheError> {
        let mut guard = self.state.write();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "memory cache store is shut down",
            ));
        }
        if let Some(removed) = guard.entries.remove(key) {
            guard.bytes_used = guard.bytes_used.saturating_sub(removed.size_bytes);
            guard.eviction.on_remove(key);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn purge_namespace(&self, namespace: &str) -> Result<u64, CacheError> {
        let mut guard = self.state.write();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "memory cache store is shut down",
            ));
        }
        let victims: Vec<CacheKey> = guard
            .entries
            .keys()
            .filter(|k| k.namespace() == namespace)
            .cloned()
            .collect();
        let mut removed_count = 0u64;
        for key in victims {
            if let Some(removed) = guard.entries.remove(&key) {
                guard.bytes_used = guard.bytes_used.saturating_sub(removed.size_bytes);
                guard.eviction.on_remove(&key);
                removed_count = removed_count.saturating_add(1);
            }
        }
        Ok(removed_count)
    }

    fn purge_tag(&self, namespace: &str, tag: &str) -> Result<u64, CacheError> {
        let mut guard = self.state.write();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "memory cache store is shut down",
            ));
        }
        let victims: Vec<CacheKey> = guard
            .entries
            .iter()
            .filter(|(k, v)| {
                k.namespace() == namespace && v.entry.metadata.tags.iter().any(|t| t == tag)
            })
            .map(|(k, _)| k.clone())
            .collect();
        let mut removed_count = 0u64;
        for key in victims {
            if let Some(removed) = guard.entries.remove(&key) {
                guard.bytes_used = guard.bytes_used.saturating_sub(removed.size_bytes);
                guard.eviction.on_remove(&key);
                removed_count = removed_count.saturating_add(1);
            }
        }
        Ok(removed_count)
    }

    fn purge_expired(&self) -> Result<u64, CacheError> {
        let now = self.clock.now_unix_secs();
        let mut guard = self.state.write();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "memory cache store is shut down",
            ));
        }
        let expired: Vec<CacheKey> = guard
            .entries
            .iter()
            .filter(|(_, item)| now >= item.entry.metadata.hard_expiry_unix_secs())
            .map(|(k, _)| k.clone())
            .collect();
        let mut count = 0u64;
        for key in expired {
            if let Some(removed) = guard.entries.remove(&key) {
                guard.bytes_used = guard.bytes_used.saturating_sub(removed.size_bytes);
                guard.eviction.on_remove(&key);
                guard.expirations = guard.expirations.saturating_add(1);
                count = count.saturating_add(1);
            }
        }
        Ok(count)
    }

    fn stats(&self) -> CacheStoreStats {
        let guard = self.state.read();
        CacheStoreStats {
            entries: guard.entries.len(),
            bytes_used: guard.bytes_used,
            evictions: guard.evictions,
            expirations: guard.expirations,
        }
    }

    fn shutdown(&self) -> Result<(), CacheError> {
        let mut guard = self.state.write();
        guard.shutdown = true;
        guard.entries.clear();
        guard.eviction.clear();
        guard.bytes_used = 0;
        Ok(())
    }
}
