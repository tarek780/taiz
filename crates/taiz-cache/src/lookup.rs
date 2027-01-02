//! Cache lookup outcomes, status enums, and per-request cache context (`WP-014`).

use crate::entry::CacheEntry;
use crate::key::CacheKey;
use crate::policy::{CacheBypassReason, NotStorableReason};

/// High-level cache status reported to observability/response headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CacheStatus {
    /// Served directly from fresh cache entry.
    Hit,
    /// Entry was absent or hard-expired.
    Miss,
    /// Cache was skipped due to policy or request directives.
    Bypass,
    /// Conditional request matched stored validator (`304 Not Modified`).
    Revalidated,
    /// Stale entry served under `stale-while-revalidate` or `stale-if-error`.
    Stale,
    /// Cache provider failed; proxy fell back safely.
    Error,
}

impl CacheStatus {
    /// Returns the bounded header/label string for this status.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hit => "HIT",
            Self::Miss => "MISS",
            Self::Bypass => "BYPASS",
            Self::Revalidated => "REVALIDATED",
            Self::Stale => "STALE",
            Self::Error => "ERROR",
        }
    }
}

/// Result of a store lookup call.
#[allow(clippy::large_enum_variant)] // Avoids extra heap allocation on cache-hit hot path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheLookup {
    /// Entry found in store (freshness is evaluated separately against policy/clock).
    Found(CacheEntry),
    /// Entry not present or already expired/evicted.
    NotFound,
}

/// Explicit typed outcome from evaluating a request + cache lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheDecision {
    /// Serve fresh entry directly without contacting upstream.
    Hit {
        /// Cached entry.
        entry: CacheEntry,
        /// Computed `Age` header value (seconds).
        age_secs: u64,
    },
    /// Serve `304 Not Modified` directly using stored validator.
    NotModified {
        /// Entry whose validator matched.
        entry: CacheEntry,
        /// Computed `Age` header value (seconds).
        age_secs: u64,
    },
    /// Serve stale entry (either SWR background refresh or `stale-if-error`).
    Stale {
        /// Stale cached entry.
        entry: CacheEntry,
        /// Computed `Age` header value (seconds).
        age_secs: u64,
        /// True when caller should schedule a bounded background refresh.
        trigger_background_revalidate: bool,
    },
    /// Forward request to upstream.
    Miss {
        /// Optional stored entry usable for conditional `If-None-Match` / `If-Modified-Since`.
        stale_entry: Option<CacheEntry>,
    },
    /// Skip cache entirely.
    Bypass(CacheBypassReason),
    /// Response is eligible for storage.
    Store,
    /// Response must not be stored.
    NotStorable(NotStorableReason),
}

/// Per-request cache context carried across pipeline phases.
#[derive(Debug, Clone)]
pub struct CacheContext {
    /// Optional computed cache key (redacted in `Debug`).
    pub key: Option<CacheKey>,
    /// Current cache status.
    pub status: CacheStatus,
    /// Runtime generation ID active when the request was admitted.
    pub generation: u64,
    /// Namespace isolating tenants or config versions.
    pub namespace: String,
}

impl CacheContext {
    /// Creates a default bypass context pinned to `generation`.
    #[must_use]
    pub fn new(generation: u64, namespace: impl Into<String>) -> Self {
        Self {
            key: None,
            status: CacheStatus::Bypass,
            generation,
            namespace: namespace.into(),
        }
    }
}
