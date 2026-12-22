//! Typed, engine-neutral load-balancing errors (`load-balancing-v1`).

use std::fmt;
use std::sync::Arc;

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};

use crate::routing::RoutingError;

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
            Self::InternalFailure => "LB_INTERNAL_FAILURE",
        }
    }
}

impl fmt::Display for LoadBalancerErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Product-owned load-balancing error.
///
/// Never exposes Pingora, Tokio, lock-poisoning, I/O, or third-party RNG types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadBalancerError {
    /// No candidates were supplied in `UpstreamCandidates`.
    EmptyCandidates {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Pinned snapshot generation.
        generation: RuntimeGeneration,
    },
    /// All configured candidates were excluded by WP-009 eligibility filtering.
    NoEligibleCandidates {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Pinned snapshot generation.
        generation: RuntimeGeneration,
    },
    /// Algorithm identifier is unknown or unregistered.
    UnknownAlgorithm {
        /// Unrecognized algorithm identifier string.
        algorithm_id: Arc<str>,
    },
    /// Invalid algorithm ID syntax or incompatible configuration.
    InvalidConfiguration {
        /// Bounded validation diagnostic reason.
        reason: Arc<str>,
    },
    /// Zero weight or overflowing weight sum encountered.
    InvalidWeight {
        /// Optional backend identifier associated with the invalid weight.
        backend_id: Option<BackendId>,
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Request key is required by the algorithm but was absent.
    MissingRequestKey {
        /// Algorithm identifier that requires a key.
        algorithm_id: Arc<str>,
    },
    /// Target generation or group does not match the balancer state/policy.
    IncompatibleState {
        /// Expected generation bound to the state, if applicable.
        expected_generation: Option<RuntimeGeneration>,
        /// Observed generation from selection input.
        actual_generation: RuntimeGeneration,
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// No load-balancing policy is registered for the upstream group.
    UnknownUpstreamGroup {
        /// Upstream group identifier missing from the generation policy.
        group_id: UpstreamGroupId,
        /// Pinned generation inspected.
        generation: RuntimeGeneration,
    },
    /// OS entropy / random source unavailable.
    RandomSourceUnavailable {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Internal failure such as a poisoned per-group mutex or invalid custom selection.
    InternalFailure {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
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
            Self::InternalFailure { .. } => LoadBalancerErrorCode::InternalFailure,
        }
    }
}

impl fmt::Display for LoadBalancerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyCandidates {
                group_id,
                generation,
            } => write!(
                f,
                "upstream group '{group_id}' has no candidates at generation {generation}"
            ),
            Self::NoEligibleCandidates {
                group_id,
                generation,
            } => write!(
                f,
                "upstream group '{group_id}' has zero eligible candidates at generation {generation}"
            ),
            Self::UnknownAlgorithm { algorithm_id } => {
                write!(f, "unknown load-balancing algorithm '{algorithm_id}'")
            }
            Self::InvalidConfiguration { reason } => {
                write!(f, "invalid load-balancing configuration: {reason}")
            }
            Self::InvalidWeight {
                backend_id: Some(id),
                reason,
            } => write!(f, "invalid weight for backend '{id}': {reason}"),
            Self::InvalidWeight {
                backend_id: None,
                reason,
            } => write!(f, "invalid weight configuration: {reason}"),
            Self::MissingRequestKey { algorithm_id } => {
                write!(
                    f,
                    "load-balancing algorithm '{algorithm_id}' requires a request key"
                )
            }
            Self::IncompatibleState {
                expected_generation: Some(expected),
                actual_generation,
                reason,
            } => write!(
                f,
                "incompatible load-balancer state (expected generation {expected}, got {actual_generation}): {reason}"
            ),
            Self::IncompatibleState {
                expected_generation: None,
                actual_generation,
                reason,
            } => write!(
                f,
                "incompatible load-balancer state at generation {actual_generation}: {reason}"
            ),
            Self::UnknownUpstreamGroup {
                group_id,
                generation,
            } => write!(
                f,
                "no load-balancing policy configured for upstream group '{group_id}' at generation {generation}"
            ),
            Self::RandomSourceUnavailable { reason } => {
                write!(f, "random source unavailable: {reason}")
            }
            Self::InternalFailure { reason } => {
                write!(f, "internal load-balancer failure: {reason}")
            }
        }
    }
}

impl std::error::Error for LoadBalancerError {}

impl From<LoadBalancerError> for RoutingError {
    fn from(value: LoadBalancerError) -> Self {
        match value {
            LoadBalancerError::IncompatibleState {
                expected_generation: Some(expected),
                actual_generation,
                ..
            } if expected != actual_generation => Self::GenerationMismatch {
                request_generation: actual_generation,
                snapshot_generation: expected,
            },
            other => Self::InternalRegistryInconsistency {
                reason: Arc::from(other.to_string()),
            },
        }
    }
}
