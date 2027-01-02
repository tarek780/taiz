//! Second-Chance / CLOCK cache eviction algorithm (`WP-014`).
//!
//! Approximates LRU using a circular ring buffer and single reference bit per key.

use std::collections::HashMap;

use crate::eviction::EvictionStrategy;
use crate::key::CacheKey;

struct ClockSlot {
    key: CacheKey,
    referenced: bool,
}

/// CLOCK (Second-Chance) eviction tracker.
pub struct ClockEvictionStrategy {
    slots: Vec<ClockSlot>,
    index: HashMap<CacheKey, usize>,
    hand: usize,
}

impl ClockEvictionStrategy {
    /// Creates an empty CLOCK eviction tracker.
    #[must_use]
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            index: HashMap::new(),
            hand: 0,
        }
    }

    fn swap_remove_slot(&mut self, pos: usize) -> CacheKey {
        let removed = self.slots.swap_remove(pos);
        self.index.remove(&removed.key);
        if pos < self.slots.len() {
            let moved_key = self.slots[pos].key.clone();
            self.index.insert(moved_key, pos);
        }
        if !self.slots.is_empty() && self.hand >= self.slots.len() {
            self.hand = 0;
        }
        removed.key
    }
}

impl Default for ClockEvictionStrategy {
    fn default() -> Self {
        Self::new()
    }
}

impl EvictionStrategy for ClockEvictionStrategy {
    fn name(&self) -> &'static str {
        "clock"
    }

    fn on_access(&mut self, key: &CacheKey) {
        if let Some(&pos) = self.index.get(key) {
            self.slots[pos].referenced = true;
        }
    }

    fn on_insert(&mut self, key: CacheKey, _size_bytes: usize) {
        if let Some(&pos) = self.index.get(&key) {
            self.slots[pos].referenced = true;
            return;
        }
        let pos = self.slots.len();
        self.slots.push(ClockSlot {
            key: key.clone(),
            referenced: true,
        });
        self.index.insert(key, pos);
    }

    fn on_remove(&mut self, key: &CacheKey) {
        if let Some(&pos) = self.index.get(key) {
            let _ = self.swap_remove_slot(pos);
        }
    }

    fn pop_victim(&mut self) -> Option<CacheKey> {
        if self.slots.is_empty() {
            return None;
        }
        loop {
            if self.hand >= self.slots.len() {
                self.hand = 0;
            }
            if self.slots[self.hand].referenced {
                self.slots[self.hand].referenced = false;
                self.hand = (self.hand + 1) % self.slots.len();
            } else {
                let pos = self.hand;
                return Some(self.swap_remove_slot(pos));
            }
        }
    }

    fn clear(&mut self) {
        self.slots.clear();
        self.index.clear();
        self.hand = 0;
    }

    fn len(&self) -> usize {
        self.slots.len()
    }
}
