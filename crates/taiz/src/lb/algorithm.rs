//! Algorithm contract and built-in Round Robin, Smooth Weighted Round Robin, and Random.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};

use crate::lb::error::LoadBalancerError;
use crate::lb::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, BackendWeight,
    EligibleCandidates, RandomConfig, RandomSource, RandomSourceConfig, RequestKeyRequirement,
    SelectionInput, SelectionOutcome, SystemRandomSource, WeightedRoundRobinConfig,
};
use crate::routing::BackendCandidate;

/// Core product-owned abstraction for extensible load-balancing algorithms.
pub trait LoadBalancingAlgorithm: Send + Sync {
    /// Returns the stable identifier of this algorithm.
    fn id(&self) -> &AlgorithmId;

    /// Returns static statefulness and request-key requirements.
    fn requirements(&self) -> AlgorithmRequirements;

    /// Selects one candidate from `eligible`, bound to `input`.
    fn select_from_eligible(
        &self,
        input: &SelectionInput<'_>,
        eligible: &EligibleCandidates<'_>,
    ) -> Result<BackendCandidate, LoadBalancerError>;
}

/// Static Rust factory creating validated instances for one [`AlgorithmId`].
pub trait AlgorithmFactory: Send + Sync {
    /// Stable identifier produced by this factory.
    fn id(&self) -> &AlgorithmId;

    /// Capability/input requirements of algorithms created by this factory.
    fn requirements(&self) -> AlgorithmRequirements;

    /// Validates `config` and constructs a fresh isolated algorithm instance.
    fn create(
        &self,
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError>;
}

/// Executes validated pre-checks, algorithm selection, and post-selection membership check.
pub(crate) fn run_algorithm_selection(
    algo: &dyn LoadBalancingAlgorithm,
    input: &SelectionInput<'_>,
    eligible: &EligibleCandidates<'_>,
) -> Result<SelectionOutcome, LoadBalancerError> {
    if eligible.is_empty() {
        return Err(LoadBalancerError::NoEligibleCandidates {
            group_id: input.group_id().clone(),
            generation: input.generation(),
        });
    }
    if algo.requirements().request_key == RequestKeyRequirement::Required
        && input.request_key().is_none()
    {
        return Err(LoadBalancerError::MissingRequestKey {
            algorithm_id: Arc::from(algo.id().as_str()),
        });
    }

    let selected = algo.select_from_eligible(input, eligible)?;

    // Invariant: selected candidate (both BackendId and endpoint) must be a member
    // of the eligible candidate set and must never restore an excluded backend.
    let is_member = eligible
        .iter()
        .any(|candidate| candidate.id() == selected.id() && candidate == &selected);
    if !is_member {
        return Err(LoadBalancerError::InternalFailure {
            reason: Arc::from("algorithm selected a backend outside the eligible candidate set"),
        });
    }

    Ok(SelectionOutcome::new(
        selected,
        algo.id().clone(),
        input.generation(),
        eligible.len(),
    ))
}

/// Deterministic cyclic Round Robin balancer scoped to one `(UpstreamGroupId, RuntimeGeneration)`.
///
/// Uses an atomic per-instance cursor; resets deterministically to index `0` if the
/// active eligible candidate signature changes within the same generation.
#[derive(Debug)]
pub struct RoundRobinBalancer {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    cursor_and_sig: Mutex<RoundRobinCursor>,
    fast_cursor: AtomicU64,
    fast_sig: AtomicU64,
}

#[derive(Debug, Default)]
struct RoundRobinCursor {
    next_index: usize,
    signature: u64,
}

impl RoundRobinBalancer {
    /// Creates an isolated Round Robin balancer bound to `(group_id, generation)`.
    #[must_use]
    pub const fn new(group_id: UpstreamGroupId, generation: RuntimeGeneration) -> Self {
        Self {
            group_id,
            generation,
            cursor_and_sig: Mutex::new(RoundRobinCursor {
                next_index: 0,
                signature: 0,
            }),
            fast_cursor: AtomicU64::new(0),
            fast_sig: AtomicU64::new(0),
        }
    }

