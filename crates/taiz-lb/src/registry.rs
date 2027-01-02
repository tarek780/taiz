//! Static algorithm registry, generation-pinned policy state, and lease/feedback orchestration.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};

use arc_swap::ArcSwap;
use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::{
    AlgorithmLabel, MetricsRecorder, NoopMetricsRecorder, NoopTelemetrySink, OutcomeLabel,
    SharedErrorSource, TelemetrySink,
};

use crate::algorithms::consistent_hash::ConsistentHashFactory;
use crate::algorithms::ewma::PeakEwmaFactory;
use crate::algorithms::least_requests::LeastRequestsFactory;
use crate::algorithms::p2c::PowerOfTwoChoicesFactory;
use crate::algorithms::random::RandomFactory;
use crate::algorithms::round_robin::RoundRobinFactory;
use crate::algorithms::weighted_round_robin::WeightedRoundRobinFactory;
use crate::algorithms::{AlgorithmFactory, LoadBalancingAlgorithm, run_algorithm_selection};
use crate::error::LoadBalancerError;
use crate::feedback::{ActiveRequestTracker, SelectionLease};
use crate::model::{
    AlgorithmConfig, AlgorithmId, AllEligibleFilter, EligibilityFilter, EligibleCandidates,
    SelectionInput, SelectionOutcome,
};

/// Static registry/factory mapping [`AlgorithmId`] to validated [`AlgorithmFactory`] implementations.
#[derive(Clone, Default)]
pub struct AlgorithmRegistry {
    factories: BTreeMap<AlgorithmId, Arc<dyn AlgorithmFactory>>,
}

impl std::fmt::Debug for AlgorithmRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlgorithmRegistry")
            .field(
                "algorithms",
                &self
                    .factories
                    .keys()
                    .map(AlgorithmId::as_str)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl AlgorithmRegistry {
    /// Creates an empty registry with no algorithms registered.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            factories: BTreeMap::new(),
        }
    }

    /// Creates the default static registry with all 7 built-in algorithms.
    #[must_use]
    pub fn with_defaults() -> Self {
        let mut reg = Self::empty();
        reg.register_built_in(Arc::new(RoundRobinFactory));
        reg.register_built_in(Arc::new(WeightedRoundRobinFactory));
        reg.register_built_in(Arc::new(RandomFactory));
        reg.register_built_in(Arc::new(LeastRequestsFactory));
        reg.register_built_in(Arc::new(PowerOfTwoChoicesFactory));
        reg.register_built_in(Arc::new(ConsistentHashFactory));
        reg.register_built_in(Arc::new(PeakEwmaFactory));
        reg
    }

    fn register_built_in(&mut self, factory: Arc<dyn AlgorithmFactory>) {
        if let Err(err) = self.register(factory) {
            tracing::error!(
                subsystem = "load_balancing",
                op = "register_built_in",
                error = %err,
                "unexpected duplicate built-in algorithm registration"
            );
        }
    }

    /// Registers a new algorithm factory. Rejects duplicate algorithm IDs.
    pub fn register(
        &mut self,
        factory: Arc<dyn AlgorithmFactory>,
    ) -> Result<(), LoadBalancerError> {
        let id = factory.id().clone();
        if self.factories.contains_key(&id) {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from(format!("duplicate load-balancing algorithm '{id}'")),
            });
        }
        self.factories.insert(id, factory);
        Ok(())
    }

    /// Returns `true` if `id` is registered.
    #[must_use]
    pub fn supports(&self, id: &AlgorithmId) -> bool {
        self.factories.contains_key(id)
    }

    /// Returns all registered algorithm IDs in deterministic canonical order.
    #[must_use]
    pub fn registered_ids(&self) -> BTreeSet<AlgorithmId> {
        self.factories.keys().cloned().collect()
    }

    /// Validates `config` and instantiates an isolated algorithm bound to `(group_id, generation)`.
    pub fn create(
        &self,
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError> {
        let id = config.algorithm_id();
        let Some(factory) = self.factories.get(id) else {
            return Err(LoadBalancerError::UnknownAlgorithm {
                algorithm_id: Arc::from(id.as_str()),
            });
        };
        factory.create(group_id, generation, config)
    }
}

/// Immutable per-generation map from [`UpstreamGroupId`] to isolated balancer instances.
///
/// Built and validated upfront before serving requests for `generation`. Unrelated groups
/// own separate instances and never share mutable selection cursors or locks.
#[derive(Clone)]
pub struct GenerationPolicy {
    generation: RuntimeGeneration,
    groups: BTreeMap<UpstreamGroupId, Arc<dyn LoadBalancingAlgorithm>>,
}

