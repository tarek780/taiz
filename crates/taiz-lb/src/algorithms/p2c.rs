//! Power of Two Choices (P2C) load-balancing algorithm (`power-of-two-choices`).
//!
//! Draws two distinct eligible candidates uniformly at random and selects the one with
//! fewer active in-flight requests — achieving near-optimal balance in O(1) time.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use taiz_domain::{BackendCandidate, BackendId, RuntimeGeneration, UpstreamGroupId};

use crate::algorithms::random::SystemRandomSource;
use crate::algorithms::{AlgorithmFactory, LoadBalancingAlgorithm};
use crate::error::LoadBalancerError;
use crate::feedback::SelectionFeedback;
use crate::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, EligibleCandidates,
    RandomConfig, RandomSource, RandomSourceConfig, RequestKeyRequirement, SelectionInput,
};

/// Power of Two Choices balancer scoped to `(UpstreamGroupId, RuntimeGeneration)`.
pub struct PowerOfTwoChoicesBalancer {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    rng: Arc<dyn RandomSource>,
    active: Mutex<BTreeMap<BackendId, u64>>,
}

impl std::fmt::Debug for PowerOfTwoChoicesBalancer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PowerOfTwoChoicesBalancer")
            .field("group_id", &self.group_id)
            .field("generation", &self.generation)
            .finish()
    }
}

impl PowerOfTwoChoicesBalancer {
    /// Creates an isolated P2C balancer backed by `rng`.
    #[must_use]
    pub fn new(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        rng: Arc<dyn RandomSource>,
    ) -> Self {
        Self {
            group_id,
            generation,
            rng,
            active: Mutex::new(BTreeMap::new()),
        }
    }

    /// Sets the tracked active request count for `backend_id`.
    pub fn set_active_requests(&self, backend_id: BackendId, count: u64) {
        if let Ok(mut map) = self.active.lock() {
            if count == 0 {
                map.remove(&backend_id);
            } else {
                map.insert(backend_id, count);
            }
        }
    }

    fn verify_scope(&self, input: &SelectionInput<'_>) -> Result<(), LoadBalancerError> {
        if input.generation() != self.generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("p2c instance is pinned to another generation"),
            });
        }
        if input.group_id() != &self.group_id {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("p2c instance is pinned to another upstream group"),
            });
        }
        Ok(())
    }
}

impl LoadBalancingAlgorithm for PowerOfTwoChoicesBalancer {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::POWER_OF_TWO_CHOICES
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
        let slice: Vec<&BackendCandidate> = eligible.iter().collect();
        if slice.len() == 1 {
            return Ok(slice[0].clone());
        }
        let len = slice.len() as u64;
        let idx_a = (self.rng.next_u64()? % len) as usize;
        let mut idx_b = (self.rng.next_u64()? % (len - 1)) as usize;
        if idx_b >= idx_a {
            idx_b += 1;
        }

        let map = self
            .active
            .lock()
            .map_err(|_| LoadBalancerError::InternalFailure {
                reason: Arc::from("p2c active map lock poisoned"),
                source: None,
            })?;
        let load_a = map.get(slice[idx_a].id()).copied().unwrap_or(0);
        let load_b = map.get(slice[idx_b].id()).copied().unwrap_or(0);
        if load_b < load_a {
            Ok(slice[idx_b].clone())
        } else {
            Ok(slice[idx_a].clone())
        }
    }

    fn on_feedback(&self, feedback: &SelectionFeedback) {
        if feedback.generation == self.generation
            && feedback.group_id == self.group_id
            && let Ok(mut map) = self.active.lock()
            && let Some(entry) = map.get_mut(&feedback.backend_id)
        {
            *entry = entry.saturating_sub(1);
            if *entry == 0 {
                map.remove(&feedback.backend_id);
            }
        }
    }
}

/// Static factory registering [`AlgorithmId::POWER_OF_TWO_CHOICES`].
#[derive(Debug, Default)]
pub struct PowerOfTwoChoicesFactory;

impl AlgorithmFactory for PowerOfTwoChoicesFactory {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::POWER_OF_TWO_CHOICES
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
        let rng_cfg = match config {
            AlgorithmConfig::PowerOfTwoChoices(c) => c,
            _ => {
                return Err(LoadBalancerError::InvalidConfiguration {
                    reason: Arc::from("p2c factory requires AlgorithmConfig::PowerOfTwoChoices"),
                });
            }
        };
        let rng: Arc<dyn RandomSource> = match rng_cfg.source() {
            RandomSourceConfig::System => Arc::new(SystemRandomSource::try_new()?),
            RandomSourceConfig::Custom(src) => Arc::clone(src),
        };
        let _ = RandomConfig::system;
        Ok(Arc::new(PowerOfTwoChoicesBalancer::new(
            group_id, generation, rng,
        )))
    }
}
