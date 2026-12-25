//! Composition-layer bridge connecting `taiz-resilience`, `taiz-lb`, `routing`, and `pipeline`.
//!
//! Neither `taiz-lb` nor `taiz-resilience` depends on the other. This module sits inside
//! the `taiz` composition root to wire health/breaker/outlier eligibility filters into
//! `taiz_lb::LoadBalancer`, acquire/release admission permits alongside selection leases,
//! and adapt `RequestDispatcher` for `taiz::pipeline`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use arc_swap::ArcSwap;
use taiz_domain::{
    BackendCandidate, BackendId, RuntimeGeneration, UpstreamCandidates, UpstreamGroupId,
};
use taiz_lb::{
    AlgorithmConfig, AlgorithmRegistry, EligibilityFilter, GenerationPolicy, LoadBalancer,
    LoadBalancerError, SelectionInput, SelectionLease, SelectionOutcome,
};
use taiz_observability::{
    MetricsRecorder, NoopMetricsRecorder, NoopTelemetrySink as ObsNoopSink, TelemetrySink,
};
pub use taiz_resilience::*;

use crate::pipeline::{
    BodyStreamState, DispatchPlan, PipelineError, RequestDescription, RequestDispatcher,
    UpstreamAttemptFailure, UpstreamAttemptOutcome,
};
use crate::routing::{RoutingInput, SnapshotRouter, UpstreamRegistry};
use crate::runtime::RuntimeHandle;

/// Complete validated resilience + LB policy pinned to one [`RuntimeGeneration`].
#[derive(Debug, Clone)]
pub struct ResilienceGenerationConfig {
    /// Target runtime generation.
    pub generation: RuntimeGeneration,
    /// Active health-check thresholds and scheduler bounds.
    pub active_health: ActiveHealthConfig,
    /// Passive health classification rules.
    pub passive_health: PassiveHealthConfig,
    /// Circuit-breaker thresholds, cooldowns, and trial concurrency bounds.
    pub circuit_breaker: CircuitBreakerConfig,
    /// Retry/failover safety rules, backoff, and timeouts.
    pub retry: RetryPolicy,
    /// Bounded retry budget policy.
    pub retry_budget: RetryBudgetConfig,
    /// Cross-generation state transition rule.
    pub generation_state_policy: GenerationStatePolicy,
    /// Per-upstream-group load-balancing policies for this generation.
    pub group_lb_configs: BTreeMap<UpstreamGroupId, AlgorithmConfig>,
}

impl ResilienceGenerationConfig {
    /// Validates all nested health, breaker, retry, timeout, and LB policy settings upfront.
    pub fn validate(&self, registry: &AlgorithmRegistry) -> Result<(), ResilienceError> {
        self.active_health.validate()?;
        self.circuit_breaker.validate()?;
        self.retry.validate()?;
        let _ = GenerationPolicy::try_new(self.generation, registry, self.group_lb_configs.clone())
            .map_err(|err| ResilienceError::InvalidConfiguration {
                reason: Arc::from(err.to_string()),
            })?;
        Ok(())
    }
}

struct GenerationResilienceView {
    generation: RuntimeGeneration,
    retry_engine: RetryDecisionEngine,
    telemetry: Arc<dyn ResilienceTelemetrySink>,
}

/// Composition-root coordinator enforcing generation-pinned policy views,
/// health + circuit + outlier eligibility filtering, race-safe half-open trial admission,
/// passive outcome tracking, and `taiz-lb` failover delegation.
pub struct ResilienceCoordinator {
    health: Arc<HealthRegistry>,
    breakers: Arc<CircuitBreakerRegistry>,
    outliers: Arc<OutlierDetector>,
    lb: Arc<LoadBalancer>,
    registry: AlgorithmRegistry,
    clock: Arc<dyn ResilienceClock>,
    jitter: Arc<dyn JitterSource>,
    telemetry: Arc<dyn ResilienceTelemetrySink>,
    metrics: Arc<dyn MetricsRecorder>,
    active_view: ArcSwap<GenerationResilienceView>,
    views: RwLock<BTreeMap<RuntimeGeneration, Arc<GenerationResilienceView>>>,
}

impl std::fmt::Debug for ResilienceCoordinator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResilienceCoordinator")
            .field("active_generation", &self.active_generation())
            .finish_non_exhaustive()
    }
}

