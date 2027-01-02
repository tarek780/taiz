//! Pluggable cache eviction algorithms (`WP-014`).
//!
//! Mirrors the `taiz-lb::algorithms` pattern: each eviction strategy lives in its own
//! file implementing [`EvictionStrategy`], so new algorithms (e.g. FIFO, LFU, TinyLFU)
//! can be added without modifying [`crate::providers::MemoryCacheStore`].

pub mod clock;
pub mod fifo;
pub mod lfu;
pub mod lru;

pub use clock::ClockEvictionStrategy;
pub use fifo::FifoEvictionStrategy;
pub use lfu::LfuEvictionStrategy;
pub use lru::LruEvictionStrategy;

use crate::key::CacheKey;

/// Bounded eviction policy identifier selectable from configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum EvictionPolicy {
    /// Least Recently Used (deterministic under `ManualCacheClock`).
    #[default]
    Lru,
    /// First-In, First-Out (zero reorder overhead on hit).
    Fifo,
    /// Least Frequently Used with deterministic FIFO tie-breaking.
    Lfu,
    /// Second-Chance / CLOCK ring buffer approximation of LRU.
    Clock,
}

impl EvictionPolicy {
    /// Parses a policy name from configuration (`"lru"`, `"fifo"`, `"lfu"`, `"clock"`).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "lru" => Some(Self::Lru),
            "fifo" => Some(Self::Fifo),
            "lfu" => Some(Self::Lfu),
            "clock" => Some(Self::Clock),
            _ => None,
        }
    }

    /// Returns the canonical lowercase policy name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lru => "lru",
            Self::Fifo => "fifo",
            Self::Lfu => "lfu",
            Self::Clock => "clock",
        }
    }

    /// Instantiates the corresponding [`EvictionStrategy`] implementation.
    #[must_use]
    pub fn build(self) -> Box<dyn EvictionStrategy> {
        match self {
            Self::Lru => Box::new(LruEvictionStrategy::new()),
            Self::Fifo => Box::new(FifoEvictionStrategy::new()),
            Self::Lfu => Box::new(LfuEvictionStrategy::new()),
            Self::Clock => Box::new(ClockEvictionStrategy::new()),
        }
    }
}

/// Engine-neutral contract for tracking key ordering and choosing eviction victims.
///
/// Implementations manage ordering metadata only; actual entry storage and byte
/// accounting remain owned by the store so algorithms stay small and easy to swap.
pub trait EvictionStrategy: Send + Sync {
    /// Canonical lowercase algorithm name (e.g. `"lru"`).
    fn name(&self) -> &'static str;

    /// Records a cache hit / access for `key`.
    fn on_access(&mut self, key: &CacheKey);

    /// Records insertion or replacement of `key` with the given accounted byte size.
    fn on_insert(&mut self, key: CacheKey, size_bytes: usize);

    /// Removes `key` from eviction tracking (e.g. explicit delete, expiry, or purge).
    fn on_remove(&mut self, key: &CacheKey);

    /// Selects and removes the next victim key to evict, or returns `None` if empty.
    fn pop_victim(&mut self) -> Option<CacheKey>;

    /// Clears all tracked keys.
    fn clear(&mut self);

    /// Returns the number of keys currently tracked.
    fn len(&self) -> usize;

    /// Returns `true` when no keys are tracked.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
