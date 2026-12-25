//! Typed, engine-neutral health and resilience errors (`WP-009` + `WP-009-O`).
//!
//! Uses `thiserror` with stable error codes, [`TaizErrorMetadata`], and optional
//! preserved causal sources via [`SharedErrorSource`] without exposing Pingora,
//! Tokio, socket, or internal lock details.

use std::fmt;
use std::sync::Arc;

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::{ErrorCategory, ErrorKindClass, SharedErrorSource, TaizErrorMetadata};
use thiserror::Error;

/// Stable machine-readable error codes for `taiz-resilience`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResilienceErrorCode {
    /// Health, breaker, bulkhead, shedding, outlier, retry, timeout, or scheduler config is invalid.
    InvalidConfiguration,
    /// Circuit breaker is open or half-open trial limit is saturated.
    CircuitOpen,
    /// Bulkhead or concurrency limiter rejected admission.
    BulkheadRejected,
    /// Load shedding rejected request due to saturation or deadline pressure.
    LoadShed,
    /// Rate limit integration gate denied admission.
    RateLimited,
    /// Zero eligible backends remained after health/breaker/outlier/exclusion filtering.
    NoEligibleBackends,
    /// Request or probe generation does not match pinned runtime generation.
    GenerationMismatch,
    /// Stale health, circuit-breaker, or outlier epoch was rejected.
    StaleEpoch,
    /// Bounded active probe queue is full or scheduler is shutting down.
    ProbeSchedulerRejected,
    /// Retry budget for the configured scope is exhausted.
    RetryBudgetExhausted,
    /// Overall request deadline elapsed before an attempt or retry could start.
    DeadlineExceeded,
    /// Hedged request safety contract was violated.
    HedgePolicyViolation,
    /// Fallback policy could not produce a valid response.
    FallbackUnavailable,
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
            Self::BulkheadRejected => "RESILIENCE_BULKHEAD_REJECTED",
            Self::LoadShed => "RESILIENCE_LOAD_SHED",
            Self::RateLimited => "RESILIENCE_RATE_LIMITED",
            Self::NoEligibleBackends => "RESILIENCE_NO_ELIGIBLE_BACKENDS",
            Self::GenerationMismatch => "RESILIENCE_GENERATION_MISMATCH",
            Self::StaleEpoch => "RESILIENCE_STALE_EPOCH",
            Self::ProbeSchedulerRejected => "RESILIENCE_PROBE_SCHEDULER_REJECTED",
            Self::RetryBudgetExhausted => "RESILIENCE_RETRY_BUDGET_EXCEEDED",
            Self::DeadlineExceeded => "RESILIENCE_DEADLINE_EXCEEDED",
            Self::HedgePolicyViolation => "RESILIENCE_HEDGE_POLICY_VIOLATION",
            Self::FallbackUnavailable => "RESILIENCE_FALLBACK_UNAVAILABLE",
            Self::InternalFailure => "RESILIENCE_INTERNAL_FAILURE",
        }
    }
}

