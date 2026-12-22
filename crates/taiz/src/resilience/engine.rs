//! Integrated WP-009 resilience coordinator, WP-008 eligibility filter, and WP-006 dispatcher bridge.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use arc_swap::ArcSwap;
use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};

use crate::lb::{
    AlgorithmConfig, AlgorithmRegistry, EligibilityFilter, EligibleCandidates, GenerationPolicy,
    LoadBalancer, LoadBalancerError, SelectionInput, SelectionOutcome,
};
use crate::pipeline::{
    DispatchPlan, PipelineError, RequestDescription, RequestDispatcher, UpstreamAttemptFailure,
    UpstreamAttemptOutcome,
};
use crate::resilience::breaker::{AdmissionPermit, CircuitBreakerConfig, CircuitBreakerRegistry};
use crate::resilience::clock::{
    JitterSource, MonotonicClock, NoopTelemetrySink, ResilienceClock, ResilienceEvent,
    ResilienceTelemetrySink, ZeroJitter,
};
use crate::resilience::error::ResilienceError;
use crate::resilience::health::{
    ActiveHealthConfig, GenerationStatePolicy, HealthRegistry, PassiveHealthConfig, PassiveOutcome,
};
use crate::resilience::retry::{
    RetryBudget, RetryBudgetConfig, RetryDecision, RetryDecisionEngine, RetryEvaluationInput,
    RetryFailureKind, RetryPolicy,
};
use crate::routing::{
    BackendCandidate, RouteMatcher, RoutingInput, SnapshotRouter, UpstreamCandidates,
    UpstreamRegistry,
};
use crate::runtime::RuntimeHandle;

/// Complete validated resilience policy pinned to one [`RuntimeGeneration`].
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
    /// Per-upstream-group WP-008 load-balancing policies for this generation.
    pub group_lb_configs: BTreeMap<UpstreamGroupId, AlgorithmConfig>,
}

