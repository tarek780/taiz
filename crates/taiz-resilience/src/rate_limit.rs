//! Narrow architectural integration contract for Traffic/Security Rate Limiting (`WP-009` §4.6).
//!
//! # Architectural Ownership
//!
//! Rate Limiting (client quotas, token buckets per tenant/IP/API-key, abuse protection)
//! is owned by the future Traffic/Security Policy Engine — **NOT** duplicated inside
//! `taiz-resilience` (which owns upstream health, circuit breakers, bulkheads, shedding,
//! outlier ejection, retries, and fallbacks). This module exposes only the minimal
//! [`RateLimitGate`] admission hook so resilience/request-admission pipelines can compose
//! cleanly without circular coupling or duplicate rate limiters.

use std::sync::Arc;
use std::time::Duration;

use taiz_domain::{RouteId, RuntimeGeneration, UpstreamGroupId};

use crate::error::ResilienceError;

/// Engine-neutral metadata passed from admission into an external [`RateLimitGate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitContext {
    /// Pinned runtime generation.
    pub generation: RuntimeGeneration,
    /// Matched route identifier, if resolved.
    pub route_id: Option<RouteId>,
    /// Target upstream group identifier.
    pub group_id: UpstreamGroupId,
    /// Bounded coarse principal/scope bucket tag (never raw secret tokens or auth headers).
    pub scope_key: Arc<str>,
}

/// Admission verdict returned by an external Traffic/Security [`RateLimitGate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateLimitDecision {
    /// Quota available; proceed to upstream resilience admission.
    Allow,
    /// Quota exhausted; caller should reject request with bounded retry hint.
    Deny {
        /// Optional retry-after hint returned to caller.
        retry_after: Option<Duration>,
        /// Bounded policy rule reason tag.
        reason: &'static str,
    },
}

/// Integration hook implemented by the dedicated Traffic/Security Policy Engine when present.
pub trait RateLimitGate: Send + Sync {
    /// Checks whether `ctx` is within its configured quota.
    fn check(&self, ctx: &RateLimitContext) -> Result<RateLimitDecision, ResilienceError>;
}

/// Default no-op gate used when no dedicated Traffic/Security rate limiter is attached.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopRateLimitGate;

impl RateLimitGate for NoopRateLimitGate {
    fn check(&self, _ctx: &RateLimitContext) -> Result<RateLimitDecision, ResilienceError> {
        Ok(RateLimitDecision::Allow)
    }
}