    fn verify_scope(&self, input: &SelectionInput<'_>) -> Result<(), LoadBalancerError> {
        if input.generation() != self.generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("round-robin instance is pinned to another generation"),
            });
        }
        if input.group_id() != &self.group_id {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("round-robin instance is bound to another upstream group"),
            });
        }
        Ok(())
    }
}

impl LoadBalancingAlgorithm for RoundRobinBalancer {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::ROUND_ROBIN
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateful,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn select_from_eligible(
        &self,
        input: &SelectionInput<'_>,
        eligible: &EligibleCandidates<'_>,
    ) -> Result<BackendCandidate, LoadBalancerError> {
        self.verify_scope(input)?;
        let len = eligible.len();
        if len == 0 {
            return Err(LoadBalancerError::NoEligibleCandidates {
                group_id: input.group_id().clone(),
                generation: input.generation(),
            });
        }
        if len == 1 {
            return eligible
                .get(0)
                .cloned()
                .ok_or_else(|| LoadBalancerError::InternalFailure {
                    reason: Arc::from("single-candidate slice unexpectedly empty"),
                });
        }

        let sig = eligible.signature();
        let seen_sig = self.fast_sig.load(Ordering::Acquire);
        let idx = if seen_sig == sig {
            let ticket = self.fast_cursor.fetch_add(1, Ordering::Relaxed);
            (ticket % (len as u64)) as usize
        } else {
            let mut guard =
                self.cursor_and_sig
                    .lock()
                    .map_err(|_| LoadBalancerError::InternalFailure {
                        reason: Arc::from("round-robin state lock poisoned"),
                    })?;
            if self.fast_sig.load(Ordering::Acquire) != sig {
                guard.signature = sig;
                guard.next_index = 1 % len;
                self.fast_cursor.store(1, Ordering::Release);
                self.fast_sig.store(sig, Ordering::Release);
                0
            } else {
                let ticket = self.fast_cursor.fetch_add(1, Ordering::Relaxed);
                (ticket % (len as u64)) as usize
            }
        };

        eligible
            .get(idx)
            .cloned()
            .ok_or_else(|| LoadBalancerError::InternalFailure {
                reason: Arc::from("round-robin index out of bounds"),
            })
    }
}

/// Static factory for [`AlgorithmId::ROUND_ROBIN`].
#[derive(Debug, Clone, Copy, Default)]
pub struct RoundRobinFactory;

impl AlgorithmFactory for RoundRobinFactory {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::ROUND_ROBIN
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateful,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn create(
        &self,
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError> {
        match config {
            AlgorithmConfig::RoundRobin => {
                Ok(Arc::new(RoundRobinBalancer::new(group_id, generation)))
            }
            other => Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from(format!(
                    "expected round-robin config, got '{}'",
                    other.algorithm_id()
                )),
            }),
        }
    }
}

#[derive(Debug)]
struct WeightedEntry {
    backend_id: BackendId,
    effective_weight: i64,
    current_weight: i64,
}

#[derive(Debug, Default)]
struct WeightedState {
    signature: u64,
    total_weight: i64,
    entries: Vec<WeightedEntry>,
}

/// Nginx-style Smooth Weighted Round Robin scoped to one `(UpstreamGroupId, RuntimeGeneration)`.
///
/// Maintains per-group state guarded by its own `Mutex` (unrelated groups never share a lock).
/// If eligible membership/order changes within the generation, smooth weights are re-initialized
/// cleanly for the active subset without carrying over stale indices.
#[derive(Debug)]
pub struct WeightedRoundRobinBalancer {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    config: WeightedRoundRobinConfig,
    state: Mutex<WeightedState>,
}

impl WeightedRoundRobinBalancer {
    /// Creates an isolated Smooth Weighted Round Robin balancer.
    #[must_use]
    pub fn new(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: WeightedRoundRobinConfig,
    ) -> Self {
        Self {
            group_id,
            generation,
            config,
            state: Mutex::new(WeightedState::default()),
        }
    }

