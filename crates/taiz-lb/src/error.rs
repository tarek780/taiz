//! Typed, engine-neutral load-balancing errors (`load-balancing-v1`, `WP-009-O`).

use std::fmt;
use std::sync::Arc;

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::{ErrorCategory, ErrorKindClass, SharedErrorSource, TaizErrorMetadata};
use thiserror::Error;

/// Stable machine-readable error codes for WP-008 load balancing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LoadBalancerErrorCode {
    /// Upstream candidate collection supplied to selection was empty.
    EmptyCandidates,
    /// Eligibility filtering excluded all candidates for the upstream group.
    NoEligibleCandidates,
    /// Requested load-balancing algorithm identifier is not registered.
    UnknownAlgorithm,
    /// Load-balancing algorithm or policy configuration failed validation.
    InvalidConfiguration,
    /// Candidate weight is zero or combined weights overflow supported bounds.
    InvalidWeight,
    /// Selected algorithm requires a request key that was omitted.
    MissingRequestKey,
    /// Selection target generation/group does not match the policy or instance state.
    IncompatibleState,
    /// No load-balancing policy is configured for the requested upstream group.
    UnknownUpstreamGroup,
    /// Production randomness source could not be initialized or read.
    RandomSourceUnavailable,
    /// Selection reservation lease was already finalized (double-release guard).
    LeaseAlreadyFinalized,
    /// Internal state, lock, or algorithm contract violation.
    InternalFailure,
}

impl LoadBalancerErrorCode {
    /// Returns the stable machine-readable code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyCandidates => "LB_EMPTY_CANDIDATES",
            Self::NoEligibleCandidates => "LB_NO_ELIGIBLE_CANDIDATES",
            Self::UnknownAlgorithm => "LB_UNKNOWN_ALGORITHM",
            Self::InvalidConfiguration => "LB_INVALID_CONFIGURATION",
            Self::InvalidWeight => "LB_INVALID_WEIGHT",
            Self::MissingRequestKey => "LB_MISSING_REQUEST_KEY",
            Self::IncompatibleState => "LB_INCOMPATIBLE_STATE",
            Self::UnknownUpstreamGroup => "LB_UNKNOWN_UPSTREAM_GROUP",
            Self::RandomSourceUnavailable => "LB_RANDOM_SOURCE_UNAVAILABLE",
            Self::LeaseAlreadyFinalized => "LB_LEASE_ALREADY_FINALIZED",
            Self::InternalFailure => "LB_INTERNAL_FAILURE",
        }
    }
}

impl fmt::Display for LoadBalancerErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Product-owned load-balancing error with causal source chain support.
///
/// Never exposes Pingora, Tokio, lock-poisoning, I/O, or third-party RNG types.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LoadBalancerError {
    /// No candidates were supplied in `UpstreamCandidates`.
    #[error("upstream group '{group_id}' has no candidates at generation {generation}")]
    EmptyCandidates {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Pinned snapshot generation.
        generation: RuntimeGeneration,
    },
    /// All configured candidates were excluded by eligibility filtering.
    #[error("upstream group '{group_id}' has zero eligible candidates at generation {generation}")]
    NoEligibleCandidates {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Pinned snapshot generation.
        generation: RuntimeGeneration,
    },
    /// Algorithm identifier is unknown or unregistered.
    #[error("unknown load-balancing algorithm '{algorithm_id}'")]
    UnknownAlgorithm {
        /// Unrecognized algorithm identifier string.
        algorithm_id: Arc<str>,
    },
    /// Invalid algorithm ID syntax or incompatible configuration.
    #[error("invalid load-balancing configuration: {reason}")]
    InvalidConfiguration {
        /// Bounded validation diagnostic reason.
        reason: Arc<str>,
    },
    /// Zero weight or overflowing weight sum encountered.
    #[error(
        "{}",
        match backend_id {
            Some(id) => format!("invalid weight for backend '{id}': {reason}"),
            None => format!("invalid weight configuration: {reason}"),
        }
    )]
    InvalidWeight {
        /// Optional backend identifier associated with the invalid weight.
        backend_id: Option<BackendId>,
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Request key is required by the algorithm but was absent.
    #[error("load-balancing algorithm '{algorithm_id}' requires a request key")]
    MissingRequestKey {
        /// Algorithm identifier that requires a key.
        algorithm_id: Arc<str>,
    },
    /// Target generation or group does not match the balancer state/policy.
    #[error("incompatible load-balancer state at generation {actual_generation}: {reason}")]
    IncompatibleState {
        /// Expected generation bound to the state, if applicable.
        expected_generation: Option<RuntimeGeneration>,
        /// Observed generation from selection input.
        actual_generation: RuntimeGeneration,
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// No load-balancing policy is registered for the upstream group.
    #[error(
        "no load-balancing policy configured for upstream group '{group_id}' at generation {generation}"
    )]
    UnknownUpstreamGroup {
        /// Upstream group identifier missing from the generation policy.
        group_id: UpstreamGroupId,
        /// Pinned generation inspected.
        generation: RuntimeGeneration,
    },
    /// OS entropy / random source unavailable.
    #[error("random source unavailable: {reason}")]
    RandomSourceUnavailable {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
        /// Optional causal error source preserved internally.
        #[source]
        source: Option<SharedErrorSource>,
    },
    /// Lease feedback was reported more than once.
    #[error("selection lease for backend '{backend_id}' was already finalized")]
    LeaseAlreadyFinalized {
        /// Backend identifier bound to the finalized lease.
        backend_id: BackendId,
    },
    /// Internal failure such as a poisoned lock, invalid filter, or out-of-set selection.
    #[error("internal load-balancer failure: {reason}")]
    InternalFailure {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
        /// Optional preserved causal error source.
        #[source]
        source: Option<SharedErrorSource>,
    },
}