impl ResilienceCoordinator {
    /// Builds a coordinator with default production clock, zero jitter, and no-op telemetry.
    pub fn with_defaults(
        initial: ResilienceGenerationConfig,
    ) -> Result<Arc<Self>, ResilienceError> {
        Self::try_new(
            initial,
            AlgorithmRegistry::with_defaults(),
            Arc::new(MonotonicClock::new()),
            Arc::new(ZeroJitter),
            Arc::new(NoopTelemetrySink),
        )
    }

    /// Validates `initial` configuration and constructs an Arc-wrapped [`ResilienceCoordinator`]
    /// whose health, circuit, and outlier states drive `taiz-lb` candidate eligibility filtering.
    pub fn try_new(
        initial: ResilienceGenerationConfig,
        registry: AlgorithmRegistry,
        clock: Arc<dyn ResilienceClock>,
        jitter: Arc<dyn JitterSource>,
        telemetry: Arc<dyn ResilienceTelemetrySink>,
    ) -> Result<Arc<Self>, ResilienceError> {
        Self::with_observability(
            initial,
            registry,
            clock,
            jitter,
            telemetry,
            Arc::new(NoopMetricsRecorder),
            Arc::new(ObsNoopSink),
        )
    }

    /// Constructs a [`ResilienceCoordinator`] wired to bounded metrics and failure-isolated telemetry.
    #[allow(clippy::too_many_arguments)]
    pub fn with_observability(
        initial: ResilienceGenerationConfig,
        registry: AlgorithmRegistry,
        clock: Arc<dyn ResilienceClock>,
        jitter: Arc<dyn JitterSource>,
        telemetry: Arc<dyn ResilienceTelemetrySink>,
        metrics: Arc<dyn MetricsRecorder>,
        telemetry_sink: Arc<dyn TelemetrySink>,
    ) -> Result<Arc<Self>, ResilienceError> {
        initial.validate(&registry)?;

        let health = Arc::new(HealthRegistry::with_metrics(
            initial.active_health.clone(),
            initial.passive_health.clone(),
            initial.generation_state_policy,
            Arc::clone(&clock),
            Arc::clone(&telemetry),
            Arc::clone(&metrics),
        )?);
        let breakers = Arc::new(CircuitBreakerRegistry::with_metrics(
            initial.circuit_breaker.clone(),
            initial.generation_state_policy,
            Arc::clone(&clock),
            Arc::clone(&telemetry),
            Arc::clone(&metrics),
        )?);
        let outliers = Arc::new(OutlierDetector::with_observability(
            OutlierDetectionConfig {
                enabled: false,
                ..OutlierDetectionConfig::default()
            },
            Arc::clone(&clock),
            Arc::clone(&metrics),
            telemetry_sink,
        )?);

        let initial_view = Arc::new(Self::build_generation_view(
            &initial, &clock, &jitter, &telemetry, &metrics,
        )?);
        let mut view_map = BTreeMap::new();
        view_map.insert(initial.generation, Arc::clone(&initial_view));

        let lb_policy =
            GenerationPolicy::try_new(initial.generation, &registry, initial.group_lb_configs)
                .map_err(|err| ResilienceError::InvalidConfiguration {
                    reason: Arc::from(err.to_string()),
                })?;

        let combined_filter = Arc::new(CombinedResilienceFilter {
            health: Arc::clone(&health),
            breakers: Arc::clone(&breakers),
            outliers: Arc::clone(&outliers),
        });
        let lb = Arc::new(LoadBalancer::with_eligibility_filter(
            lb_policy,
            combined_filter,
        ));

        Ok(Arc::new(Self {
            health,
            breakers,
            outliers,
            lb,
            registry,
            clock,
            jitter,
            telemetry,
            metrics,
            active_view: ArcSwap::from(initial_view),
            views: RwLock::new(view_map),
        }))
    }

    fn build_generation_view(
        cfg: &ResilienceGenerationConfig,
        clock: &Arc<dyn ResilienceClock>,
        jitter: &Arc<dyn JitterSource>,
        telemetry: &Arc<dyn ResilienceTelemetrySink>,
        metrics: &Arc<dyn MetricsRecorder>,
    ) -> Result<GenerationResilienceView, ResilienceError> {
        let budget = Arc::new(RetryBudget::new(cfg.retry_budget, Arc::clone(clock)));
        let retry_engine = RetryDecisionEngine::with_metrics(
            cfg.retry.clone(),
            budget,
            Arc::clone(clock),
            Arc::clone(jitter),
            Arc::clone(metrics),
        )?;
        Ok(GenerationResilienceView {
            generation: cfg.generation,
            retry_engine,
            telemetry: Arc::clone(telemetry),
        })
    }