impl std::fmt::Debug for GenerationPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GenerationPolicy")
            .field("generation", &self.generation)
            .field(
                "groups",
                &self
                    .groups
                    .keys()
                    .map(UpstreamGroupId::as_str)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl GenerationPolicy {
    /// Validates every group configuration via `registry` and constructs fresh isolated instances
    /// pinned strictly to `generation`.
    pub fn try_new(
        generation: RuntimeGeneration,
        registry: &AlgorithmRegistry,
        group_configs: impl IntoIterator<Item = (UpstreamGroupId, AlgorithmConfig)>,
    ) -> Result<Self, LoadBalancerError> {
        let mut groups = BTreeMap::new();
        for (group_id, config) in group_configs {
            if groups.contains_key(&group_id) {
                return Err(LoadBalancerError::InvalidConfiguration {
                    reason: Arc::from(format!(
                        "duplicate policy configuration for upstream group '{group_id}'"
                    )),
                });
            }
            let algo = registry.create(group_id.clone(), generation, &config)?;
            groups.insert(group_id, algo);
        }
        Ok(Self { generation, groups })
    }

    /// Returns the runtime generation of this policy snapshot.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.generation
    }

    /// Returns the algorithm instance bound to `group_id` within this generation.
    #[must_use]
    pub fn group(&self, group_id: &UpstreamGroupId) -> Option<&Arc<dyn LoadBalancingAlgorithm>> {
        self.groups.get(group_id)
    }
}

/// Concurrent, generation-isolated load balancer coordinating multiple upstream groups
/// across live runtime generations, active request leases, and post-selection feedback.
pub struct LoadBalancer {
    active: ArcSwap<GenerationPolicy>,
    generations: RwLock<BTreeMap<RuntimeGeneration, Arc<GenerationPolicy>>>,
    eligibility: Arc<dyn EligibilityFilter>,
    reservations: ActiveRequestTracker,
    metrics: Arc<dyn MetricsRecorder>,
    telemetry: Arc<dyn TelemetrySink>,
}

impl std::fmt::Debug for LoadBalancer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadBalancer")
            .field("active_generation", &self.active_generation())
            .finish_non_exhaustive()
    }
}

impl LoadBalancer {
    /// Initializes a [`LoadBalancer`] with an initial validated [`GenerationPolicy`].
    #[must_use]
    pub fn new(initial: GenerationPolicy) -> Self {
        Self::with_eligibility_filter(initial, Arc::new(AllEligibleFilter))
    }

    /// Initializes a [`LoadBalancer`] with an explicit [`EligibilityFilter`].
    #[must_use]
    pub fn with_eligibility_filter(
        initial: GenerationPolicy,
        eligibility: Arc<dyn EligibilityFilter>,
    ) -> Self {
        Self::with_observability(
            initial,
            eligibility,
            Arc::new(NoopMetricsRecorder),
            Arc::new(NoopTelemetrySink),
        )
    }

    /// Initializes a [`LoadBalancer`] wired with bounded metrics and failure-isolated telemetry.
    #[must_use]
    pub fn with_observability(
        initial: GenerationPolicy,
        eligibility: Arc<dyn EligibilityFilter>,
        metrics: Arc<dyn MetricsRecorder>,
        telemetry: Arc<dyn TelemetrySink>,
    ) -> Self {
        let initial_arc = Arc::new(initial);
        let mut map = BTreeMap::new();
        map.insert(initial_arc.generation(), Arc::clone(&initial_arc));
        Self {
            active: ArcSwap::from(initial_arc),
            generations: RwLock::new(map),
            eligibility,
            reservations: ActiveRequestTracker::new(),
            metrics,
            telemetry,
        }
    }

    /// Returns the currently active [`RuntimeGeneration`].
    #[must_use]
    pub fn active_generation(&self) -> RuntimeGeneration {
        self.active.load().generation()
    }

    /// Returns active request reservations currently held against `(group_id, backend_id)`.
    ///
    /// Distinct from open TCP/TLS transport connections managed by WP-010.
    #[must_use]
    pub fn active_reservations(&self, group_id: &UpstreamGroupId, backend_id: &BackendId) -> u64 {
        self.reservations.active_count(group_id, backend_id)
    }