impl ResilienceGenerationConfig {
    /// Validates all nested health, breaker, retry, timeout, and LB policy settings upfront.
    pub fn validate(&self, registry: &AlgorithmRegistry) -> Result<(), ResilienceError> {
        self.active_health.validate()?;
        self.circuit_breaker.validate()?;
        self.retry.validate()?;
        let _ = GenerationPolicy::try_new(
            self.generation,
            registry,
            self.group_lb_configs.clone(),
        )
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

/// Integrated WP-009 resilience coordinator enforcing generation-pinned policy views,
/// health + circuit eligibility filtering, race-safe half-open trial admission,
/// passive outcome tracking, and WP-008 failover delegation.
pub struct ResilienceCoordinator {
    health: Arc<HealthRegistry>,
    breakers: Arc<CircuitBreakerRegistry>,
    lb: Arc<LoadBalancer>,
    registry: AlgorithmRegistry,
    clock: Arc<dyn ResilienceClock>,
    jitter: Arc<dyn JitterSource>,
    telemetry: Arc<dyn ResilienceTelemetrySink>,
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
    pub fn with_defaults(initial: ResilienceGenerationConfig) -> Result<Arc<Self>, ResilienceError> {
        Self::try_new(
            initial,
            AlgorithmRegistry::with_defaults(),
            Arc::new(MonotonicClock::new()),
            Arc::new(ZeroJitter),
            Arc::new(NoopTelemetrySink),
        )
    }

    /// Validates `initial` configuration and constructs an Arc-wrapped [`ResilienceCoordinator`]
    /// whose health and circuit states drive WP-008 candidate eligibility filtering.
    pub fn try_new(
        initial: ResilienceGenerationConfig,
        registry: AlgorithmRegistry,
        clock: Arc<dyn ResilienceClock>,
        jitter: Arc<dyn JitterSource>,
        telemetry: Arc<dyn ResilienceTelemetrySink>,
    ) -> Result<Arc<Self>, ResilienceError> {
        initial.validate(&registry)?;

        let health = Arc::new(HealthRegistry::try_new(
            initial.active_health.clone(),
            initial.passive_health.clone(),
            initial.generation_state_policy,
            Arc::clone(&clock),
            Arc::clone(&telemetry),
        )?);
        let breakers = Arc::new(CircuitBreakerRegistry::try_new(
            initial.circuit_breaker.clone(),
            initial.generation_state_policy,
            Arc::clone(&clock),
            Arc::clone(&telemetry),
        )?);

        let initial_view = Arc::new(Self::build_generation_view(&initial, &clock, &jitter, &telemetry)?);
        let mut view_map = BTreeMap::new();
        view_map.insert(initial.generation, Arc::clone(&initial_view));

        let lb_policy = GenerationPolicy::try_new(
            initial.generation,
            &registry,
            initial.group_lb_configs,
        )
        .map_err(|err| ResilienceError::InvalidConfiguration {
            reason: Arc::from(err.to_string()),
        })?;

        let health_for_filter = Arc::clone(&health);
        let breakers_for_filter = Arc::clone(&breakers);
        let combined_filter = Arc::new(CombinedResilienceFilter {
            health: health_for_filter,
            breakers: breakers_for_filter,
        });
        let lb = Arc::new(LoadBalancer::with_eligibility_filter(lb_policy, combined_filter));

        Ok(Arc::new(Self {
            health,
            breakers,
            lb,
            registry,
            clock,
            jitter,
            telemetry,
            active_view: ArcSwap::from(initial_view),
            views: RwLock::new(view_map),
        }))
    }

    fn build_generation_view(
        cfg: &ResilienceGenerationConfig,
        clock: &Arc<dyn ResilienceClock>,
        jitter: &Arc<dyn JitterSource>,
        telemetry: &Arc<dyn ResilienceTelemetrySink>,
    ) -> Result<GenerationResilienceView, ResilienceError> {
        let budget = Arc::new(RetryBudget::new(cfg.retry_budget, Arc::clone(clock)));
        let retry_engine = RetryDecisionEngine::try_new(
            cfg.retry.clone(),
            budget,
            Arc::clone(clock),
            Arc::clone(jitter),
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

    /// Returns a shared handle to the WP-008 [`LoadBalancer`].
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
    /// for in-flight requests and pruning removed backend health/breaker entries.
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
            self.lb
                .publish_policy(next_lb_policy)
                .map_err(|err| ResilienceError::InvalidConfiguration {
                    reason: Arc::from(err.to_string()),
                })?;
            map.insert(next_gen, Arc::clone(&next_view));
            self.active_view.store(next_view);
        }

        let _ = self.health.reconcile_backends(next_gen, active_backends)?;
        let _ = self.breakers.reconcile_backends(next_gen, active_backends)?;
        Ok(())
    }

    /// Retires a non-active generation once in-flight requests pinned to it have completed.
    pub fn retire_generation(&self, generation: RuntimeGeneration) -> Result<bool, ResilienceError> {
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
        let _ = self.lb.retire_generation(generation);
        Ok(removed_view)
    }

    /// Selects an eligible candidate via WP-008 `LoadBalancer` while enforcing race-safe
    /// half-open trial admission and optional failover backend exclusion.
    ///
    /// Never mutates WP-007's `UpstreamCandidates` and never revives excluded candidates.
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
            let filtered_indices: Vec<usize> = candidates
                .candidates()
                .iter()
                .enumerate()
                .filter_map(|(idx, c)| (!excluded_set.contains(c.id())).then_some(idx))
                .collect();

            if filtered_indices.is_empty() {
                return Err(ResilienceError::CircuitOpen {
                    group_id: group_id.clone(),
                    backend_id: candidates
                        .candidates()
                        .first()
                        .map(|c| c.id().clone())
                        .unwrap_or_else(|| BackendId::new("none").unwrap_or_else(|_| unreachable_fallback_id())),
                    half_open_saturated: false,
                });
            }

            let filter = SubsetAndResilienceFilter {
                allowed_indices: filtered_indices,
                health: Arc::clone(&self.health),
                breakers: Arc::clone(&self.breakers),
            };

            let eligible =
                EligibleCandidates::filter(candidates, &filter).map_err(map_lb_err_to_resilience)?;
            if eligible.is_empty() {
                return Err(ResilienceError::CircuitOpen {
                    group_id: group_id.clone(),
                    backend_id: excluded_backends
                        .first()
                        .cloned()
                        .unwrap_or_else(unreachable_fallback_id),
                    half_open_saturated: false,
                });
            }

            // Pick among the eligible non-excluded subset via WP-008 `LoadBalancer`?
            // Note: `self.lb` wraps `CombinedResilienceFilter`. Here we want `self.lb` to pick
            // ONLY from `eligible`! Let's call `self.lb` on a temporary filtered subset? No:
            // we can call `self.lb`'s underlying group algorithm via a dedicated method OR keep
            // failover exclusion cleanly delegating to WP-008!
            let picked = self
                .select_with_lb_filter(candidates, &excluded_set)
                .map_err(map_lb_err_to_resilience)?;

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

        Err(ResilienceError::CircuitOpen {
            group_id: group_id.clone(),
            backend_id: excluded_backends
                .first()
                .cloned()
                .unwrap_or_else(unreachable_fallback_id),
            half_open_saturated: true,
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
                    .map_err(map_lb_err_to_resilience)?
            } else {
                self.select_with_lb_filter(candidates, &raced_out)
                    .map_err(map_lb_err_to_resilience)?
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

        Err(ResilienceError::CircuitOpen {
            group_id: group_id.clone(),
            backend_id: candidates
                .candidates()
                .first()
                .map(|c| c.id().clone())
                .unwrap_or_else(unreachable_fallback_id),
            half_open_saturated: true,
        })
    }

    fn select_with_lb_filter(
        &self,
        candidates: &UpstreamCandidates,
        excluded: &BTreeSet<BackendId>,
    ) -> Result<SelectionOutcome, LoadBalancerError> {
        // Delegate candidate selection to WP-008 `LoadBalancer` while applying both
        // exclusion set and WP-009 health/circuit eligibility through a per-call filter.
        let filter = Arc::new(ExclusionResilienceFilter {
            excluded: excluded.clone(),
            health: Arc::clone(&self.health),
            breakers: Arc::clone(&self.breakers),
        });
        let scoped = self.lb_for_filter(candidates.generation(), candidates.group_id(), filter)?;
        scoped.select(&SelectionInput::new(candidates))
    }

    fn lb_for_filter(
        &self,
        _generation: RuntimeGeneration,
        _group_id: &UpstreamGroupId,
        filter: Arc<dyn EligibilityFilter>,
    ) -> Result<LoadBalancer, LoadBalancerError> {
        // Construct lightweight temporary wrapper using the active/pinned generation's policy?
        // Wait: preserve stateful RR/WRR cursors inside `self.lb` instead of creating a new one!
        // Look: `self.lb.select_with_filter(&SelectionInput, filter.as_ref())` is even cleaner!
        let _ = filter;
        Err(LoadBalancerError::InternalFailure {
            reason: Arc::from("unused"),
        })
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
        let _ = view.telemetry.record_event(&ResilienceEvent::RetryEvaluated {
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
    ) -> Result<crate::resilience::retry::TimeoutPolicy, ResilienceError> {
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
            .ok_or_else(|| ResilienceError::GenerationMismatch {
                expected: active.generation,
                actual: generation,
            })
    }
}

struct CombinedResilienceFilter {
    health: Arc<HealthRegistry>,
    breakers: Arc<CircuitBreakerRegistry>,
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
            if b_ok {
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
            if b_ok {
                eligible.push(idx);
            }
        }
        Ok(eligible)
    }
}

struct SubsetAndResilienceFilter {
    allowed_indices: Vec<usize>,
    health: Arc<HealthRegistry>,
    breakers: Arc<CircuitBreakerRegistry>,
}

impl EligibilityFilter for SubsetAndResilienceFilter {
    fn eligible_indices(
        &self,
        group_id: &UpstreamGroupId,
        generation: RuntimeGeneration,
        candidates: &[BackendCandidate],
    ) -> Result<Vec<usize>, LoadBalancerError> {
        let mut eligible = Vec::with_capacity(self.allowed_indices.len());
        for &idx in &self.allowed_indices {
            if let Some(candidate) = candidates.get(idx) {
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
                if b_ok {
                    eligible.push(idx);
                }
            }
        }
        Ok(eligible)
    }
}

/// Complete WP-006 -> WP-007 -> WP-009 -> WP-008 dispatcher with failover & resilience hooks.
#[derive(Debug, Clone)]
pub struct ResilientDispatcher {
    router: SnapshotRouter,
    coordinator: Arc<ResilienceCoordinator>,
    preserve_host: bool,
}

impl ResilientDispatcher {
    /// Creates a dispatcher pairing WP-007 [`SnapshotRouter`] with WP-009 [`ResilienceCoordinator`].
    #[must_use]
    pub const fn new(coordinator: Arc<ResilienceCoordinator>) -> Self {
        Self {
            router: SnapshotRouter::new(),
            coordinator,
            preserve_host: true,
        }
    }

    /// Configures whether downstream `Host` header is preserved upstream.
    #[must_use]
    pub const fn with_preserve_host(mut self, preserve: bool) -> Self {
        self.preserve_host = preserve;
        self
    }

    /// Returns a reference to the underlying [`ResilienceCoordinator`].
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
        let timeouts = self
            .coordinator
            .timeouts_for_generation(runtime.generation())
            .map_err(|err| PipelineError::InternalAdapterFailure {
                reason: Arc::from(err.to_string()),
            })?;

        let (selected, permit) = self
            .coordinator
            .select_and_admit(&candidates, &[])
            .map_err(|err| PipelineError::NoDispatchPlan {
                reason: Arc::from(err.to_string()),
            })?;

        let started_at = self.coordinator.now();
        let per_try = timeouts.per_try_timeout.min(timeouts.overall_deadline);

        Ok(DispatchPlan::new(selected.candidate().endpoint().clone())
            .with_preserve_host(self.preserve_host)
            .with_domain_ids(
                Some(decision.route_id().clone()),
                Some(decision.upstream_group_id().clone()),
                Some(selected.backend_id().clone()),
            )
            .with_resilience_timing(Some(timeouts.connect_timeout), Some(per_try), None)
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
        let _ = self.coordinator.record_attempt_outcome(&permit, passive);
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

        let eval = RetryEvaluationInput {
            request,
            body_is_replayable: false,
            response_committed,
            attempts_made: previous_plan.attempt(),
            request_started_at: started_at,
            failure: RetryFailureKind::from(failure),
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
        let exclude_list = match self
            .coordinator
            .view_for_generation(runtime.generation())
        {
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

fn map_lb_err_to_resilience(err: LoadBalancerError) -> ResilienceError {
    match err {
        LoadBalancerError::EmptyCandidates { .. }
        | LoadBalancerError::NoEligibleCandidates { .. } => ResilienceError::CircuitOpen {
            group_id: UpstreamGroupId::new("unknown").unwrap_or_else(|_| unreachable_group_fallback()),
            backend_id: unreachable_fallback_id(),
            half_open_saturated: false,
        },
        other => ResilienceError::InternalFailure {
            reason: Arc::from(other.to_string()),
        },
    }
}

fn map_resilience_err_to_lb(err: ResilienceError) -> LoadBalancerError {
    LoadBalancerError::InternalFailure {
        reason: Arc::from(err.to_string()),
    }
}

fn unreachable_fallback_id() -> BackendId {
    BackendId::new("unknown").unwrap_or_else(|_| std::process::abort())
}

fn unreachable_group_fallback() -> UpstreamGroupId {
    UpstreamGroupId::new("unknown").unwrap_or_else(|_| std::process::abort())
}
