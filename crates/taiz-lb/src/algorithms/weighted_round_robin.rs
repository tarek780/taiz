//! Nginx Smooth Weighted Round Robin algorithm (`weighted-round-robin`).

use std::sync::{Arc, Mutex};

use taiz_domain::{BackendCandidate, BackendId, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::SharedErrorSource;

use crate::algorithms::{AlgorithmFactory, LoadBalancingAlgorithm};
use crate::error::LoadBalancerError;
use crate::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, BackendWeight,
    EligibleCandidates, RequestKeyRequirement, SelectionInput, WeightedRoundRobinConfig,
};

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
/// If eligible membership/order changes within the generation, smooth weights re-initialize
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
            .map_err(|err| LoadBalancerError::InternalFailure {
                reason: Arc::from("weighted-round-robin state lock poisoned"),
                source: Some(SharedErrorSource::new(std::io::Error::other(
                    err.to_string(),
                ))),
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
            source: None,
        })?;
        let chosen_id = guard.entries[chosen_idx].backend_id.clone();
        guard.entries[chosen_idx].current_weight -= total;

        let chosen = eligible.get(chosen_idx).cloned().ok_or_else(|| {
            LoadBalancerError::InternalFailure {
                reason: Arc::from("weighted-round-robin chosen index out of bounds"),
                source: None,
            }
        })?;
        if chosen.id() != &chosen_id {
            return Err(LoadBalancerError::InternalFailure {
                reason: Arc::from("weighted-round-robin backend identity mismatch"),
                source: None,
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

#[cfg(test)]
mod tests {
    use std::error::Error;

    use taiz_domain::{
        BackendCandidate, BackendId, RuntimeGeneration, UpstreamCandidates, UpstreamEndpoint,
        UpstreamGroupId,
    };

    use super::WeightedRoundRobinBalancer;
    use crate::algorithms::LoadBalancingAlgorithm;
    use crate::model::{
        AllEligibleFilter, EligibleCandidates, SelectionInput, WeightedRoundRobinConfig,
    };

    #[test]
    fn smooth_wrr_produces_expected_interleaved_sequence() -> Result<(), Box<dyn Error>> {
        let gid = UpstreamGroupId::new("g-unit-wrr")?;
        let gen1 = RuntimeGeneration::new(1);
        let ep = UpstreamEndpoint::parse("http://127.0.0.1:8080")?;
        let cands = UpstreamCandidates::new(
            gid.clone(),
            gen1,
            vec![
                BackendCandidate::new(BackendId::new("a")?, ep.clone()),
                BackendCandidate::new(BackendId::new("b")?, ep),
            ],
        )?;
        let cfg = WeightedRoundRobinConfig::try_from_pairs([
            (BackendId::new("a")?, 2),
            (BackendId::new("b")?, 1),
        ])?;
        let wrr = WeightedRoundRobinBalancer::new(gid, gen1, cfg);
        let eligible = EligibleCandidates::filter(&cands, &AllEligibleFilter)?;
        let input = SelectionInput::new(&cands);

        assert_eq!(
            wrr.select_from_eligible(&input, &eligible)?.id().as_str(),
            "a"
        );
        assert_eq!(
            wrr.select_from_eligible(&input, &eligible)?.id().as_str(),
            "b"
        );
        assert_eq!(
            wrr.select_from_eligible(&input, &eligible)?.id().as_str(),
            "a"
        );
        Ok(())
    }
}
