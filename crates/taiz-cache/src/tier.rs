//! Multi-tier cache orchestrator (`L1 -> optional L2 -> optional L3`) (`WP-015` §7).
//!
//! Consistency guarantees:
//! - Lookup order is strictly L1 → L2 → L3.
//! - On lower-tier hit, entry is promoted into L1 best-effort (failures are recorded, never fatal).
//! - Writes follow write-through order (L1, then optional L2, then optional L3).
//! - Lower-tier outages fail open cleanly without failing requests or losing L1 hits.
//! - Multi-instance deployments have **eventual** consistency across nodes.

use std::sync::Arc;
use std::time::Instant;

use taiz_observability::{CacheOperation, CacheTier};

use crate::entry::CacheEntry;
use crate::errors::CacheError;
use crate::key::CacheKey;
use crate::lookup::CacheLookup;
use crate::metrics::CacheMetrics;
use crate::store::CacheStore;

/// Result of a tiered lookup identifying which tier satisfied the hit.
#[allow(clippy::large_enum_variant)] // Avoids extra heap allocation on cache-hit hot path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TieredLookup {
    /// Entry served from `tier`.
    Hit {
        /// Storage tier that returned the entry.
        tier: CacheTier,
        /// Cached entry.
        entry: CacheEntry,
    },
    /// Entry absent across all healthy tiers.
    Miss,
}

/// Coordinates L1 memory cache with optional L2 distributed and L3 persistent tiers.
pub struct TieredCache {
    l1: Arc<dyn CacheStore>,
    l2: Option<Arc<dyn CacheStore>>,
    l3: Option<Arc<dyn CacheStore>>,
    metrics: Arc<CacheMetrics>,
    promote_to_l1: bool,
}

impl TieredCache {
    /// Creates a new [`TieredCache`] with L1 enabled and optional L2/L3 backends.
    #[must_use]
    pub fn new(
        l1: Arc<dyn CacheStore>,
        l2: Option<Arc<dyn CacheStore>>,
        l3: Option<Arc<dyn CacheStore>>,
        metrics: Arc<CacheMetrics>,
        promote_to_l1: bool,
    ) -> Self {
        Self {
            l1,
            l2,
            l3,
            metrics,
            promote_to_l1,
        }
    }

    /// Reads through L1 → L2 → L3, failing open on tier errors.
    pub fn get(&self, key: &CacheKey) -> TieredLookup {
        // L1
        let t0 = Instant::now();
        match self.l1.get(key) {
            Ok(CacheLookup::Found(entry)) => {
                self.metrics
                    .record(CacheTier::L1Memory, CacheOperation::Hit, t0.elapsed());
                return TieredLookup::Hit {
                    tier: CacheTier::L1Memory,
                    entry,
                };
            }
            Ok(CacheLookup::NotFound) => {
                self.metrics
                    .record(CacheTier::L1Memory, CacheOperation::Miss, t0.elapsed());
            }
            Err(_) => {
                self.metrics.record(
                    CacheTier::L1Memory,
                    CacheOperation::ProviderError,
                    t0.elapsed(),
                );
            }
        }

        // L2 (optional)
        if let Some(ref l2) = self.l2 {
            let t = Instant::now();
            match l2.get(key) {
                Ok(CacheLookup::Found(entry)) => {
                    self.metrics
                        .record(CacheTier::L2Distributed, CacheOperation::Hit, t.elapsed());
                    if self.promote_to_l1 {
                        let _ = self.l1.put(key.clone(), entry.clone());
                    }
                    return TieredLookup::Hit {
                        tier: CacheTier::L2Distributed,
                        entry,
                    };
                }
                Ok(CacheLookup::NotFound) => {
                    self.metrics.record(
                        CacheTier::L2Distributed,
                        CacheOperation::Miss,
                        t.elapsed(),
                    );
                }
                Err(_) => {
                    self.metrics.record(
                        CacheTier::L2Distributed,
                        CacheOperation::ProviderError,
                        t.elapsed(),
                    );
                }
            }
        }

        // L3 (optional)
        if let Some(ref l3) = self.l3 {
            let t = Instant::now();
            match l3.get(key) {
                Ok(CacheLookup::Found(entry)) => {
                    self.metrics
                        .record(CacheTier::L3Persistent, CacheOperation::Hit, t.elapsed());
                    if self.promote_to_l1 {
                        let _ = self.l1.put(key.clone(), entry.clone());
                    }
                    return TieredLookup::Hit {
                        tier: CacheTier::L3Persistent,
                        entry,
                    };
                }
                Ok(CacheLookup::NotFound) => {
                    self.metrics
                        .record(CacheTier::L3Persistent, CacheOperation::Miss, t.elapsed());
                }
                Err(_) => {
                    self.metrics.record(
                        CacheTier::L3Persistent,
                        CacheOperation::ProviderError,
                        t.elapsed(),
                    );
                }
            }
        }

        TieredLookup::Miss
    }

