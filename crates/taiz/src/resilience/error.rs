//! Typed, engine-neutral health and resilience errors (`health-resilience-v1`).

use std::fmt;
use std::sync::Arc;

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};

/// Stable machine-readable error codes for WP-009 health and resilience.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResilienceErrorCode {
    /// Health, breaker, retry, timeout, or scheduler configuration is invalid.
    InvalidConfiguration,
    /// Circuit breaker is open or half-open trial limit is saturated.
    CircuitOpen,
    /// Zero eligible backends remained after health/breaker/exclusion filtering.
    NoEligibleBackends,
    /// Request or probe generation does not match pinned runtime generation.
    GenerationMismatch,
    /// Stale health or circuit-breaker epoch was rejected.
    StaleEpoch,
    /// Bounded active probe queue is full or scheduler is shutting down.
    ProbeSchedulerRejected,
    /// Retry budget for the configured scope is exhausted.
    RetryBudgetExhausted,
    /// Overall request deadline elapsed before an attempt or retry could start.
    DeadlineExceeded,
    /// Internal resilience lock or state failure.
    InternalFailure,
}

impl ResilienceErrorCode {
    /// Returns the stable machine-readable code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidConfiguration => "RESILIENCE_INVALID_CONFIGURATION",
            Self::CircuitOpen => "RESILIENCE_CIRCUIT_OPEN",
            Self::NoEligibleBackends => "RESILIENCE_NO_ELIGIBLE_BACKENDS",
            Self::GenerationMismatch => "RESILIENCE_GENERATION_MISMATCH",
            Self::StaleEpoch => "RESILIENCE_STALE_EPOCH",
            Self::ProbeSchedulerRejected => "RESILIENCE_PROBE_SCHEDULER_REJECTED",
            Self::RetryBudgetExhausted => "RESILIENCE_RETRY_BUDGET_EXHAUSTED",
            Self::DeadlineExceeded => "RESILIENCE_DEADLINE_EXCEEDED",
            Self::InternalFailure => "RESILIENCE_INTERNAL_FAILURE",
        }
    }
}

impl fmt::Display for ResilienceErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Product-owned health & resilience error.
///
/// Never exposes Pingora, Tokio, socket, or lock-poisoning internals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResilienceError {
    /// Invalid timeout, threshold, concurrency, or policy configuration.
    InvalidConfiguration {
        /// Bounded validation reason.
        reason: Arc<str>,
    },
    /// Circuit breaker rejected attempt admission.
    CircuitOpen {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Rejected backend identifier.
        backend_id: BackendId,
        /// Whether rejection was due to saturated half-open trials.
        half_open_saturated: bool,
    },
    /// No eligible backends remained in `group_id` after filtering.
    NoEligibleBackends {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
    },
    /// Snapshot/policy generation mismatch.
    GenerationMismatch {
        /// Expected generation.
        expected: RuntimeGeneration,
        /// Observed generation.
        actual: RuntimeGeneration,
    },
    /// Stale epoch result attempted to mutate a newer state epoch.
    StaleEpoch {
        /// Epoch currently active on the state machine.
        current_epoch: u64,
        /// Stale epoch carried by the update.
        provided_epoch: u64,
    },
    /// Bounded active probe scheduler rejected submission (queue full or stopped).
    ProbeSchedulerRejected {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Retry budget exhausted for the active scope.
    RetryBudgetExhausted {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Overall request deadline elapsed.
    DeadlineExceeded {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Unexpected internal synchronization or invariant failure.
    InternalFailure {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
}

impl ResilienceError {
    /// Returns the stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> ResilienceErrorCode {
        match self {
            Self::InvalidConfiguration { .. } => ResilienceErrorCode::InvalidConfiguration,
            Self::CircuitOpen { .. } => ResilienceErrorCode::CircuitOpen,
            Self::NoEligibleBackends { .. } => ResilienceErrorCode::NoEligibleBackends,
            Self::GenerationMismatch { .. } => ResilienceErrorCode::GenerationMismatch,
            Self::StaleEpoch { .. } => ResilienceErrorCode::StaleEpoch,
            Self::ProbeSchedulerRejected { .. } => ResilienceErrorCode::ProbeSchedulerRejected,
            Self::RetryBudgetExhausted { .. } => ResilienceErrorCode::RetryBudgetExhausted,
            Self::DeadlineExceeded { .. } => ResilienceErrorCode::DeadlineExceeded,
            Self::InternalFailure { .. } => ResilienceErrorCode::InternalFailure,
        }
    }
}

impl fmt::Display for ResilienceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfiguration { reason } => {
                write!(f, "invalid resilience configuration: {reason}")
            }
            Self::CircuitOpen {
                group_id,
                backend_id,
                half_open_saturated: true,
            } => write!(
                f,
                "half-open trial admission limit reached for backend '{backend_id}' in group '{group_id}'"
            ),
            Self::CircuitOpen {
                group_id,
                backend_id,
                half_open_saturated: false,
            } => write!(
                f,
                "circuit breaker open for backend '{backend_id}' in group '{group_id}'"
            ),
            Self::NoEligibleBackends { group_id } => {
                write!(f, "no eligible backends available in group '{group_id}'")
            }
            Self::GenerationMismatch { expected, actual } => write!(
                f,
                "resilience generation mismatch: expected {expected}, got {actual}"
            ),
            Self::StaleEpoch {
                current_epoch,
                provided_epoch,
            } => write!(
                f,
                "stale resilience epoch {provided_epoch} ignored (current epoch {current_epoch})"
            ),
            Self::ProbeSchedulerRejected { reason } => {
                write!(f, "active probe scheduler rejected work: {reason}")
            }
            Self::RetryBudgetExhausted { reason } => write!(f, "retry budget exhausted: {reason}"),
            Self::DeadlineExceeded { reason } => write!(f, "request deadline exceeded: {reason}"),
            Self::InternalFailure { reason } => {
                write!(f, "internal resilience failure: {reason}")
            }
        }
    }
}

impl std::error::Error for ResilienceError {}
