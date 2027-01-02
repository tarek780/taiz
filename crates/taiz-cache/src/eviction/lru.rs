//! Least Recently Used (LRU) eviction algorithm backed by `lru::LruCache` (`WP-014`).

use lru::LruCache;

use crate::eviction::EvictionStrategy;
use crate::key::CacheKey;

/// LRU eviction strategy delegating O(1) linked-list ordering to the `lru` crate.
pub struct LruEvictionStrategy {
    order: LruCache<CacheKey, ()>,
}

impl LruEvictionStrategy {
    /// Creates an empty LRU tracker with unbounded internal index (store enforces limits).
    #[must_use]
    pub fn new() -> Self {
        Self {
            order: LruCache::unbounded(),
        }
    }
}

impl Default for LruEvictionStrategy {
    fn default() -> Self {
        Self::new()
    }
}

impl EvictionStrategy for LruEvictionStrategy {
    fn name(&self) -> &'static str {
        "lru"
    }

    fn on_access(&mut self, key: &CacheKey) {
        let _ = self.order.get(key);
    }

    fn on_insert(&mut self, key: CacheKey, _size_bytes: usize) {
        let _ = self.order.put(key, ());
    }

    fn on_remove(&mut self, key: &CacheKey) {
        let _ = self.order.pop(key);
    }

    fn pop_victim(&mut self) -> Option<CacheKey> {
        self.order.pop_lru().map(|(k, ())| k)
    }

    fn clear(&mut self) {
        self.order.clear();
    }

    fn len(&self) -> usize {
        self.order.len()
    }
}
