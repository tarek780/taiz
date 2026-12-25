//! Deterministic route matching, upstream registry resolution, and WP-006/WP-008 seams.

use std::collections::BTreeSet;
use std::sync::Arc;

use taiz_domain::{Route, UpstreamGroupId};

use crate::pipeline::{DispatchPlan, PipelineError, RequestDescription, RequestDispatcher};
use crate::routing::error::RoutingError;
use crate::routing::model::{
    BackendCandidate, ResolvedRoute, RouteDecision, RouteMatchOutcome, RoutingInput,
    UpstreamCandidates,
};
use crate::runtime::RuntimeHandle;

/// Engine-neutral route matcher operating on a single request-pinned runtime snapshot.
pub trait RouteMatcher: Send + Sync {
    /// Matches `input` deterministically against `input.runtime().snapshot()`.
    fn match_route(&self, input: &RoutingInput) -> Result<RouteMatchOutcome, RoutingError>;
}

/// Engine-neutral upstream group resolver operating on a single pinned runtime snapshot.
pub trait UpstreamRegistry: Send + Sync {
    /// Resolves `group_id` into canonically ordered, immutable [`UpstreamCandidates`].
    fn resolve_group(
        &self,
        group_id: &UpstreamGroupId,
        runtime: &RuntimeHandle,
    ) -> Result<UpstreamCandidates, RoutingError>;

    /// Resolves the target upstream group of `decision` using the same pinned `runtime`.
    fn resolve_for_decision(
        &self,
        decision: &RouteDecision,
        runtime: &RuntimeHandle,
    ) -> Result<UpstreamCandidates, RoutingError> {
        if decision.generation() != runtime.generation() {
            return Err(RoutingError::GenerationMismatch {
                request_generation: decision.generation(),
                snapshot_generation: runtime.generation(),
            });
        }
        match self.resolve_group(decision.upstream_group_id(), runtime) {
            Ok(candidates) => Ok(candidates),
            Err(RoutingError::MissingUpstreamGroup {
                route_id: None,
                group_id,
                generation,
            }) => Err(RoutingError::MissingUpstreamGroup {
                route_id: Some(decision.route_id().clone()),
                group_id,
                generation,
            }),
            Err(err) => Err(err),
        }
    }
}

/// Proposed WP-007 -> WP-008 backend selection seam (`ADR-006`).
///
/// Consumes a [`RouteDecision`] and immutable [`UpstreamCandidates`] without Pingora types
/// and returns the selected [`BackendCandidate`]. Load-balancing algorithms belong to WP-008.
pub trait BackendSelector: Send + Sync {
    /// Selects a backend candidate for `decision` from `candidates`.
    fn select(
        &self,
        decision: &RouteDecision,
        candidates: &UpstreamCandidates,
    ) -> Result<BackendCandidate, RoutingError>;
}

/// Stateless, lock-free route matcher and upstream resolver over `DomainSnapshot`.
///
/// Relies on the pinned [`RuntimeHandle`] passed per request and never looks up
/// a global mutable store mid-request.
#[derive(Debug, Clone, Copy, Default)]
pub struct SnapshotRouter;

impl SnapshotRouter {
    /// Creates a stateless [`SnapshotRouter`].
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Matches a route and resolves its upstream candidates against the single
    /// snapshot pinned inside `input.runtime()`.
    pub fn resolve(&self, input: &RoutingInput) -> Result<Option<ResolvedRoute>, RoutingError> {
        let span = tracing::debug_span!(
            "routing.resolve",
            generation = input.runtime().generation().value(),
            method = %input.method()
        );
        let _entered = span.enter();
        match self.match_route(input)? {
            RouteMatchOutcome::NoRoute { .. } => {
                tracing::debug!(
                    subsystem = "routing",
                    operation = "resolve",
                    matched = false,
                    "no route matched incoming request"
                );
                Ok(None)
            }
            RouteMatchOutcome::Matched(decision) => {
                let candidates = self.resolve_for_decision(&decision, input.runtime())?;
                tracing::debug!(
                    subsystem = "routing",
                    operation = "resolve",
                    matched = true,
                    route_id = %decision.route_id(),
                    group_id = %decision.upstream_group_id(),
                    candidate_count = candidates.len(),
                    "route matched and resolved upstream candidates"
                );
                Ok(Some(ResolvedRoute::new(decision, candidates)))
            }
        }
    }
}

impl RouteMatcher for SnapshotRouter {
    fn match_route(&self, input: &RoutingInput) -> Result<RouteMatchOutcome, RoutingError> {
        let snapshot = input.runtime().snapshot();
        let generation = snapshot.generation();
        let routes = snapshot.routes();

        let mut matched: Option<&Route> = None;
        for route in routes {
            if !route_matches(route, input) {
                continue;
            }

            if let Some(winner) = matched {
                // Routes are stored sorted by `Route::compare_precedence`. If another
                // matching route has an overlapping equal-precedence definition, surface
                // an explicit ambiguity error rather than relying on slice order.
                if winner.conflicts_with(route) {
                    return Err(RoutingError::AmbiguousSnapshot {
                        first_route_id: winner.id().clone(),
                        second_route_id: route.id().clone(),
                        generation,
                    });
                }
                if winner.host() != route.host() || winner.path_prefix() != route.path_prefix() {
                    break;
                }
            } else {
                matched = Some(route);
            }
        }

        match matched {
            Some(route) => Ok(RouteMatchOutcome::Matched(RouteDecision::new(
                route.id().clone(),
                route.target_group().clone(),
                generation,
            ))),
            None => Ok(RouteMatchOutcome::NoRoute { generation }),
        }
    }
}