    /// Publishes a newer [`GenerationPolicy`] while retaining older live generations for in-flight requests.
    pub fn publish_policy(&self, next: GenerationPolicy) -> Result<(), LoadBalancerError> {
        let next_gen = next.generation();
        let next_arc = Arc::new(next);

        let mut guard =
            self.generations
                .write()
                .map_err(|err| LoadBalancerError::InternalFailure {
                    reason: Arc::from("load-balancer generation map lock poisoned"),
                    source: Some(SharedErrorSource::new(std::io::Error::other(
                        err.to_string(),
                    ))),
                })?;
        let current = self.active.load().generation();
        if next_gen <= current {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: current.next(),
                actual_generation: next_gen,
                reason: Arc::from(format!(
                    "candidate policy generation {next_gen} is not newer than active generation {current}"
                )),
            });
        }
        guard.insert(next_gen, Arc::clone(&next_arc));
        self.active.store(next_arc);
        tracing::info!(
            subsystem = "load_balancing",
            op = "publish_policy",
            previous_generation = current.value(),
            new_generation = next_gen.value(),
            "published load-balancing generation policy"
        );
        Ok(())
    }

    /// Retires an old non-active generation once in-flight requests pinned to it have drained.
    pub fn retire_generation(
        &self,
        generation: RuntimeGeneration,
    ) -> Result<bool, LoadBalancerError> {
        let mut guard =
            self.generations
                .write()
                .map_err(|err| LoadBalancerError::InternalFailure {
                    reason: Arc::from("load-balancer generation map lock poisoned"),
                    source: Some(SharedErrorSource::new(std::io::Error::other(
                        err.to_string(),
                    ))),
                })?;
        if self.active.load().generation() == generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(generation),
                actual_generation: generation,
                reason: Arc::from("cannot retire currently active generation"),
            });
        }
        let removed = guard.remove(&generation).is_some();
        tracing::debug!(
            subsystem = "load_balancing",
            op = "retire_generation",
            generation = generation.value(),
            removed,
            "retired load-balancing generation policy"
        );
        Ok(removed)
    }

    /// Selects a backend using the policy view matching `input.generation()`.
    pub fn select(
        &self,
        input: &SelectionInput<'_>,
    ) -> Result<SelectionOutcome, LoadBalancerError> {
        self.select_with_filter(input, self.eligibility.as_ref())
    }

    /// Selects a backend using the policy view matching `input.generation()` and an explicit
    /// per-call [`EligibilityFilter`].
    pub fn select_with_filter(
        &self,
        input: &SelectionInput<'_>,
        filter: &dyn EligibilityFilter,
    ) -> Result<SelectionOutcome, LoadBalancerError> {
        let (outcome, _algo) = self.select_internal(input, filter)?;
        Ok(outcome)
    }

    /// Selects a backend AND acquires a lifecycle-safe RAII [`SelectionLease`] that tracks
    /// active request reservations and reports post-selection feedback.
    pub fn acquire_lease(
        &self,
        input: &SelectionInput<'_>,
    ) -> Result<SelectionLease, LoadBalancerError> {
        self.acquire_lease_with_filter(input, self.eligibility.as_ref())
    }

    /// Selects a backend with an explicit [`EligibilityFilter`] and acquires an RAII [`SelectionLease`].
    pub fn acquire_lease_with_filter(
        &self,
        input: &SelectionInput<'_>,
        filter: &dyn EligibilityFilter,
    ) -> Result<SelectionLease, LoadBalancerError> {
        let (outcome, algo) = self.select_internal(input, filter)?;
        let counter = self
            .reservations
            .counter_for(outcome.group_id(), outcome.backend_id())?;
        Ok(SelectionLease::acquire(
            outcome,
            counter,
            algo,
            Arc::clone(&self.metrics),
            Arc::clone(&self.telemetry),
            input.correlation().cloned(),
        ))
    }

    fn select_internal(
        &self,
        input: &SelectionInput<'_>,
        filter: &dyn EligibilityFilter,
    ) -> Result<(SelectionOutcome, Arc<dyn LoadBalancingAlgorithm>), LoadBalancerError> {
        let _span_guard = input.correlation().map(|c| {
            let s = c.enter_span("lb_select");
            s.entered()
        });

        let target_gen = input.generation();
        let policy = self.resolve_policy_for_generation(target_gen)?;
        let Some(algo) = policy.group(input.group_id()) else {
            return Err(LoadBalancerError::UnknownUpstreamGroup {
                group_id: input.group_id().clone(),
                generation: target_gen,
            });
        };

        let eligible = match EligibleCandidates::filter(input.candidates(), filter) {
            Ok(set) => set,
            Err(err) => {
                self.metrics.record_backend_selection(
                    AlgorithmLabel::from_id(algo.id().as_str()),
                    OutcomeLabel::Rejected,
                );
                return Err(err);
            }
        };

        let outcome = run_algorithm_selection(algo.as_ref(), input, &eligible)?;
        self.metrics.record_backend_selection(
            AlgorithmLabel::from_id(outcome.algorithm_id().as_str()),
            OutcomeLabel::Success,
        );
        Ok((outcome, Arc::clone(algo)))
    }

    fn resolve_policy_for_generation(
        &self,
        generation: RuntimeGeneration,
    ) -> Result<Arc<GenerationPolicy>, LoadBalancerError> {
        let active = self.active.load_full();
        if active.generation() == generation {
            return Ok(active);
        }

        let guard = self
            .generations
            .read()
            .map_err(|err| LoadBalancerError::InternalFailure {
                reason: Arc::from("load-balancer generation map lock poisoned"),
                source: Some(SharedErrorSource::new(std::io::Error::other(
                    err.to_string(),
                ))),
            })?;
        guard
            .get(&generation)
            .cloned()
            .ok_or_else(|| LoadBalancerError::IncompatibleState {
                expected_generation: Some(active.generation()),
                actual_generation: generation,
                reason: Arc::from("requested generation policy is unavailable or already retired"),
            })
    }
}