    /// Returns the currently active [`RuntimeGeneration`].
    #[must_use]
    pub fn active_generation(&self) -> RuntimeGeneration {
        self.active_view.load().generation
    }

    /// Returns a shared handle to the underlying [`HealthRegistry`].
    #[must_use]
    pub const fn health(&self) -> &Arc<HealthRegistry> {
        &self.health
    }

    /// Returns a shared handle to the underlying [`CircuitBreakerRegistry`].
    #[must_use]
    pub const fn breakers(&self) -> &Arc<CircuitBreakerRegistry> {
        &self.breakers
    }

    /// Returns a shared handle to the underlying [`OutlierDetector`].
    #[must_use]
    pub const fn outliers(&self) -> &Arc<OutlierDetector> {
        &self.outliers
    }

    /// Returns a shared handle to the `taiz-lb` [`LoadBalancer`].
    #[must_use]
    pub const fn load_balancer(&self) -> &Arc<LoadBalancer> {
        &self.lb
    }

    /// Returns current monotonic clock timestamp.
    #[must_use]
    pub fn now(&self) -> Duration {
        self.clock.now()
    }

    /// Publishes a newer [`ResilienceGenerationConfig`] while preserving older pinned views
    /// for in-flight requests and pruning removed backend health/breaker/outlier entries.
    pub fn publish_generation(
        &self,
        next: ResilienceGenerationConfig,
        active_backends: &BTreeSet<(UpstreamGroupId, BackendId)>,
    ) -> Result<(), ResilienceError> {
        next.validate(&self.registry)?;
        let next_gen = next.generation;
        let current = self.active_view.load().generation;
        if next_gen <= current {
            return Err(ResilienceError::GenerationMismatch {
                expected: current.next().unwrap_or(current),
                actual: next_gen,
            });
        }

        let next_view = Arc::new(Self::build_generation_view(
            &next,
            &self.clock,
            &self.jitter,
            &self.telemetry,
            &self.metrics,
        )?);
        let next_lb_policy =
            GenerationPolicy::try_new(next_gen, &self.registry, next.group_lb_configs).map_err(
                |err| ResilienceError::InvalidConfiguration {
                    reason: Arc::from(err.to_string()),
                },
            )?;

        {
            let mut map = self
                .views
                .write()
                .map_err(|_| ResilienceError::InternalFailure {
                    reason: Arc::from("resilience views lock poisoned"),
                })?;
            self.lb.publish_policy(next_lb_policy).map_err(|err| {
                ResilienceError::InvalidConfiguration {
                    reason: Arc::from(err.to_string()),
                }
            })?;
            map.insert(next_gen, Arc::clone(&next_view));
            self.active_view.store(next_view);
        }

        let health_removed = self.health.reconcile_backends(next_gen, active_backends)?;
        let breaker_removed = self
            .breakers
            .reconcile_backends(next_gen, active_backends)?;
        let outlier_removed = self
            .outliers
            .reconcile_backends(next_gen, active_backends)?;
        tracing::info!(
            subsystem = "resilience",
            operation = "publish_generation",
            generation = next_gen.value(),
            active_backends = active_backends.len(),
            health_removed,
            breaker_removed,
            outlier_removed,
            "published coordinated resilience generation"
        );
        Ok(())
    }

