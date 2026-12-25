//! Extensible hedged-request contract and safety enforcement (`WP-009` §4.7).
//!
//! # Deferred Execution Status
//!
//! Multi-branch concurrent transport execution (`HedgeExecutor`) is **explicitly deferred**
//! until the transport layer guarantees async racing, prompt cancellation of losing branches,
//! and shared `SelectionFeedback` accounting across every attempt. Meanwhile, this module defines
//! and enforces the mandatory safety policy contract so hedged requests can NEVER be enabled
//! without idempotency, replay safety, deadline/concurrency budgets, and anti-amplification guards.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use taiz_domain::HttpMethod;

use crate::error::ResilienceError;
use crate::retry::{BodyReplayability, RetryPolicy};

/// Extensible hedged-request configuration & hard safety bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HedgedRequestPolicy {
    /// Must stay `false` until transport-level multi-branch cancellation is explicitly enabled.
    pub enabled: bool,
    /// Hard cap on total concurrent hedge attempts for one incoming request (minimum 2 if enabled, capped <= 3).
    pub max_concurrent_attempts: NonZeroU32,
    /// Delay before dispatching an additional speculative hedge branch.
    pub hedge_delay: Duration,
    /// Methods strictly permitted for speculative concurrent hedging (`GET`, `HEAD`, `OPTIONS` only by default).
    pub strictly_idempotent_methods: BTreeSet<HttpMethod>,
    /// Hard ceiling on combined attempts from retries + hedges to prevent amplification storms.
    pub max_combined_attempts: NonZeroU32,
    /// Requires non-empty request bodies to be replayable (`BodyReplayability::Empty` or `BufferedReplayable`).
    pub require_replayable_body: bool,
    /// Requires transport cancellation of losing branches on first committed response.
    pub require_losing_branch_cancellation: bool,
    /// Requires every hedged attempt (winner and cancelled losers) to report LB/resilience feedback.
    pub require_feedback_for_all_attempts: bool,
}

impl HedgedRequestPolicy {
    /// Validates hedge policy invariants and cross-checks anti-amplification limits against [`RetryPolicy`].
    pub fn validate_with_retry(&self, retry: &RetryPolicy) -> Result<(), ResilienceError> {
        if !self.enabled {
            return Ok(());
        }
        if self.hedge_delay.is_zero() {
            return Err(ResilienceError::HedgePolicyViolation {
                reason: Arc::from(
                    "hedge_delay must be non-zero to avoid immediate request fan-out",
                ),
            });
        }
        if self.max_concurrent_attempts.get() < 2 || self.max_concurrent_attempts.get() > 3 {
            return Err(ResilienceError::HedgePolicyViolation {
                reason: Arc::from("max_concurrent_attempts for hedging must be within 2..=3"),
            });
        }
        if !self.require_replayable_body {
            return Err(ResilienceError::HedgePolicyViolation {
                reason: Arc::from("hedging cannot disable require_replayable_body"),
            });
        }
        if !self.require_losing_branch_cancellation {
            return Err(ResilienceError::HedgePolicyViolation {
                reason: Arc::from("hedging requires cancellation of losing branches"),
            });
        }
        if !self.require_feedback_for_all_attempts {
            return Err(ResilienceError::HedgePolicyViolation {
                reason: Arc::from("hedging requires feedback delivery from every attempt"),
            });
        }
        if self.max_combined_attempts.get()
            > retry
                .max_attempts
                .get()
                .saturating_add(self.max_concurrent_attempts.get())
        {
            return Err(ResilienceError::HedgePolicyViolation {
                reason: Arc::from(
                    "max_combined_attempts must tightly bound retry + hedge amplification",
                ),
            });
        }
        Ok(())
    }
}

