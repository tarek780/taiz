//! Custom Rust cache provider SDK contract (`WP-015` §5).
//!
//! Distinct from Wasmtime plugins (`WP-018`): allows Rust implementers to plug in
//! custom cache tiers (e.g. Redis L2, object storage L3) without knowing Pingora internals.

use crate::store::{CacheProviderHealth, CacheStore, CacheStoreCapabilities};

/// Logical consistency guarantee claimed by a cache provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsistencyModel {
    /// Process-local linearizable access within a single Taiz instance.
    LocalStrong,
    /// Multi-instance eventual consistency (promotion/invalidation may lag).
    Eventual,
}

/// Action taken when a cache provider fails during request processing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FailurePolicy {
    /// Bypass cache and forward to upstream (default, protects availability).
    #[default]
    FailOpen,
    /// Return a typed cache error instead of bypassing.
    FailClosed,
}

/// Static metadata describing a registered cache provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheProviderDescriptor {
    /// Provider name (e.g. `"memory_l1"`, `"disk_l3"`, `"custom_test"`).
    pub name: String,
    /// Provider API schema version (`1` current).
    pub api_version: u32,
    /// Consistency guarantee provided.
    pub consistency: ConsistencyModel,
    /// Failure handling policy.
    pub failure_policy: FailurePolicy,
    /// Capability flags.
    pub capabilities: CacheStoreCapabilities,
}

/// Extension trait for custom Rust cache providers exposing lifecycle and descriptor metadata.
pub trait CacheProvider: CacheStore {
    /// Returns static descriptor metadata for discovery and validation.
    fn descriptor(&self) -> CacheProviderDescriptor;

    /// Returns a point-in-time health snapshot.
    fn provider_health(&self) -> CacheProviderHealth {
        self.health()
    }
}
