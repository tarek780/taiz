//! Deterministic cyclic Round Robin load-balancing algorithm (`round-robin`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use taiz_domain::{BackendCandidate, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::SharedErrorSource;

use crate::algorithms::{AlgorithmFactory, LoadBalancingAlgorithm};
use crate::error::LoadBalancerError;
use crate::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, EligibleCandidates,
    RequestKeyRequirement, SelectionInput,
};

/// Deterministic cyclic Round Robin balancer scoped to one `(UpstreamGroupId, RuntimeGeneration)`.
///
/// Uses a wait-free atomic cursor on fast paths and resets deterministically to index `0`
/// if the active eligible candidate signature changes within the same generation.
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
                    source: None,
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
                    .map_err(|err| LoadBalancerError::InternalFailure {
                        reason: Arc::from("round-robin state lock poisoned"),
                        source: Some(SharedErrorSource::new(std::io::Error::other(
                            err.to_string(),
                        ))),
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

        tracing::trace!(
            subsystem = "load_balancing",
            algorithm = "round-robin",
            group_id = %self.group_id,
            generation = self.generation.value(),
            selected_index = idx,
            "round-robin selected candidate"
        );

        eligible
            .get(idx)
            .cloned()
            .ok_or_else(|| LoadBalancerError::InternalFailure {
                reason: Arc::from("round-robin index out of bounds"),
                source: None,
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

#[cfg(test)]
mod tests {
    use std::error::Error;

    use taiz_domain::{
        BackendCandidate, BackendId, RuntimeGeneration, UpstreamCandidates, UpstreamEndpoint,
        UpstreamGroupId,
    };

    use super::RoundRobinBalancer;
    use crate::algorithms::LoadBalancingAlgorithm;
    use crate::model::{AllEligibleFilter, EligibleCandidates, SelectionInput};

    #[test]
    fn cycles_deterministically_through_ordered_candidates() -> Result<(), Box<dyn Error>> {
        let gid = UpstreamGroupId::new("g-unit-rr")?;
        let gen1 = RuntimeGeneration::new(1);
        let ep = UpstreamEndpoint::parse("http://127.0.0.1:8080")?;
        let cands = UpstreamCandidates::new(
            gid.clone(),
            gen1,
            vec![
                BackendCandidate::new(BackendId::new("b2")?, ep.clone()),
                BackendCandidate::new(BackendId::new("b1")?, ep),
            ],
        )?;
        let rr = RoundRobinBalancer::new(gid, gen1);
        let eligible = EligibleCandidates::filter(&cands, &AllEligibleFilter)?;
        let input = SelectionInput::new(&cands);

        assert_eq!(
            rr.select_from_eligible(&input, &eligible)?.id().as_str(),
            "b1"
        );
        assert_eq!(
            rr.select_from_eligible(&input, &eligible)?.id().as_str(),
            "b2"
        );
        assert_eq!(
            rr.select_from_eligible(&input, &eligible)?.id().as_str(),
            "b1"
        );
        Ok(())
    }
}
