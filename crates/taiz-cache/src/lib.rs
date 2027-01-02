//! Engine-neutral HTTP Cache Engine, pluggable eviction algorithms, L1/L3 providers,
//! single-flight coalescing, invalidation, and multi-tier orchestration (`WP-014`, `WP-015`).
//!
//! Zero Pingora or Tokio types appear anywhere in this crate.

pub mod clock;
pub mod conformance;
pub mod entry;
pub mod envelope;
pub mod errors;
pub mod eviction;
pub mod invalidation;
pub mod key;
pub mod lookup;
pub mod metadata;
pub mod metrics;
pub mod policy;
pub mod provider;
pub mod providers;
pub mod revalidation;
pub mod singleflight;
pub mod store;
pub mod tier;

pub use clock::{CacheClock, ManualCacheClock, SystemCacheClock};
pub use conformance::run_provider_conformance_suite;
pub use entry::CacheEntry;
pub use errors::{CacheError, CacheErrorCode};
pub use eviction::{
    ClockEvictionStrategy, EvictionPolicy, EvictionStrategy, FifoEvictionStrategy,
    LfuEvictionStrategy, LruEvictionStrategy,
};
pub use invalidation::{
    MAX_BULK_PURGE_KEYS, NamespaceGeneration, PurgeRequest, PurgeResult, PurgeTarget, execute_purge,
};
pub use key::{CacheKey, CacheKeyParts, MAX_KEY_COMPONENT_BYTES, MAX_VARY_HEADERS};
pub use lookup::{CacheContext, CacheDecision, CacheLookup, CacheStatus};
pub use metadata::{
    CacheControl, CacheMetadata, CacheValidators, FreshnessState, compute_freshness_lifetime_secs,
    format_http_date, parse_http_date_secs, parse_vary_headers,
};
pub use metrics::{CacheMetrics, CacheMetricsSnapshot};
pub use policy::{
    CacheBypassReason, CachePolicy, NotStorableReason, RequestCacheInput, ResponseCacheInput,
    evaluate_lookup_decision, evaluate_request_policy, evaluate_response_storage,
    matches_conditional_request,
};
pub use provider::{CacheProvider, CacheProviderDescriptor, ConsistencyModel, FailurePolicy};
pub use providers::{
    DiskCacheConfig, DiskCacheStore, HttpExternalCacheConfig, HttpExternalCacheStore,
    MemoryCacheConfig, MemoryCacheStore,
};
#[cfg(feature = "redis")]
pub use providers::{RedisCacheConfig, RedisCacheStore};
pub use revalidation::{RevalidationGuard, RevalidationSlot, can_serve_stale_if_error};
pub use singleflight::{FlightRole, FollowerHandle, LeaderGuard, SingleFlight, SingleFlightConfig};
pub use store::{CacheProviderHealth, CacheStore, CacheStoreCapabilities, CacheStoreStats};
pub use tier::{TieredCache, TieredLookup};