    /// Retires a non-active generation once in-flight requests pinned to it have completed.
    pub fn retire_generation(
        &self,
        generation: RuntimeGeneration,
    ) -> Result<bool, ResilienceError> {
        let active = self.active_view.load().generation;
        if active == generation {
            return Err(ResilienceError::GenerationMismatch {
                expected: active,
                actual: generation,
            });
        }
        let mut map = self
            .views
            .write()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("resilience views lock poisoned"),
            })?;
        let removed_view = map.remove(&generation).is_some();
        if let Err(err) = self.lb.retire_generation(generation) {
            tracing::warn!(
                subsystem = "resilience",
                operation = "retire_generation",
                generation = generation.value(),
                error_code = %err.code(),
                "failed to retire load-balancer policy generation"
            );
        }
        Ok(removed_view)
    }

    /// Selects an eligible candidate via `taiz-lb` while enforcing race-safe half-open trial
    /// admission and optional failover backend exclusion.
    pub fn select_and_admit(
        &self,
        candidates: &UpstreamCandidates,
        excluded_backends: &[BackendId],
    ) -> Result<(SelectionOutcome, AdmissionPermit), ResilienceError> {
        let generation = candidates.generation();
        let group_id = candidates.group_id();

        if excluded_backends.is_empty() {
            return self.try_admit_via_lb(candidates);
        }

        let mut excluded_set: BTreeSet<BackendId> = excluded_backends.iter().cloned().collect();
        let total = candidates.len();

        for _ in 0..=total {
            let picked = self
                .select_with_lb_filter(candidates, &excluded_set)
                .map_err(|err| map_lb_err_to_resilience(group_id, err))?;

            match self
                .breakers
                .try_acquire_permit(group_id, picked.backend_id(), generation)
            {
                Ok(permit) => return Ok((picked, permit)),
                Err(ResilienceError::CircuitOpen { .. }) => {
                    excluded_set.insert(picked.backend_id().clone());
                    continue;
                }
                Err(other) => return Err(other),
            }
        }

        Err(ResilienceError::NoEligibleBackends {
            group_id: group_id.clone(),
        })
    }

    /// Selects an eligible candidate acquiring BOTH an RAII [`SelectionLease`] (active-request
    /// reservation accounting) and an RAII [`AdmissionLease`] (half-open circuit trial release).
    pub fn select_lease_and_admit(
        &self,
        candidates: &UpstreamCandidates,
        excluded_backends: &[BackendId],
    ) -> Result<(SelectionLease, AdmissionLease), ResilienceError> {
        let generation = candidates.generation();
        let group_id = candidates.group_id();
        let mut excluded_set: BTreeSet<BackendId> = excluded_backends.iter().cloned().collect();

        for _ in 0..=candidates.len() {
            let filter = ExclusionResilienceFilter {
                excluded: excluded_set.clone(),
                health: Arc::clone(&self.health),
                breakers: Arc::clone(&self.breakers),
                outliers: Arc::clone(&self.outliers),
            };
            let lease = self
                .lb
                .acquire_lease_with_filter(&SelectionInput::new(candidates), &filter)
                .map_err(|err| map_lb_err_to_resilience(group_id, err))?;

            match self
                .breakers
                .try_acquire_lease(group_id, lease.backend_id(), generation)
            {
                Ok(admission) => return Ok((lease, admission)),
                Err(ResilienceError::CircuitOpen { .. }) => {
                    excluded_set.insert(lease.backend_id().clone());
                    // Dropping `lease` immediately releases its reservation with `NotExecuted`.
                    drop(lease);
                    continue;
                }
                Err(other) => return Err(other),
            }
        }

        Err(ResilienceError::NoEligibleBackends {
            group_id: group_id.clone(),
        })
    }

    fn try_admit_via_lb(
        &self,
        candidates: &UpstreamCandidates,
    ) -> Result<(SelectionOutcome, AdmissionPermit), ResilienceError> {
        let generation = candidates.generation();
        let group_id = candidates.group_id();
        let mut raced_out = BTreeSet::new();

        for _ in 0..=candidates.len() {
            let outcome = if raced_out.is_empty() {
                self.lb
                    .select(&SelectionInput::new(candidates))
                    .map_err(|err| map_lb_err_to_resilience(group_id, err))?
            } else {
                self.select_with_lb_filter(candidates, &raced_out)
                    .map_err(|err| map_lb_err_to_resilience(group_id, err))?
            };

            match self
                .breakers
                .try_acquire_permit(group_id, outcome.backend_id(), generation)
            {
                Ok(permit) => return Ok((outcome, permit)),
                Err(ResilienceError::CircuitOpen { .. }) => {
                    raced_out.insert(outcome.backend_id().clone());
                    continue;
                }
                Err(other) => return Err(other),
            }
        }

        Err(ResilienceError::NoEligibleBackends {
            group_id: group_id.clone(),
        })
    }

    fn select_with_lb_filter(
        &self,
        candidates: &UpstreamCandidates,
        excluded: &BTreeSet<BackendId>,
    ) -> Result<SelectionOutcome, LoadBalancerError> {
        let filter = ExclusionResilienceFilter {
            excluded: excluded.clone(),
            health: Arc::clone(&self.health),
            breakers: Arc::clone(&self.breakers),
            outliers: Arc::clone(&self.outliers),
        };
        self.lb
            .select_with_filter(&SelectionInput::new(candidates), &filter)
    }

    /// Evaluates retry eligibility for `generation` and records telemetry safely.
    pub fn evaluate_retry(
        &self,
        generation: RuntimeGeneration,
        input: &RetryEvaluationInput<'_>,
    ) -> Result<RetryDecision, ResilienceError> {
        let view = self.view_for_generation(generation)?;
        let decision = view.retry_engine.evaluate(input)?;
        let approved = matches!(decision, RetryDecision::Approve { .. });
        let _ = view
            .telemetry
            .record_event(&ResilienceEvent::RetryEvaluated {
                group_id: input.group_id.clone(),
                attempt: input.attempts_made,
                approved,
            });
        Ok(decision)
    }

    /// Records an observed passive upstream outcome into both `HealthRegistry` and `CircuitBreakerRegistry`.
    pub fn record_attempt_outcome(
        &self,
        permit: &AdmissionPermit,
        outcome: PassiveOutcome,
    ) -> Result<(), ResilienceError> {
        let _ = self.health.record_passive_outcome(
            &permit.group_id,
            &permit.backend_id,
            permit.generation,
            outcome,
        )?;
        match self.breakers.record_outcome(permit, outcome) {
            Ok(_) | Err(ResilienceError::StaleEpoch { .. }) => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// Returns the timeout policy bound to `generation`.
    pub fn timeouts_for_generation(
        &self,
        generation: RuntimeGeneration,
    ) -> Result<TimeoutPolicy, ResilienceError> {
        let view = self.view_for_generation(generation)?;
        Ok(view.retry_engine.policy().timeouts)
    }

    fn view_for_generation(
        &self,
        generation: RuntimeGeneration,
    ) -> Result<Arc<GenerationResilienceView>, ResilienceError> {
        let active = self.active_view.load_full();
        if active.generation == generation {
            return Ok(active);
        }
        let guard = self
            .views
            .read()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("resilience views lock poisoned"),
            })?;
        guard
            .get(&generation)
            .cloned()
            .ok_or(ResilienceError::GenerationMismatch {
                expected: active.generation,
                actual: generation,
            })
    }
}