    fn verify_scope(&self, input: &SelectionInput<'_>) -> Result<(), LoadBalancerError> {
        if input.generation() != self.generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("weighted-round-robin instance is pinned to another generation"),
            });
        }
        if input.group_id() != &self.group_id {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from(
                    "weighted-round-robin instance is bound to another upstream group",
                ),
            });
        }
        Ok(())
    }

    fn resolve_weight(&self, id: &BackendId) -> Result<BackendWeight, LoadBalancerError> {
        self.config
            .weights()
            .get(id)
            .copied()
            .or_else(|| self.config.default_weight())
            .ok_or_else(|| LoadBalancerError::InvalidConfiguration {
                reason: Arc::from(format!("missing configured weight for backend '{id}'")),
            })
    }
}

impl LoadBalancingAlgorithm for WeightedRoundRobinBalancer {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::WEIGHTED_ROUND_ROBIN
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateful,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn select_from_eligible(
        &self,
        input: &SelectionInput<'_>,
        eligible: &EligibleCandidates<'_>,
    ) -> Result<BackendCandidate, LoadBalancerError> {
        self.verify_scope(input)?;
        if eligible.is_empty() {
            return Err(LoadBalancerError::NoEligibleCandidates {
                group_id: input.group_id().clone(),
                generation: input.generation(),
            });
        }

        let sig = eligible.signature();
        let mut guard = self
            .state
            .lock()
            .map_err(|_| LoadBalancerError::InternalFailure {
                reason: Arc::from("weighted-round-robin state lock poisoned"),
            })?;

        if guard.signature != sig || guard.entries.len() != eligible.len() {
            let mut entries = Vec::with_capacity(eligible.len());
            let mut sum_u32: u32 = 0;
            for candidate in eligible.iter() {
                let w = self.resolve_weight(candidate.id())?;
                sum_u32 = sum_u32.checked_add(w.get()).ok_or_else(|| {
                    LoadBalancerError::InvalidWeight {
                        backend_id: Some(candidate.id().clone()),
                        reason: Arc::from("eligible candidate weight sum overflows u32::MAX"),
                    }
                })?;
                entries.push(WeightedEntry {
                    backend_id: candidate.id().clone(),
                    effective_weight: i64::from(w.get()),
                    current_weight: 0,
                });
            }
            guard.entries = entries;
            guard.total_weight = i64::from(sum_u32);
            guard.signature = sig;
        }

        let total = guard.total_weight;
        let mut best_idx: Option<usize> = None;
        let mut best_weight: i64 = i64::MIN;
        for (idx, entry) in guard.entries.iter_mut().enumerate() {
            entry.current_weight += entry.effective_weight;
            if best_idx.is_none() || entry.current_weight > best_weight {
                best_idx = Some(idx);
                best_weight = entry.current_weight;
            }
        }

        let chosen_idx = best_idx.ok_or_else(|| LoadBalancerError::InternalFailure {
            reason: Arc::from("weighted-round-robin found no entry to select"),
        })?;
        let chosen_id = guard.entries[chosen_idx].backend_id.clone();
        guard.entries[chosen_idx].current_weight -= total;

        let chosen = eligible.get(chosen_idx).cloned().ok_or_else(|| {
            LoadBalancerError::InternalFailure {
                reason: Arc::from("weighted-round-robin chosen index out of bounds"),
            }
        })?;
        if chosen.id() != &chosen_id {
            return Err(LoadBalancerError::InternalFailure {
                reason: Arc::from("weighted-round-robin backend identity mismatch"),
            });
        }
        Ok(chosen)
    }
}

/// Static factory for [`AlgorithmId::WEIGHTED_ROUND_ROBIN`].
#[derive(Debug, Clone, Copy, Default)]
pub struct WeightedRoundRobinFactory;

impl AlgorithmFactory for WeightedRoundRobinFactory {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::WEIGHTED_ROUND_ROBIN
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateful,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn create(
        &self,
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError> {
        match config {
            AlgorithmConfig::WeightedRoundRobin(cfg) => Ok(Arc::new(
                WeightedRoundRobinBalancer::new(group_id, generation, cfg.clone()),
            )),
            other => Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from(format!(
                    "expected weighted-round-robin config, got '{}'",
                    other.algorithm_id()
                )),
            }),
        }
    }
}

