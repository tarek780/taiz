//! Pure, load-balancer-independent resilience policy engine (`WP-009`).
//!
//! Coordinates [`HealthRegistry`], [`CircuitBreakerRegistry`], [`OutlierDetector`],
//! [`BulkheadRegistry`], [`LoadShedder`], [`RateLimitGate`], [`RetryDecisionEngine`],
//! and [`FallbackRouter`] strictly over `taiz-domain` contracts without depending on
//! `taiz-lb` or transport crates.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use arc_swap::ArcSwap;
use taiz_domain::{
    BackendCandidate, BackendId, RuntimeGeneration, UpstreamCandidates, UpstreamGroupId,
};
use taiz_observability::{
    MetricsRecorder, NoopMetricsRecorder, NoopTelemetrySink, RejectionLabel, TelemetrySink, TraceId,
};

use crate::breaker::{AdmissionLease, CircuitBreakerConfig, CircuitBreakerRegistry};
use crate::bulkhead::{BulkheadConfig, BulkheadPermit, BulkheadRegistry, BulkheadScope};
use crate::clock::{
    JitterSource, MonotonicClock, ResilienceClock, ResilienceTelemetrySink, ZeroJitter,
};
use crate::error::ResilienceError;
use crate::fallback::{FallbackPolicy, FallbackProvider, FallbackRouter};
use crate::health::{
    ActiveHealthConfig, GenerationStatePolicy, HealthRegistry, PassiveHealthConfig, PassiveOutcome,
};
use crate::hedge::HedgedRequestPolicy;
use crate::load_shedding::{LoadMetricsSnapshot, LoadShedder, LoadSheddingConfig, RequestPriority};
use crate::outlier::{OutlierDetectionConfig, OutlierDetector, OutlierObservation};
use crate::rate_limit::{NoopRateLimitGate, RateLimitContext, RateLimitDecision, RateLimitGate};
use crate::retry::{
    RetryBudget, RetryBudgetConfig, RetryDecision, RetryDecisionEngine, RetryEvaluationInput,
    RetryPolicy,
};

/// Generation-pinned resilience policy bundle (independent of LB crate types).
#[derive(Debug, Clone)]
pub struct ResiliencePolicyConfig {
    /// Target runtime generation.
    pub generation: RuntimeGeneration,
    /// Active health-check thresholds and bounded probe scheduler config.
    pub active_health: ActiveHealthConfig,
    /// Passive health classification rules.
    pub passive_health: PassiveHealthConfig,
    /// Circuit-breaker thresholds, cooldowns, and half-open trial limits.
    pub circuit_breaker: CircuitBreakerConfig,
    /// Statistical outlier detection configuration.
    pub outlier_detection: OutlierDetectionConfig,
    /// Retry/failover safety rules, backoff, and timeouts.
    pub retry: RetryPolicy,
    /// Bounded retry budget policy.
    pub retry_budget: RetryBudgetConfig,
    /// Bulkhead and concurrency limit config.
    pub bulkhead: BulkheadConfig,
    /// Load shedding configuration.
    pub load_shedding: LoadSheddingConfig,
    /// Degraded fallback policy.
    pub fallback: FallbackPolicy,
    /// Extensible hedged-request safety policy (deferred runtime execution).
    pub hedge: HedgedRequestPolicy,
    /// Cross-generation state retention policy.
    pub generation_state_policy: GenerationStatePolicy,
}

impl ResiliencePolicyConfig {
    /// Builds a validated default policy pinned to `generation`.
    #[must_use]
    pub fn for_generation(generation: RuntimeGeneration) -> Self {
        Self {
            generation,
            active_health: ActiveHealthConfig::default(),
            passive_health: PassiveHealthConfig::default(),
            circuit_breaker: CircuitBreakerConfig::default(),
            outlier_detection: OutlierDetectionConfig::default(),
            retry: RetryPolicy::default(),
            retry_budget: RetryBudgetConfig::default(),
            bulkhead: BulkheadConfig::default(),
            load_shedding: LoadSheddingConfig::default(),
            fallback: FallbackPolicy::default(),
            hedge: HedgedRequestPolicy::default(),
            generation_state_policy: GenerationStatePolicy::RetainCompatibleBumpEpoch,
        }
    }