struct CombinedResilienceFilter {
    health: Arc<HealthRegistry>,
    breakers: Arc<CircuitBreakerRegistry>,
    outliers: Arc<OutlierDetector>,
}

impl EligibilityFilter for CombinedResilienceFilter {
    fn eligible_indices(
        &self,
        group_id: &UpstreamGroupId,
        generation: RuntimeGeneration,
        candidates: &[BackendCandidate],
    ) -> Result<Vec<usize>, LoadBalancerError> {
        let mut eligible = Vec::with_capacity(candidates.len());
        for (idx, candidate) in candidates.iter().enumerate() {
            let h_ok = self
                .health
                .is_eligible(group_id, candidate.id(), generation)
                .map_err(map_resilience_err_to_lb)?;
            if !h_ok {
                continue;
            }
            let b_ok = self
                .breakers
                .is_eligible_for_routing(group_id, candidate.id(), generation)
                .map_err(map_resilience_err_to_lb)?;
            if !b_ok {
                continue;
            }
            let o_ok = self
                .outliers
                .is_eligible(group_id, candidate.id(), generation)
                .map_err(map_resilience_err_to_lb)?;
            if o_ok {
                eligible.push(idx);
            }
        }
        Ok(eligible)
    }
}

struct ExclusionResilienceFilter {
    excluded: BTreeSet<BackendId>,
    health: Arc<HealthRegistry>,
    breakers: Arc<CircuitBreakerRegistry>,
    outliers: Arc<OutlierDetector>,
}