/// Uniform unbiased Random balancer backed by a [`RandomSource`].
pub struct RandomBalancer {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    source: Arc<dyn RandomSource>,
}

impl std::fmt::Debug for RandomBalancer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RandomBalancer")
            .field("group_id", &self.group_id)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

impl RandomBalancer {
    /// Creates a Random balancer using `source` for `(group_id, generation)`.
    #[must_use]
    pub fn new(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        source: Arc<dyn RandomSource>,
    ) -> Self {
        Self {
            group_id,
            generation,
            source,
        }
    }

    /// Creates a Random balancer from validated [`RandomConfig`].
    pub fn from_config(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &RandomConfig,
    ) -> Result<Self, LoadBalancerError> {
        let source: Arc<dyn RandomSource> = match config.source() {
            RandomSourceConfig::System => Arc::new(SystemRandomSource::try_new()?),
            RandomSourceConfig::Custom(src) => Arc::clone(src),
        };
        Ok(Self::new(group_id, generation, source))
    }

    fn verify_scope(&self, input: &SelectionInput<'_>) -> Result<(), LoadBalancerError> {
        if input.generation() != self.generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("random balancer instance is pinned to another generation"),
            });
        }
        if input.group_id() != &self.group_id {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("random balancer instance is bound to another upstream group"),
            });
        }
        Ok(())
    }
}

impl LoadBalancingAlgorithm for RandomBalancer {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::RANDOM
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn select_from_eligible(
        &self,
        input: &SelectionInput<'_>,
        eligible: &EligibleCandidates<'_>,
    ) -> Result<BackendCandidate, LoadBalancerError> {
        self.verify_scope(input)?;
        let len = eligible.len();
        if len == 0 {
            return Err(LoadBalancerError::NoEligibleCandidates {
                group_id: input.group_id().clone(),
                generation: input.generation(),
            });
        }
        if len == 1 {
            return eligible
                .get(0)
                .cloned()
                .ok_or_else(|| LoadBalancerError::InternalFailure {
                    reason: Arc::from("single-candidate slice unexpectedly empty"),
                });
        }

        let idx = unbiased_index(self.source.as_ref(), len)?;
        eligible
            .get(idx)
            .cloned()
            .ok_or_else(|| LoadBalancerError::InternalFailure {
                reason: Arc::from("random index out of bounds"),
            })
    }
}

fn unbiased_index(source: &dyn RandomSource, len: usize) -> Result<usize, LoadBalancerError> {
    let bound = u64::try_from(len).map_err(|_| LoadBalancerError::InternalFailure {
        reason: Arc::from("candidate count exceeds u64"),
    })?;
    let rem = (u64::MAX % bound).wrapping_add(1) % bound;
    let limit = if rem == 0 {
        None
    } else {
        Some(u64::MAX - (rem - 1))
    };

    // Bounded rejection loop prevents modulo bias while refusing to hang on faulty mocks.
    for _ in 0..128 {
        let sample = source.next_u64()?;
        if let Some(upper) = limit
            && sample >= upper
        {
            continue;
        }
        let idx =
            usize::try_from(sample % bound).map_err(|_| LoadBalancerError::InternalFailure {
                reason: Arc::from("random index conversion overflow"),
            })?;
        return Ok(idx);
    }

    Err(LoadBalancerError::RandomSourceUnavailable {
        reason: Arc::from("random source failed rejection sampling within bounded attempts"),
    })
}

/// Static factory for [`AlgorithmId::RANDOM`].
#[derive(Debug, Clone, Copy, Default)]
pub struct RandomFactory;

impl AlgorithmFactory for RandomFactory {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::RANDOM
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn create(
        &self,
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError> {
        match config {
            AlgorithmConfig::Random(cfg) => Ok(Arc::new(RandomBalancer::from_config(
                group_id, generation, cfg,
            )?)),
            other => Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from(format!(
                    "expected random config, got '{}'",
                    other.algorithm_id()
                )),
            }),
        }
    }
}