    /// Validates all nested policy invariants upfront.
    pub fn validate(&self) -> Result<(), ResilienceError> {
        self.active_health.validate()?;
        self.circuit_breaker.validate()?;
        self.outlier_detection.validate()?;
        self.retry.validate()?;
        self.load_shedding.validate()?;
        self.hedge.validate_with_retry(&self.retry)?;
        Ok(())
    }
}

struct GenerationView {
    generation: RuntimeGeneration,
    retry_engine: RetryDecisionEngine,
    load_shedder: Arc<LoadShedder>,
    bulkheads: Arc<BulkheadRegistry>,
    fallback: Arc<FallbackRouter>,
}

/// Pure resilience engine combining health, breakers, outliers, bulkheads, load shedding,
/// rate-limit integration, retries, and fallbacks without coupling to LB or Pingora.
pub struct ResiliencePolicyEngine {
    health: Arc<HealthRegistry>,
    breakers: Arc<CircuitBreakerRegistry>,
    outliers: Arc<OutlierDetector>,
    rate_limit_gate: Arc<dyn RateLimitGate>,
    clock: Arc<dyn ResilienceClock>,
    jitter: Arc<dyn JitterSource>,
    resilience_telemetry: Arc<dyn ResilienceTelemetrySink>,
    telemetry_sink: Arc<dyn TelemetrySink>,
    metrics: Arc<dyn MetricsRecorder>,
    active_view: ArcSwap<GenerationView>,
    views: RwLock<BTreeMap<RuntimeGeneration, Arc<GenerationView>>>,
}

impl std::fmt::Debug for ResiliencePolicyEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResiliencePolicyEngine")
            .field("active_generation", &self.active_generation())
            .finish_non_exhaustive()
    }
}

impl ResiliencePolicyEngine {
    /// Builds a validated [`ResiliencePolicyEngine`] with default clock/jitter and no-op observability.
    pub fn with_defaults(initial: ResiliencePolicyConfig) -> Result<Arc<Self>, ResilienceError> {
        Self::try_new(
            initial,
            Arc::new(MonotonicClock::new()),
            Arc::new(ZeroJitter),
            Arc::new(crate::clock::NoopTelemetrySink),
            Arc::new(NoopTelemetrySink),
            Arc::new(NoopMetricsRecorder),
            Arc::new(NoopRateLimitGate),
            Vec::new(),
        )
    }

