//! First-In, First-Out (FIFO) cache eviction algorithm (`WP-014`).
//!
//! Zero ordering mutation on cache hits — ideal when low lock hold time outweighs recency.

use std::collections::{HashSet, VecDeque};

use crate::eviction::EvictionStrategy;
use crate::key::CacheKey;

/// FIFO eviction strategy using a bounded-tracking `VecDeque` + membership `HashSet`.
pub struct FifoEvictionStrategy {
    queue: VecDeque<CacheKey>,
    present: HashSet<CacheKey>,
}

impl FifoEvictionStrategy {
    /// Creates an empty FIFO eviction tracker.
    #[must_use]
    pub fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            present: HashSet::new(),
        }
    }
}

impl Default for FifoEvictionStrategy {
    fn default() -> Self {
        Self::new()
    }
}

impl EvictionStrategy for FifoEvictionStrategy {
    fn name(&self) -> &'static str {
        "fifo"
    }

    fn on_access(&mut self, _key: &CacheKey) {
        // FIFO never reorders on hit.
    }

    fn on_insert(&mut self, key: CacheKey, _size_bytes: usize) {
        if self.present.insert(key.clone()) {
            self.queue.push_back(key);
        }
    }

    fn on_remove(&mut self, key: &CacheKey) {
        self.present.remove(key);
    }

    fn pop_victim(&mut self) -> Option<CacheKey> {
        while let Some(front) = self.queue.pop_front() {
            if self.present.remove(&front) {
                return Some(front);
            }
        }
        None
    }

    fn clear(&mut self) {
        self.queue.clear();
        self.present.clear();
    }

    fn len(&self) -> usize {
        self.present.len()
    }
}
