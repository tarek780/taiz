//! Least Frequently Used (LFU) cache eviction algorithm (`WP-014`).
//!
//! Tracks exact access frequency with monotonic insertion/access sequence tie-breaking
//! (`O(log n)` using `BTreeMap<(freq, seq), CacheKey>`).

use std::collections::{BTreeMap, HashMap};

use crate::eviction::EvictionStrategy;
use crate::key::CacheKey;

/// LFU eviction strategy with deterministic FIFO tie-breaking among equal frequencies.
pub struct LfuEvictionStrategy {
    by_key: HashMap<CacheKey, (u64, u64)>,
    ordered: BTreeMap<(u64, u64), CacheKey>,
    seq: u64,
}

impl LfuEvictionStrategy {
    /// Creates an empty LFU eviction tracker.
    #[must_use]
    pub fn new() -> Self {
        Self {
            by_key: HashMap::new(),
            ordered: BTreeMap::new(),
            seq: 0,
        }
    }

    fn next_seq(&mut self) -> u64 {
        let s = self.seq;
        self.seq = self.seq.wrapping_add(1);
        s
    }
}

impl Default for LfuEvictionStrategy {
    fn default() -> Self {
        Self::new()
    }
}

impl EvictionStrategy for LfuEvictionStrategy {
    fn name(&self) -> &'static str {
        "lfu"
    }

    fn on_access(&mut self, key: &CacheKey) {
        let Some((old_freq, old_seq)) = self.by_key.get(key).copied() else {
            return;
        };
        let new_freq = old_freq.saturating_add(1);
        let new_seq = self.next_seq();
        self.ordered.remove(&(old_freq, old_seq));
        self.ordered.insert((new_freq, new_seq), key.clone());
        self.by_key.insert(key.clone(), (new_freq, new_seq));
    }

    fn on_insert(&mut self, key: CacheKey, _size_bytes: usize) {
        if let Some((old_freq, old_seq)) = self.by_key.remove(&key) {
            self.ordered.remove(&(old_freq, old_seq));
        }
        let seq = self.next_seq();
        self.ordered.insert((1, seq), key.clone());
        self.by_key.insert(key, (1, seq));
    }

    fn on_remove(&mut self, key: &CacheKey) {
        if let Some((freq, seq)) = self.by_key.remove(key) {
            self.ordered.remove(&(freq, seq));
        }
    }

    fn pop_victim(&mut self) -> Option<CacheKey> {
        let (rank, key) = self.ordered.pop_first()?;
        let _ = rank;
        self.by_key.remove(&key);
        Some(key)
    }

    fn clear(&mut self) {
        self.by_key.clear();
        self.ordered.clear();
        self.seq = 0;
    }

    fn len(&self) -> usize {
        self.by_key.len()
    }
}
