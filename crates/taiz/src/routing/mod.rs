//! Product-owned routing and upstream group resolution (`routing-upstream-v1`).
//!
//! Matches incoming requests against a single request-pinned [`crate::runtime::RuntimeHandle`]
//! and resolves the target upstream group to canonically ordered [`BackendCandidate`] entries
//! without performing backend selection, health filtering, DNS lookup, or Pingora I/O.

mod engine;
mod error;
mod model;

pub use engine::{
    BackendSelector, RouteMatcher, RoutedDispatcher, SnapshotRouter, UpstreamRegistry,
};
pub use error::{RoutingError, RoutingErrorCode};
pub use model::{
    BackendCandidate, ResolvedRoute, RouteDecision, RouteMatchOutcome, RoutingInput,
    UpstreamCandidates,
};