    /// Validates `initial` and builds a full [`ResiliencePolicyEngine`].
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        initial: ResiliencePolicyConfig,
        clock: Arc<dyn ResilienceClock>,
        jitter: Arc<dyn JitterSource>,
        resilience_telemetry: Arc<dyn ResilienceTelemetrySink>,
        telemetry_sink: Arc<dyn TelemetrySink>,
        metrics: Arc<dyn MetricsRecorder>,
        rate_limit_gate: Arc<dyn RateLimitGate>,
        fallback_providers: Vec<Arc<dyn FallbackProvider>>,
    ) -> Result<Arc<Self>, ResilienceError> {
        initial.validate()?;

        let health = Arc::new(HealthRegistry::with_metrics(
            initial.active_health.clone(),
            initial.passive_health.clone(),
            initial.generation_state_policy,
            Arc::clone(&clock),
            Arc::clone(&resilience_telemetry),
            Arc::clone(&metrics),
        )?);
        let breakers = Arc::new(CircuitBreakerRegistry::with_metrics(
            initial.circuit_breaker.clone(),
            initial.generation_state_policy,
            Arc::clone(&clock),
            Arc::clone(&resilience_telemetry),
            Arc::clone(&metrics),
        )?);
        let outliers = Arc::new(OutlierDetector::with_observability(
            initial.outlier_detection.clone(),
            Arc::clone(&clock),
            Arc::clone(&metrics),
            Arc::clone(&telemetry_sink),
        )?);

        let initial_view = Arc::new(Self::build_view(
            &initial,
            &clock,
            &jitter,
            &metrics,
            &telemetry_sink,
            fallback_providers,
        )?);
        let mut views = BTreeMap::new();
        views.insert(initial.generation, Arc::clone(&initial_view));

        Ok(Arc::new(Self {
            health,
            breakers,
            outliers,
            rate_limit_gate,
            clock,
            jitter,
            resilience_telemetry,
            telemetry_sink,
            metrics,
            active_view: ArcSwap::from(initial_view),
            views: RwLock::new(views),
        }))
    }

    fn build_view(
        cfg: &ResiliencePolicyConfig,
        clock: &Arc<dyn ResilienceClock>,
        jitter: &Arc<dyn JitterSource>,
        metrics: &Arc<dyn MetricsRecorder>,
        telemetry_sink: &Arc<dyn TelemetrySink>,
        fallback_providers: Vec<Arc<dyn FallbackProvider>>,
    ) -> Result<GenerationView, ResilienceError> {
        let budget = Arc::new(RetryBudget::new(cfg.retry_budget, Arc::clone(clock)));
        let retry_engine = RetryDecisionEngine::with_metrics(
            cfg.retry.clone(),
            budget,
            Arc::clone(clock),
            Arc::clone(jitter),
            Arc::clone(metrics),
        )?;
        let load_shedder = Arc::new(LoadShedder::with_observability(
            cfg.load_shedding,
            Arc::clone(metrics),
            Arc::clone(telemetry_sink),
        )?);
        let bulkheads = Arc::new(BulkheadRegistry::with_observability(
            cfg.bulkhead.clone(),
            Arc::clone(metrics),
            Arc::clone(telemetry_sink),
        ));
        let fallback = Arc::new(FallbackRouter::with_metrics(
            cfg.fallback.clone(),
            fallback_providers,
            Arc::clone(metrics),
        ));
        Ok(GenerationView {
            generation: cfg.generation,
            retry_engine,
            load_shedder,
            bulkheads,
            fallback,
        })
    }

    /// Returns currently active [`RuntimeGeneration`].
    #[must_use]
    pub fn active_generation(&self) -> RuntimeGeneration {
        self.active_view.load().generation
    }

    /// Returns underlying [`HealthRegistry`].
    #[must_use]
    pub const fn health(&self) -> &Arc<HealthRegistry> {
        &self.health
    }

    /// Returns underlying [`CircuitBreakerRegistry`].
    #[must_use]
    pub const fn breakers(&self) -> &Arc<CircuitBreakerRegistry> {
        &self.breakers
    }

    /// Returns underlying [`OutlierDetector`].
    #[must_use]
    pub const fn outliers(&self) -> &Arc<OutlierDetector> {
        &self.outliers
    }

    /// Returns current monotonic timestamp.
    #[must_use]
    pub fn now(&self) -> Duration {
        self.clock.now()
    }

    /// Publishes a newer pinned policy generation without mutating views held by in-flight callers.
    pub fn publish_generation(
        &self,
        next: ResiliencePolicyConfig,
        active_backends: &BTreeSet<(UpstreamGroupId, BackendId)>,
        fallback_providers: Vec<Arc<dyn FallbackProvider>>,
    ) -> Result<(), ResilienceError> {
        next.validate()?;
        let next_gen = next.generation;
        let current = self.active_view.load().generation;
        if next_gen <= current {
            return Err(ResilienceError::GenerationMismatch {
                expected: current.next().unwrap_or(current),
                actual: next_gen,
            });
        }

        let next_view = Arc::new(Self::build_view(
            &next,
            &self.clock,
            &self.jitter,
            &self.metrics,
            &self.telemetry_sink,
            fallback_providers,
        )?);
        {
            let mut map = self
                .views
                .write()
                .map_err(|_| ResilienceError::InternalFailure {
                    reason: Arc::from("resilience policy views lock poisoned"),
                })?;
            map.insert(next_gen, Arc::clone(&next_view));
            self.active_view.store(next_view);
        }

        let _ = self.health.reconcile_backends(next_gen, active_backends)?;
        let _ = self
            .breakers
            .reconcile_backends(next_gen, active_backends)?;
        let _ = self
            .outliers
            .reconcile_backends(next_gen, active_backends)?;
        tracing::info!(
            subsystem = "resilience",
            operation = "publish_generation",
            generation = next_gen.value(),
            backend_count = active_backends.len(),
            "published resilience policy generation"
        );
        Ok(())
    }

    /// Evaluates pre-routing admission policies (Rate Limit gate + Load Shedding).
    pub fn admit_request(
        &self,
        generation: RuntimeGeneration,
        rate_ctx: &RateLimitContext,
        priority: RequestPriority,
        remaining_deadline: Option<Duration>,
        trace_id: TraceId,
    ) -> Result<Option<BulkheadPermit>, ResilienceError> {
        let view = self.view_for_generation(generation)?;

        match self.rate_limit_gate.check(rate_ctx)? {
            RateLimitDecision::Allow => {}
            RateLimitDecision::Deny { reason, .. } => {
                self.metrics.record_rejection(RejectionLabel::RateLimited);
                return Err(ResilienceError::RateLimited {
                    reason: Arc::from(reason),
                });
            }
        }

        let service_scope = BulkheadScope::Service;
        let current_inflight = view.bulkheads.inflight_for(&service_scope)?;
        let service_limit = view.bulkheads.current_limit(&service_scope);
        view.load_shedder.check_or_err(
            LoadMetricsSnapshot {
                inflight: current_inflight,
                capacity: service_limit,
                priority,
                remaining_deadline,
            },
            trace_id,
        )?;

        view.bulkheads.try_acquire(service_scope, trace_id)
    }

    /// Checks whether a candidate backend is currently eligible across health, breaker, and outlier states.
    pub fn is_backend_eligible(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<bool, ResilienceError> {
        if !self.health.is_eligible(group_id, backend_id, generation)? {
            return Ok(false);
        }
        if !self
            .breakers
            .is_eligible_for_routing(group_id, backend_id, generation)?
        {
            return Ok(false);
        }
        if !self
            .outliers
            .is_eligible(group_id, backend_id, generation)?
        {
            return Ok(false);
        }
        Ok(true)
    }

    /// Filters a domain [`UpstreamCandidates`] set into currently eligible candidates,
    /// returning [`ResilienceError::NoEligibleBackends`] if none pass.
    pub fn filter_eligible<'a>(
        &self,
        candidates: &'a UpstreamCandidates,
    ) -> Result<Vec<&'a BackendCandidate>, ResilienceError> {
        let mut eligible = Vec::with_capacity(candidates.candidates().len());
        for candidate in candidates.candidates() {
            if self.is_backend_eligible(
                candidates.group_id(),
                candidate.id(),
                candidates.generation(),
            )? {
                eligible.push(candidate);
            }
        }
        if eligible.is_empty() {
            self.metrics
                .record_rejection(RejectionLabel::NoEligibleBackends);
            return Err(ResilienceError::NoEligibleBackends {
                group_id: candidates.group_id().clone(),
            });
        }
        Ok(eligible)
    }

    /// Acquires backend bulkhead permit + cancellation-safe circuit-breaker lease for an attempt.
    pub fn begin_backend_attempt(
        &self,
        generation: RuntimeGeneration,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        trace_id: TraceId,
    ) -> Result<(Option<BulkheadPermit>, AdmissionLease, u64), ResilienceError> {
        let view = self.view_for_generation(generation)?;
        let backend_scope = BulkheadScope::Backend {
            group_id: group_id.clone(),
            backend_id: backend_id.clone(),
        };
        let bulkhead_permit = view.bulkheads.try_acquire(backend_scope, trace_id)?;
        let lease = self
            .breakers
            .try_acquire_lease(group_id, backend_id, generation)?;
        let outlier_epoch = self
            .outliers
            .issue_epoch(group_id, backend_id, generation)?;
        Ok((bulkhead_permit, lease, outlier_epoch))
    }

    /// Completes an admitted backend attempt, updating circuit breaker, passive health,
    /// and statistical outlier state consistently.
    #[allow(clippy::too_many_arguments)]
    pub fn finish_backend_attempt(
        &self,
        lease: AdmissionLease,
        bulkhead_permit: Option<BulkheadPermit>,
        outlier_epoch: u64,
        outcome: PassiveOutcome,
        latency: Duration,
    ) -> Result<(), ResilienceError> {
        let permit = lease.permit().clone();
        let succeeded = matches!(outcome, PassiveOutcome::ResponseStatus(code) if code < 500);
        if let Some(permit_guard) = bulkhead_permit {
            permit_guard.complete(latency, succeeded);
        }

        let _ = lease.record_outcome(outcome)?;
        let _ = self.health.record_passive_outcome(
            &permit.group_id,
            &permit.backend_id,
            permit.generation,
            outcome,
        )?;

        if !matches!(
            outcome,
            PassiveOutcome::ClientCancelled | PassiveOutcome::ClientError
        ) {
            let status = match outcome {
                PassiveOutcome::ResponseStatus(code) => Some(code),
                _ => None,
            };
            let is_server_failure = matches!(
                outcome,
                PassiveOutcome::ConnectFailed
                    | PassiveOutcome::UpstreamTimeout
                    | PassiveOutcome::UpstreamProtocolFailure
            );
            if let Err(err) = self.outliers.record_observation(
                &permit.group_id,
                &permit.backend_id,
                OutlierObservation {
                    status,
                    is_server_failure,
                    latency,
                    generation: permit.generation,
                    epoch: outlier_epoch,
                },
            ) {
                tracing::debug!(
                    subsystem = "resilience",
                    operation = "record_outlier_observation",
                    group_id = %permit.group_id,
                    backend_id = %permit.backend_id,
                    error_code = %err.code(),
                    "outlier observation ignored"
                );
            }
        }

        Ok(())
    }

    /// Evaluates retry eligibility against the policy view pinned to `generation`.
    pub fn evaluate_retry(
        &self,
        generation: RuntimeGeneration,
        input: &RetryEvaluationInput<'_>,
    ) -> Result<RetryDecision, ResilienceError> {
        let view = self.view_for_generation(generation)?;
        view.retry_engine.evaluate(input)
    }

    /// Resolves degraded fallback response if permitted under the view pinned to `generation`.
    pub fn resolve_fallback(
        &self,
        generation: RuntimeGeneration,
        ctx: &crate::fallback::FallbackRequestContext,
    ) -> Result<Option<crate::fallback::FallbackResponse>, ResilienceError> {
        let view = self.view_for_generation(generation)?;
        view.fallback.resolve(ctx)
    }

    /// Retires an older non-active policy generation.
    pub fn retire_generation(
        &self,
        generation: RuntimeGeneration,
    ) -> Result<bool, ResilienceError> {
        if generation == self.active_view.load().generation {
            return Ok(false);
        }
        let mut map = self
            .views
            .write()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("resilience policy views lock poisoned"),
            })?;
        Ok(map.remove(&generation).is_some())
    }

    /// Returns telemetry adapter/sink reference for diagnostics.
    #[must_use]
    pub fn resilience_telemetry(&self) -> &Arc<dyn ResilienceTelemetrySink> {
        &self.resilience_telemetry
    }

    fn view_for_generation(
        &self,
        generation: RuntimeGeneration,
    ) -> Result<Arc<GenerationView>, ResilienceError> {
        let active = self.active_view.load_full();
        if active.generation == generation {
            return Ok(active);
        }
        let map = self
            .views
            .read()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("resilience policy views lock poisoned"),
            })?;
        map.get(&generation)
            .cloned()
            .ok_or(ResilienceError::GenerationMismatch {
                expected: active.generation,
                actual: generation,
            })
    }
}