impl LoadBalancerError {
    /// Returns the stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> LoadBalancerErrorCode {
        match self {
            Self::EmptyCandidates { .. } => LoadBalancerErrorCode::EmptyCandidates,
            Self::NoEligibleCandidates { .. } => LoadBalancerErrorCode::NoEligibleCandidates,
            Self::UnknownAlgorithm { .. } => LoadBalancerErrorCode::UnknownAlgorithm,
            Self::InvalidConfiguration { .. } => LoadBalancerErrorCode::InvalidConfiguration,
            Self::InvalidWeight { .. } => LoadBalancerErrorCode::InvalidWeight,
            Self::MissingRequestKey { .. } => LoadBalancerErrorCode::MissingRequestKey,
            Self::IncompatibleState { .. } => LoadBalancerErrorCode::IncompatibleState,
            Self::UnknownUpstreamGroup { .. } => LoadBalancerErrorCode::UnknownUpstreamGroup,
            Self::RandomSourceUnavailable { .. } => LoadBalancerErrorCode::RandomSourceUnavailable,
            Self::LeaseAlreadyFinalized { .. } => LoadBalancerErrorCode::LeaseAlreadyFinalized,
            Self::InternalFailure { .. } => LoadBalancerErrorCode::InternalFailure,
        }
    }
}

impl TaizErrorMetadata for LoadBalancerError {
    fn code_str(&self) -> &'static str {
        self.code().as_str()
    }

    fn subsystem(&self) -> &'static str {
        "load_balancing"
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::EmptyCandidates { .. } | Self::NoEligibleCandidates { .. } => "filter_candidates",
            Self::UnknownAlgorithm { .. }
            | Self::InvalidConfiguration { .. }
            | Self::InvalidWeight { .. } => "configure",
            Self::MissingRequestKey { .. } => "select",
            Self::IncompatibleState { .. } | Self::UnknownUpstreamGroup { .. } => "resolve_policy",
            Self::RandomSourceUnavailable { .. } => "entropy",
            Self::LeaseAlreadyFinalized { .. } => "release_lease",
            Self::InternalFailure { .. } => "select",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidConfiguration { .. }
            | Self::InvalidWeight { .. }
            | Self::UnknownAlgorithm { .. } => ErrorCategory::Configuration,
            Self::InternalFailure { .. } => ErrorCategory::Internal,
            _ => ErrorCategory::Selection,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self {
            Self::InternalFailure { .. } | Self::LeaseAlreadyFinalized { .. } => {
                ErrorKindClass::ProgrammingDefect
            }
            Self::MissingRequestKey { .. } => ErrorKindClass::ClientCaused,
            _ => ErrorKindClass::ExpectedOperational,
        }
    }
}