impl UpstreamRegistry for SnapshotRouter {
    fn resolve_group(
        &self,
        group_id: &UpstreamGroupId,
        runtime: &RuntimeHandle,
    ) -> Result<UpstreamCandidates, RoutingError> {
        let snapshot = runtime.snapshot();
        let generation = snapshot.generation();
        let Some(group) = snapshot.upstream_group(group_id) else {
            return Err(RoutingError::MissingUpstreamGroup {
                route_id: None,
                group_id: group_id.clone(),
                generation,
            });
        };

        let raw_backends = group.backends();
        if raw_backends.is_empty() {
            return Err(RoutingError::InvalidUpstreamGroup {
                group_id: group_id.clone(),
                reason: Arc::from("upstream group contains zero backends"),
                generation,
            });
        }

        let mut seen_ids = BTreeSet::new();
        let mut candidates = Vec::with_capacity(raw_backends.len());
        for backend in raw_backends {
            if !seen_ids.insert(backend.id()) {
                return Err(RoutingError::InvalidUpstreamGroup {
                    group_id: group_id.clone(),
                    reason: Arc::from(format!("duplicate backend identifier '{}'", backend.id())),
                    generation,
                });
            }
            candidates.push(BackendCandidate::from_domain(backend));
        }

        // Canonical ascending `BackendId` ordering guarantees independence from
        // group construction slice order while preserving duplicate endpoints
        // across distinct `BackendId`s (`ADR-006`).
        candidates.sort_by(|a, b| a.id().cmp(b.id()));

        UpstreamCandidates::new(group.id().clone(), generation, candidates).map_err(|err| {
            RoutingError::InvalidUpstreamGroup {
                group_id: group_id.clone(),
                reason: Arc::from(err.to_string()),
                generation,
            }
        })
    }
}

/// Bridges `taiz_lb::LoadBalancer` into [`BackendSelector`] at the `taiz` composition layer
/// so `taiz-lb` remains completely independent of `taiz::routing`.
impl BackendSelector for taiz_lb::LoadBalancer {
    fn select(
        &self,
        decision: &RouteDecision,
        candidates: &UpstreamCandidates,
    ) -> Result<BackendCandidate, RoutingError> {
        if decision.generation() != candidates.generation() {
            return Err(RoutingError::GenerationMismatch {
                request_generation: decision.generation(),
                snapshot_generation: candidates.generation(),
            });
        }
        if decision.upstream_group_id() != candidates.group_id() {
            return Err(RoutingError::InternalRegistryInconsistency {
                reason: Arc::from("route decision upstream group does not match candidates"),
            });
        }
        let outcome = self
            .select(&taiz_lb::SelectionInput::new(candidates))
            .map_err(|err| RoutingError::InternalRegistryInconsistency {
                reason: Arc::from(err.to_string()),
            })?;
        Ok(outcome.into_candidate())
    }
}

/// Bridges WP-006 [`RequestDispatcher`] -> WP-007 [`SnapshotRouter`] -> WP-008 [`BackendSelector`].
#[derive(Debug, Clone)]
pub struct RoutedDispatcher<S> {
    router: SnapshotRouter,
    selector: S,
    preserve_host: bool,
}

impl<S> RoutedDispatcher<S> {
    /// Creates a dispatcher pairing [`SnapshotRouter`] with a [`BackendSelector`].
    #[must_use]
    pub const fn new(selector: S) -> Self {
        Self {
            router: SnapshotRouter::new(),
            selector,
            preserve_host: true,
        }
    }

    /// Configures whether the downstream `Host` header should be preserved upstream.
    #[must_use]
    pub const fn with_preserve_host(mut self, preserve: bool) -> Self {
        self.preserve_host = preserve;
        self
    }

    /// Returns a reference to the underlying [`BackendSelector`].
    #[must_use]
    pub const fn selector(&self) -> &S {
        &self.selector
    }
}

impl<S: BackendSelector> RequestDispatcher for RoutedDispatcher<S> {
    fn plan(
        &self,
        request: &RequestDescription,
        runtime: &RuntimeHandle,
    ) -> Result<DispatchPlan, PipelineError> {
        let input = RoutingInput::from_request(request, runtime)?;
        let Some(resolved) = self.router.resolve(&input)? else {
            return Err(PipelineError::NoDispatchPlan {
                reason: Arc::from("no route matched incoming request"),
            });
        };

        let (decision, candidates) = resolved.into_parts();
        let selected = self.selector.select(&decision, &candidates)?;
        if !candidates.as_slice().iter().any(|c| c == &selected) {
            return Err(RoutingError::InternalRegistryInconsistency {
                reason: Arc::from("selector returned backend outside resolved upstream candidates"),
            }
            .into());
        }

        Ok(DispatchPlan::new(selected.endpoint().clone())
            .with_preserve_host(self.preserve_host)
            .with_domain_ids(
                Some(decision.route_id().clone()),
                Some(decision.upstream_group_id().clone()),
                Some(selected.id().clone()),
            ))
    }
}

fn route_matches(route: &Route, input: &RoutingInput) -> bool {
    if let Some(expected_host) = route.host()
        && input.host() != Some(expected_host)
    {
        return false;
    }
    if !route.path_prefix().matches_path(input.path()) {
        return false;
    }
    route.accepts_any_method() || route.methods().contains(input.method())
}