impl EligibilityFilter for ExclusionResilienceFilter {
    fn eligible_indices(
        &self,
        group_id: &UpstreamGroupId,
        generation: RuntimeGeneration,
        candidates: &[BackendCandidate],
    ) -> Result<Vec<usize>, LoadBalancerError> {
        let mut eligible = Vec::with_capacity(candidates.len());
        for (idx, candidate) in candidates.iter().enumerate() {
            if self.excluded.contains(candidate.id()) {
                continue;
            }
            let h_ok = self
                .health
                .is_eligible(group_id, candidate.id(), generation)
                .map_err(map_resilience_err_to_lb)?;
            if !h_ok {
                continue;
            }
            let b_ok = self
                .breakers
                .is_eligible_for_routing(group_id, candidate.id(), generation)
                .map_err(map_resilience_err_to_lb)?;
            if !b_ok {
                continue;
            }
            let o_ok = self
                .outliers
                .is_eligible(group_id, candidate.id(), generation)
                .map_err(map_resilience_err_to_lb)?;
            if o_ok {
                eligible.push(idx);
            }
        }
        Ok(eligible)
    }
}

/// Bridges `pipeline::RequestDispatcher` -> `routing::SnapshotRouter` -> [`ResilienceCoordinator`] -> `taiz-lb`.
#[derive(Debug, Clone)]
pub struct ResilientDispatcher {
    router: SnapshotRouter,
    coordinator: Arc<ResilienceCoordinator>,
    preserve_host: bool,
}

impl ResilientDispatcher {
    /// Creates a resilient dispatcher backed by `coordinator`.
    #[must_use]
    pub fn new(coordinator: Arc<ResilienceCoordinator>) -> Self {
        Self {
            router: SnapshotRouter::new(),
            coordinator,
            preserve_host: true,
        }
    }

    /// Configures whether the downstream `Host` header is preserved upstream.
    #[must_use]
    pub const fn with_preserve_host(mut self, preserve: bool) -> Self {
        self.preserve_host = preserve;
        self
    }

    /// Returns a handle to the underlying [`ResilienceCoordinator`].
    #[must_use]
    pub const fn coordinator(&self) -> &Arc<ResilienceCoordinator> {
        &self.coordinator
    }
}

impl RequestDispatcher for ResilientDispatcher {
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
        let started_at = self.coordinator.now();
        let (selected, permit) = self
            .coordinator
            .select_and_admit(&candidates, &[])
            .map_err(|err| PipelineError::NoDispatchPlan {
                reason: Arc::from(err.to_string()),
            })?;

        let timeouts = self
            .coordinator
            .timeouts_for_generation(runtime.generation())
            .map_err(|err| PipelineError::InternalAdapterFailure {
                reason: Arc::from(err.to_string()),
            })?;