impl Default for HedgedRequestPolicy {
    fn default() -> Self {
        let mut strictly_idempotent_methods = BTreeSet::new();
        strictly_idempotent_methods.insert(HttpMethod::GET);
        strictly_idempotent_methods.insert(HttpMethod::HEAD);
        strictly_idempotent_methods.insert(HttpMethod::OPTIONS);
        Self {
            enabled: false,
            max_concurrent_attempts: NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN),
            hedge_delay: Duration::from_millis(50),
            strictly_idempotent_methods,
            max_combined_attempts: NonZeroU32::new(3).unwrap_or(NonZeroU32::MIN),
            require_replayable_body: true,
            require_losing_branch_cancellation: true,
            require_feedback_for_all_attempts: true,
        }
    }
}

/// Runtime safety checklist evaluated before planning any hedged attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HedgingSafetyInput {
    /// Incoming request HTTP method.
    pub method: HttpMethod,
    /// Incoming body replayability classification.
    pub body: BodyReplayability,
    /// Remaining overall request deadline budget.
    pub remaining_deadline: Duration,
    /// Remaining request concurrency slots available in bulkhead/budget.
    pub available_concurrency_budget: u32,
    /// Total attempts already initiated (retries + primary).
    pub attempts_started: u32,
    /// Whether transport runtime supports cancelling losing branches and reporting all outcomes.
    pub transport_supports_branch_cancellation: bool,
}

/// Specific reason hedging cannot proceed safely for a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HedgingSafetyViolation {
    /// Policy disables hedging.
    PolicyDisabled,
    /// Transport adapter does not yet implement losing-branch cancellation & per-attempt feedback.
    TransportCancellationUnsupported,
    /// Method is not strictly idempotent.
    NonIdempotentMethod,
    /// Body stream cannot be safely replayed concurrently.
    BodyNotReplayable,
    /// Remaining request deadline cannot safely absorb `hedge_delay` + useful attempt time.
    InsufficientLatencyBudget,
    /// No concurrency budget remains to spawn an extra attempt.
    InsufficientConcurrencyBudget,
    /// Combined retry/hedge cap (`max_combined_attempts`) reached.
    AmplificationCapReached,
}

/// Bounded execution parameters produced only when all hedge safety invariants hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HedgedExecutionPlan {
    /// Delay before dispatching speculative secondary attempt.
    pub hedge_delay: Duration,
    /// Maximum additional speculative attempts approved for this request.
    pub max_additional_attempts: u32,
    /// Maximum remaining combined attempts allowed.
    pub remaining_attempt_budget: u32,
}

/// Validates every mandatory [`HedgedRequestPolicy`] safety precondition before allowing hedging.
pub fn validate_hedging_preconditions(
    policy: &HedgedRequestPolicy,
    input: &HedgingSafetyInput,
) -> Result<HedgedExecutionPlan, HedgingSafetyViolation> {
    if !policy.enabled {
        return Err(HedgingSafetyViolation::PolicyDisabled);
    }
    if policy.require_losing_branch_cancellation && !input.transport_supports_branch_cancellation {
        return Err(HedgingSafetyViolation::TransportCancellationUnsupported);
    }
    if !policy.strictly_idempotent_methods.contains(&input.method) {
        return Err(HedgingSafetyViolation::NonIdempotentMethod);
    }
    if policy.require_replayable_body && input.body == BodyReplayability::NonReplayableStream {
        return Err(HedgingSafetyViolation::BodyNotReplayable);
    }
    if input.remaining_deadline <= policy.hedge_delay {
        return Err(HedgingSafetyViolation::InsufficientLatencyBudget);
    }
    if input.available_concurrency_budget == 0 {
        return Err(HedgingSafetyViolation::InsufficientConcurrencyBudget);
    }
    if input.attempts_started >= policy.max_combined_attempts.get() {
        return Err(HedgingSafetyViolation::AmplificationCapReached);
    }
    let remaining = policy
        .max_combined_attempts
        .get()
        .saturating_sub(input.attempts_started);
    let max_additional = remaining
        .min(policy.max_concurrent_attempts.get().saturating_sub(1))
        .min(input.available_concurrency_budget);
    if max_additional == 0 {
        return Err(HedgingSafetyViolation::AmplificationCapReached);
    }

    Ok(HedgedExecutionPlan {
        hedge_delay: policy.hedge_delay,
        max_additional_attempts: max_additional,
        remaining_attempt_budget: remaining,
    })
}
