//! Typed, engine-neutral routing and upstream-resolution errors (`routing-upstream-v1`).

use std::fmt;
use std::sync::Arc;

use taiz_domain::{RouteId, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::{ErrorCategory, ErrorKindClass, SharedErrorSource, TaizErrorMetadata};

use crate::pipeline::PipelineError;

/// Stable machine-readable error codes for WP-007 routing and upstream resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoutingErrorCode {
    /// Request routing input failed syntax/domain normalization checks.
    InvalidInput,
    /// Request description generation does not match the supplied runtime snapshot handle.
    GenerationMismatch,
    /// Runtime snapshot contains conflicting equal-precedence routes.
    AmbiguousSnapshot,
    /// Matched route (or lookup) references an upstream group absent from the pinned snapshot.
    MissingUpstreamGroup,
    /// Upstream group in snapshot is empty or structurally invalid.
    InvalidUpstreamGroup,
    /// Internal routing or candidate selection contract violation.
    InternalRegistryInconsistency,
}

impl RoutingErrorCode {
    /// Returns the stable programmatic error code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "ROUTING_INVALID_INPUT",
            Self::GenerationMismatch => "ROUTING_GENERATION_MISMATCH",
            Self::AmbiguousSnapshot => "ROUTING_AMBIGUOUS_SNAPSHOT",
            Self::MissingUpstreamGroup => "ROUTING_MISSING_UPSTREAM_GROUP",
            Self::InvalidUpstreamGroup => "ROUTING_INVALID_UPSTREAM_GROUP",
            Self::InternalRegistryInconsistency => "ROUTING_INTERNAL_INCONSISTENCY",
        }
    }
}

impl fmt::Display for RoutingErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Product-owned routing and upstream resolution error.
///
/// Never exposes Pingora, Hyper, or Tokio types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutingError {
    /// Malformed or non-origin request authority/path supplied to routing.
    InvalidInput {
        /// Bounded diagnostic reason (no raw secrets).
        reason: Arc<str>,
    },
    /// Request generation differs from the supplied `RuntimeHandle` generation.
    GenerationMismatch {
        /// Generation recorded on the incoming request description.
        request_generation: RuntimeGeneration,
        /// Generation bound to the runtime handle passed to the router.
        snapshot_generation: RuntimeGeneration,
    },
    /// Snapshot contained overlapping equal-precedence matching routes.
    AmbiguousSnapshot {
        /// Higher-priority route identifier in snapshot ordering.
        first_route_id: RouteId,
        /// Conflicting route identifier.
        second_route_id: RouteId,
        /// Runtime generation of the inspected snapshot.
        generation: RuntimeGeneration,
    },
    /// Referenced upstream group is missing from the pinned snapshot.
    MissingUpstreamGroup {
        /// Matched route identifier, when resolved via route matching.
        route_id: Option<RouteId>,
        /// Missing upstream group identifier.
        group_id: UpstreamGroupId,
        /// Runtime generation of the inspected snapshot.
        generation: RuntimeGeneration,
    },
    /// Upstream group has zero backends or invalid structure.
    InvalidUpstreamGroup {
        /// Invalid upstream group identifier.
        group_id: UpstreamGroupId,
        /// Bounded structural error reason.
        reason: Arc<str>,
        /// Runtime generation of the inspected snapshot.
        generation: RuntimeGeneration,
    },
    /// Unexpected registry or candidate-consumer contract failure.
    InternalRegistryInconsistency {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
}

impl RoutingError {
    /// Returns the stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> RoutingErrorCode {
        match self {
            Self::InvalidInput { .. } => RoutingErrorCode::InvalidInput,
            Self::GenerationMismatch { .. } => RoutingErrorCode::GenerationMismatch,
            Self::AmbiguousSnapshot { .. } => RoutingErrorCode::AmbiguousSnapshot,
            Self::MissingUpstreamGroup { .. } => RoutingErrorCode::MissingUpstreamGroup,
            Self::InvalidUpstreamGroup { .. } => RoutingErrorCode::InvalidUpstreamGroup,
            Self::InternalRegistryInconsistency { .. } => {
                RoutingErrorCode::InternalRegistryInconsistency
            }
        }
    }

    /// Maps this routing error to the WP-006 pipeline error taxonomy while preserving source chain.
    #[must_use]
    pub fn into_pipeline_error(self) -> PipelineError {
        match self {
            Self::InvalidInput { reason } => PipelineError::MalformedRequest { reason },
            other => {
                let reason = Arc::from(other.code().as_str());
                PipelineError::InternalAdapterFailureWithSource {
                    reason,
                    source: SharedErrorSource::new(other),
                }
            }
        }
    }
}

impl fmt::Display for RoutingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput { reason } => write!(f, "invalid routing input: {reason}"),
            Self::GenerationMismatch {
                request_generation,
                snapshot_generation,
            } => write!(
                f,
                "request generation {request_generation} does not match pinned snapshot generation {snapshot_generation}"
            ),
            Self::AmbiguousSnapshot {
                first_route_id,
                second_route_id,
                generation,
            } => write!(
                f,
                "ambiguous snapshot at generation {generation} between routes '{first_route_id}' and '{second_route_id}'"
            ),
            Self::MissingUpstreamGroup {
                route_id: Some(route_id),
                group_id,
                generation,
            } => write!(
                f,
                "route '{route_id}' references missing upstream group '{group_id}' at generation {generation}"
            ),
            Self::MissingUpstreamGroup {
                route_id: None,
                group_id,
                generation,
            } => write!(
                f,
                "missing upstream group '{group_id}' at generation {generation}"
            ),
            Self::InvalidUpstreamGroup {
                group_id,
                reason,
                generation,
            } => write!(
                f,
                "invalid upstream group '{group_id}' at generation {generation}: {reason}"
            ),
            Self::InternalRegistryInconsistency { reason } => {
                write!(f, "internal routing registry inconsistency: {reason}")
            }
        }
    }
}

impl std::error::Error for RoutingError {}

impl TaizErrorMetadata for RoutingError {
    fn code_str(&self) -> &'static str {
        self.code().as_str()
    }

    fn subsystem(&self) -> &'static str {
        "routing"
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::InvalidInput { .. } => "normalize_input",
            Self::GenerationMismatch { .. } => "verify_generation",
            Self::AmbiguousSnapshot { .. } => "match_route",
            Self::MissingUpstreamGroup { .. } | Self::InvalidUpstreamGroup { .. } => {
                "resolve_upstream_group"
            }
            Self::InternalRegistryInconsistency { .. } => "select_backend",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidInput { .. } => ErrorCategory::Validation,
            Self::InternalRegistryInconsistency { .. } => ErrorCategory::Internal,
            Self::GenerationMismatch { .. }
            | Self::AmbiguousSnapshot { .. }
            | Self::MissingUpstreamGroup { .. }
            | Self::InvalidUpstreamGroup { .. } => ErrorCategory::Routing,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self {
            Self::InvalidInput { .. } => ErrorKindClass::ClientCaused,
            Self::InternalRegistryInconsistency { .. } => ErrorKindClass::ProgrammingDefect,
            Self::GenerationMismatch { .. }
            | Self::AmbiguousSnapshot { .. }
            | Self::MissingUpstreamGroup { .. }
            | Self::InvalidUpstreamGroup { .. } => ErrorKindClass::ExpectedOperational,
        }
    }
}

impl From<RoutingError> for PipelineError {
    fn from(value: RoutingError) -> Self {
        value.into_pipeline_error()
    }
}