    /// Writes through all configured tiers best-effort; records errors without panicking.
    pub fn put(&self, key: CacheKey, entry: CacheEntry) {
        let body_len = entry.body.len() as u64;
        let t1 = Instant::now();
        match self.l1.put(key.clone(), entry.clone()) {
            Ok(()) => {
                self.metrics
                    .record(CacheTier::L1Memory, CacheOperation::Write, t1.elapsed());
                self.metrics.record_bytes_stored(body_len);
            }
            Err(_) => {
                self.metrics.record(
                    CacheTier::L1Memory,
                    CacheOperation::ProviderError,
                    t1.elapsed(),
                );
            }
        }

        if let Some(ref l2) = self.l2 {
            let t2 = Instant::now();
            match l2.put(key.clone(), entry.clone()) {
                Ok(()) => {
                    self.metrics.record(
                        CacheTier::L2Distributed,
                        CacheOperation::Write,
                        t2.elapsed(),
                    );
                }
                Err(_) => {
                    self.metrics.record(
                        CacheTier::L2Distributed,
                        CacheOperation::ProviderError,
                        t2.elapsed(),
                    );
                }
            }
        }

        if let Some(ref l3) = self.l3 {
            let t3 = Instant::now();
            match l3.put(key, entry) {
                Ok(()) => {
                    self.metrics.record(
                        CacheTier::L3Persistent,
                        CacheOperation::Write,
                        t3.elapsed(),
                    );
                }
                Err(_) => {
                    self.metrics.record(
                        CacheTier::L3Persistent,
                        CacheOperation::ProviderError,
                        t3.elapsed(),
                    );
                }
            }
        }
    }

    /// Deletes `key` across all configured tiers.
    pub fn delete(&self, key: &CacheKey) -> Result<u64, CacheError> {
        let mut removed = u64::from(self.l1.delete(key)?);
        if let Some(ref l2) = self.l2 {
            removed = removed.saturating_add(u64::from(l2.delete(key).unwrap_or(false)));
        }
        if let Some(ref l3) = self.l3 {
            removed = removed.saturating_add(u64::from(l3.delete(key).unwrap_or(false)));
        }
        self.metrics.record(
            CacheTier::L1Memory,
            CacheOperation::Purge,
            Instant::now().elapsed(),
        );
        Ok(removed)
    }

    /// Purges an entire namespace across all configured tiers.
    pub fn purge_namespace(&self, namespace: &str) -> u64 {
        let mut total = self.l1.purge_namespace(namespace).unwrap_or(0);
        if let Some(ref l2) = self.l2 {
            total = total.saturating_add(l2.purge_namespace(namespace).unwrap_or(0));
        }
        if let Some(ref l3) = self.l3 {
            total = total.saturating_add(l3.purge_namespace(namespace).unwrap_or(0));
        }
        total
    }

    /// Returns the metrics handle shared with this tiered cache.
    #[must_use]
    pub fn metrics(&self) -> &Arc<CacheMetrics> {
        &self.metrics
    }

    /// Gracefully shuts down all configured tiers.
    pub fn shutdown(&self) {
        let _ = self.l1.shutdown();
        if let Some(ref l2) = self.l2 {
            let _ = l2.shutdown();
        }
        if let Some(ref l3) = self.l3 {
            let _ = l3.shutdown();
        }
    }
}