impl fmt::Display for ResilienceErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Product-owned health & resilience error preserving category and source chains.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ResilienceError {
    /// Invalid timeout, threshold, concurrency, or policy configuration.
    #[error("invalid resilience configuration: {reason}")]
    InvalidConfiguration {
        /// Bounded validation reason.
        reason: Arc<str>,
    },
    /// Invalid policy configuration wrapping an underlying typed source error.
    #[error("invalid resilience configuration: {reason}: {source}")]
    InvalidConfigurationWithSource {
        /// Bounded validation reason.
        reason: Arc<str>,
        /// Preserved underlying source chain.
        #[source]
        source: SharedErrorSource,
    },
    /// Circuit breaker rejected attempt admission.
    #[error("{}", format_circuit_open(group_id, backend_id, *half_open_saturated))]
    CircuitOpen {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Rejected backend identifier.
        backend_id: BackendId,
        /// Whether rejection was due to saturated half-open trials.
        half_open_saturated: bool,
    },
    /// Bulkhead or concurrency limiter rejected admission.
    #[error("resilience bulkhead/concurrency rejected for scope '{scope}': {reason}")]
    BulkheadRejected {
        /// Bounded scope label (`"backend"`, `"upstream_group"`, `"route"`, `"service"`).
        scope: &'static str,
        /// Bounded reason.
        reason: Arc<str>,
    },
    /// Load shedding policy rejected admission.
    #[error("request shed under load pressure: {reason}")]
    LoadShed {
        /// Bounded shedding reason.
        reason: Arc<str>,
    },
    /// Rate-limit admission contract denied the request.
    #[error("rate limit admission rejected: {reason}")]
    RateLimited {
        /// Bounded reason tag.
        reason: Arc<str>,
    },
    /// No eligible backends remained in `group_id` after filtering.
    #[error("no eligible backends available in group '{group_id}'")]
    NoEligibleBackends {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
    },
    /// Snapshot/policy generation mismatch.
    #[error("resilience generation mismatch: expected {expected}, got {actual}")]
    GenerationMismatch {
        /// Expected generation.
        expected: RuntimeGeneration,
        /// Observed generation.
        actual: RuntimeGeneration,
    },
    /// Stale epoch result attempted to mutate a newer state epoch.
    #[error("stale resilience epoch {provided_epoch} ignored (current epoch {current_epoch})")]
    StaleEpoch {
        /// Epoch currently active on the state machine.
        current_epoch: u64,
        /// Stale epoch carried by the update.
        provided_epoch: u64,
    },
    /// Bounded active probe scheduler rejected submission (queue full or stopped).
    #[error("active probe scheduler rejected work: {reason}")]
    ProbeSchedulerRejected {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Retry budget exhausted for the active scope.
    #[error("retry budget exhausted: {reason}")]
    RetryBudgetExhausted {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Overall request deadline elapsed.
    #[error("request deadline exceeded: {reason}")]
    DeadlineExceeded {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Hedged request execution violated safety requirements.
    #[error("hedged request safety contract violated: {reason}")]
    HedgePolicyViolation {
        /// Bounded violation reason.
        reason: Arc<str>,
    },
    /// Fallback could not supply an eligible response.
    #[error("fallback unavailable: {reason}")]
    FallbackUnavailable {
        /// Bounded reason.
        reason: Arc<str>,
    },
    /// Unexpected internal synchronization or invariant failure.
    #[error("internal resilience failure: {reason}")]
    InternalFailure {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
}

fn format_circuit_open(
    group_id: &UpstreamGroupId,
    backend_id: &BackendId,
    half_open_saturated: bool,
) -> String {
    if half_open_saturated {
        format!(
            "half-open trial admission limit reached for backend '{backend_id}' in group '{group_id}'"
        )
    } else {
        format!("circuit breaker open for backend '{backend_id}' in group '{group_id}'")
    }
}

impl ResilienceError {
    /// Returns the stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> ResilienceErrorCode {
        match self {
            Self::InvalidConfiguration { .. } | Self::InvalidConfigurationWithSource { .. } => {
                ResilienceErrorCode::InvalidConfiguration
            }
            Self::CircuitOpen { .. } => ResilienceErrorCode::CircuitOpen,
            Self::BulkheadRejected { .. } => ResilienceErrorCode::BulkheadRejected,
            Self::LoadShed { .. } => ResilienceErrorCode::LoadShed,
            Self::RateLimited { .. } => ResilienceErrorCode::RateLimited,
            Self::NoEligibleBackends { .. } => ResilienceErrorCode::NoEligibleBackends,
            Self::GenerationMismatch { .. } => ResilienceErrorCode::GenerationMismatch,
            Self::StaleEpoch { .. } => ResilienceErrorCode::StaleEpoch,
            Self::ProbeSchedulerRejected { .. } => ResilienceErrorCode::ProbeSchedulerRejected,
            Self::RetryBudgetExhausted { .. } => ResilienceErrorCode::RetryBudgetExhausted,
            Self::DeadlineExceeded { .. } => ResilienceErrorCode::DeadlineExceeded,
            Self::HedgePolicyViolation { .. } => ResilienceErrorCode::HedgePolicyViolation,
            Self::FallbackUnavailable { .. } => ResilienceErrorCode::FallbackUnavailable,
            Self::InternalFailure { .. } => ResilienceErrorCode::InternalFailure,
        }
    }
}

impl TaizErrorMetadata for ResilienceError {
    fn code_str(&self) -> &'static str {
        self.code().as_str()
    }

    fn subsystem(&self) -> &'static str {
        "resilience"
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::InvalidConfiguration { .. } | Self::InvalidConfigurationWithSource { .. } => {
                "validate_policy"
            }
            Self::CircuitOpen { .. } => "admit_circuit_breaker",
            Self::BulkheadRejected { .. } => "acquire_bulkhead",
            Self::LoadShed { .. } => "evaluate_load_shedding",
            Self::RateLimited { .. } => "evaluate_rate_limit",
            Self::NoEligibleBackends { .. } => "filter_eligible_backends",
            Self::GenerationMismatch { .. } => "publish_generation",
            Self::StaleEpoch { .. } => "reconcile_epoch",
            Self::ProbeSchedulerRejected { .. } => "schedule_active_probe",
            Self::RetryBudgetExhausted { .. } => "consume_retry_budget",
            Self::DeadlineExceeded { .. } => "check_deadline",
            Self::HedgePolicyViolation { .. } => "validate_hedge",
            Self::FallbackUnavailable { .. } => "evaluate_fallback",
            Self::InternalFailure { .. } => "resilience_lock",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidConfiguration { .. } | Self::InvalidConfigurationWithSource { .. } => {
                ErrorCategory::Configuration
            }
            Self::InternalFailure { .. } => ErrorCategory::Internal,
            _ => ErrorCategory::Resilience,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self {
            Self::InvalidConfiguration { .. }
            | Self::InvalidConfigurationWithSource { .. }
            | Self::GenerationMismatch { .. } => ErrorKindClass::ExpectedOperational,
            Self::InternalFailure { .. } => ErrorKindClass::ProgrammingDefect,
            _ => ErrorKindClass::ExpectedOperational,
        }
    }

    fn is_retryable(&self) -> bool {
        matches!(self, Self::CircuitOpen { .. })
    }
}