        Ok(DispatchPlan::new(selected.candidate().endpoint().clone())
            .with_preserve_host(self.preserve_host)
            .with_domain_ids(
                Some(decision.route_id().clone()),
                Some(decision.upstream_group_id().clone()),
                Some(selected.backend_id().clone()),
            )
            .with_resilience_timing(
                Some(timeouts.connect_timeout),
                Some(timeouts.per_try_timeout),
                None,
            )
            .with_attempt_metadata(
                1,
                Some(started_at),
                Some(permit.epoch),
                permit.is_half_open_trial,
            ))
    }

    fn on_attempt_complete(
        &self,
        _request: &RequestDescription,
        runtime: &RuntimeHandle,
        plan: &DispatchPlan,
        outcome: UpstreamAttemptOutcome,
    ) {
        let (Some(group_id), Some(backend_id)) = (plan.upstream_group_id(), plan.backend_id())
        else {
            return;
        };
        let permit = AdmissionPermit {
            group_id: group_id.clone(),
            backend_id: backend_id.clone(),
            generation: runtime.generation(),
            epoch: plan.breaker_epoch().unwrap_or(1),
            is_half_open_trial: plan.is_half_open_trial(),
        };
        let passive = match outcome {
            UpstreamAttemptOutcome::ResponseHeaders { status } => {
                PassiveOutcome::ResponseStatus(status)
            }
            UpstreamAttemptOutcome::Failed { failure, .. } => match failure {
                UpstreamAttemptFailure::ConnectFailed => PassiveOutcome::ConnectFailed,
                UpstreamAttemptFailure::Timeout => PassiveOutcome::UpstreamTimeout,
                UpstreamAttemptFailure::ProtocolFailed => PassiveOutcome::UpstreamProtocolFailure,
                UpstreamAttemptFailure::DownstreamDisconnected => PassiveOutcome::ClientCancelled,
            },
        };
        if let Err(err) = self.coordinator.record_attempt_outcome(&permit, passive) {
            tracing::debug!(
                subsystem = "resilience",
                operation = "on_attempt_complete",
                group_id = %permit.group_id,
                backend_id = %permit.backend_id,
                error_code = %err.code(),
                "attempt outcome not recorded"
            );
        }
    }

    fn plan_retry(
        &self,
        request: &RequestDescription,
        runtime: &RuntimeHandle,
        previous_plan: &DispatchPlan,
        failure: UpstreamAttemptFailure,
        response_committed: bool,
        attempted_backends: &[BackendId],
    ) -> Result<Option<DispatchPlan>, PipelineError> {
        let Some(group_id) = previous_plan.upstream_group_id() else {
            return Ok(None);
        };
        let started_at = previous_plan
            .request_started_at()
            .unwrap_or_else(|| self.coordinator.now());

        let body = match request.body_state() {
            BodyStreamState::Empty => BodyReplayability::Empty,
            _ => BodyReplayability::NonReplayableStream,
        };
        let retry_failure = match failure {
            UpstreamAttemptFailure::ConnectFailed => RetryFailureKind::ConnectFailed,
            UpstreamAttemptFailure::Timeout => RetryFailureKind::UpstreamTimeout,
            UpstreamAttemptFailure::ProtocolFailed => RetryFailureKind::UpstreamProtocolFailure,
            UpstreamAttemptFailure::DownstreamDisconnected => RetryFailureKind::DownstreamCancelled,
        };

        let eval = RetryEvaluationInput {
            request: RetryRequestInfo {
                method: request.method().clone(),
                body,
            },
            response_committed,
            attempts_made: previous_plan.attempt(),
            request_started_at: started_at,
            failure: retry_failure,
            group_id,
            last_backend_id: previous_plan.backend_id(),
        };

        let decision = self
            .coordinator
            .evaluate_retry(runtime.generation(), &eval)
            .map_err(|err| PipelineError::InternalAdapterFailure {
                reason: Arc::from(err.to_string()),
            })?;

        let RetryDecision::Approve {
            next_attempt,
            delay,
            remaining_deadline,
        } = decision
        else {
            return Ok(None);
        };

        let candidates = self
            .router
            .resolve_group(group_id, runtime)
            .map_err(PipelineError::from)?;
        let exclude_list = match self.coordinator.view_for_generation(runtime.generation()) {
            Ok(view) if view.retry_engine.policy().exclude_attempted_backends => attempted_backends,
            _ => &[],
        };

        let Ok((selected, permit)) = self.coordinator.select_and_admit(&candidates, exclude_list)
        else {
            return Ok(None);
        };

        let timeouts = self
            .coordinator
            .timeouts_for_generation(runtime.generation())
            .map_err(|err| PipelineError::InternalAdapterFailure {
                reason: Arc::from(err.to_string()),
            })?;
        let per_try = timeouts.per_try_timeout.min(remaining_deadline);
        let connect = timeouts.connect_timeout.min(remaining_deadline);

        Ok(Some(
            DispatchPlan::new(selected.candidate().endpoint().clone())
                .with_preserve_host(previous_plan.preserve_host())
                .with_domain_ids(
                    previous_plan.route_id().cloned(),
                    Some(group_id.clone()),
                    Some(selected.backend_id().clone()),
                )
                .with_resilience_timing(
                    Some(connect),
                    Some(per_try),
                    (!delay.is_zero()).then_some(delay),
                )
                .with_attempt_metadata(
                    next_attempt,
                    Some(started_at),
                    Some(permit.epoch),
                    permit.is_half_open_trial,
                ),
        ))
    }
}

fn map_lb_err_to_resilience(group_id: &UpstreamGroupId, err: LoadBalancerError) -> ResilienceError {
    match err {
        LoadBalancerError::EmptyCandidates { .. }
        | LoadBalancerError::NoEligibleCandidates { .. } => ResilienceError::NoEligibleBackends {
            group_id: group_id.clone(),
        },
        other => ResilienceError::InternalFailure {
            reason: Arc::from(other.to_string()),
        },
    }
}

fn map_resilience_err_to_lb(err: ResilienceError) -> LoadBalancerError {
    let reason = Arc::from(err.to_string());
    LoadBalancerError::InternalFailure {
        reason,
        source: Some(taiz_observability::SharedErrorSource::new(err)),
    }
}
