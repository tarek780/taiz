//! Static algorithm registry, generation-pinned policy state, and WP-007 `BackendSelector` bridge.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};

use arc_swap::ArcSwap;
use taiz_domain::{RuntimeGeneration, UpstreamGroupId};

use crate::lb::algorithm::{
    AlgorithmFactory, LoadBalancingAlgorithm, RandomFactory, RoundRobinFactory,
    WeightedRoundRobinFactory, run_algorithm_selection,
};
use crate::lb::error::LoadBalancerError;
use crate::lb::model::{
    AlgorithmConfig, AlgorithmId, AllEligibleFilter, EligibilityFilter, EligibleCandidates,
    SelectionInput, SelectionOutcome,
};
use crate::routing::{
    BackendCandidate, BackendSelector, RouteDecision, RoutingError, UpstreamCandidates,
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
                    .map(|id| id.as_str())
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

    /// Creates the default WP-008 static registry with Round Robin, Weighted Round Robin, and Random.
    #[must_use]
    pub fn with_defaults() -> Self {
        let mut reg = Self::empty();
        let _ = reg.register(Arc::new(RoundRobinFactory));
        let _ = reg.register(Arc::new(WeightedRoundRobinFactory));
        let _ = reg.register(Arc::new(RandomFactory));
        reg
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
                &self.groups.keys().map(|id| id.as_str()).collect::<Vec<_>>(),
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
/// across live runtime generations and bridging WP-007 [`BackendSelector`] + optional WP-009 filtering.
pub struct LoadBalancer {
    active: ArcSwap<GenerationPolicy>,
    generations: RwLock<BTreeMap<RuntimeGeneration, Arc<GenerationPolicy>>>,
    eligibility: Arc<dyn EligibilityFilter>,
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

    /// Initializes a [`LoadBalancer`] with an explicit WP-009 [`EligibilityFilter`].
    #[must_use]
    pub fn with_eligibility_filter(
        initial: GenerationPolicy,
        eligibility: Arc<dyn EligibilityFilter>,
    ) -> Self {
        let initial_arc = Arc::new(initial);
        let mut map = BTreeMap::new();
        map.insert(initial_arc.generation(), Arc::clone(&initial_arc));
        Self {
            active: ArcSwap::from(initial_arc),
            generations: RwLock::new(map),
            eligibility,
        }
    }

    /// Returns the currently active [`RuntimeGeneration`].
    #[must_use]
    pub fn active_generation(&self) -> RuntimeGeneration {
        self.active.load().generation()
    }

    /// Publishes a newer [`GenerationPolicy`] while retaining older live generations for in-flight requests.
    ///
    /// Rejects non-newer generations cleanly without disturbing the currently active policy.
    pub fn publish_policy(&self, next: GenerationPolicy) -> Result<(), LoadBalancerError> {
        let next_gen = next.generation();
        let next_arc = Arc::new(next);

        let mut guard =
            self.generations
                .write()
                .map_err(|_| LoadBalancerError::InternalFailure {
                    reason: Arc::from("load-balancer generation map lock poisoned"),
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
                .map_err(|_| LoadBalancerError::InternalFailure {
                    reason: Arc::from("load-balancer generation map lock poisoned"),
                })?;
        if self.active.load().generation() == generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(generation),
                actual_generation: generation,
                reason: Arc::from("cannot retire currently active generation"),
            });
        }
        Ok(guard.remove(&generation).is_some())
    }

    /// Selects a backend using the policy view matching `input.generation()`.
    pub fn select(
        &self,
        input: &SelectionInput<'_>,
    ) -> Result<SelectionOutcome, LoadBalancerError> {
        let target_gen = input.generation();
        let policy = self.resolve_policy_for_generation(target_gen)?;
        let Some(algo) = policy.group(input.group_id()) else {
            return Err(LoadBalancerError::UnknownUpstreamGroup {
                group_id: input.group_id().clone(),
                generation: target_gen,
            });
        };

        let eligible = EligibleCandidates::filter(input.candidates(), self.eligibility.as_ref())?;
        run_algorithm_selection(algo.as_ref(), input, &eligible)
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
            .map_err(|_| LoadBalancerError::InternalFailure {
                reason: Arc::from("load-balancer generation map lock poisoned"),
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

impl BackendSelector for LoadBalancer {
    fn select(
        &self,
        decision: &RouteDecision,
        candidates: &UpstreamCandidates,
    ) -> Result<BackendCandidate, RoutingError> {
        let input = SelectionInput::from_resolved(decision, candidates)?;
        let outcome = LoadBalancer::select(self, &input)?;
        Ok(outcome.into_candidate())
    }
}
