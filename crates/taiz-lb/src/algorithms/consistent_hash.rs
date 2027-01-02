//! Consistent Hashing ring with virtual nodes (`consistent-hash`).
//!
//! Uses deterministic FNV-1a 64-bit hashing over `(backend_id, vnode_index)` and requires
//! [`SelectionInput::request_key`] so identical keys stick to the same backend with minimal
//! remapping when eligible membership changes.

use std::sync::Arc;

use taiz_domain::{BackendCandidate, RuntimeGeneration, UpstreamGroupId};

use crate::algorithms::{AlgorithmFactory, LoadBalancingAlgorithm};
use crate::error::LoadBalancerError;
use crate::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness,
    ConsistentHashConfig, EligibleCandidates, RequestKeyRequirement, SelectionInput,
};

const MAX_VNODES_PER_BACKEND: usize = 4_096;

/// Consistent hash balancer scoped to `(UpstreamGroupId, RuntimeGeneration)`.
#[derive(Debug)]
pub struct ConsistentHashBalancer {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    vnodes_per_backend: usize,
}

impl ConsistentHashBalancer {
    /// Creates a validated [`ConsistentHashBalancer`].
    pub fn new(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: ConsistentHashConfig,
    ) -> Result<Self, LoadBalancerError> {
        if config.vnodes_per_backend == 0 || config.vnodes_per_backend > MAX_VNODES_PER_BACKEND {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from("consistent-hash vnodes_per_backend must be in 1..=4096"),
            });
        }
        Ok(Self {
            group_id,
            generation,
            vnodes_per_backend: config.vnodes_per_backend,
        })
    }

    fn verify_scope(&self, input: &SelectionInput<'_>) -> Result<(), LoadBalancerError> {
        if input.generation() != self.generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("consistent-hash instance is pinned to another generation"),
            });
        }
        if input.group_id() != &self.group_id {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("consistent-hash instance is pinned to another upstream group"),
            });
        }
        Ok(())
    }
}

impl LoadBalancingAlgorithm for ConsistentHashBalancer {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::CONSISTENT_HASH
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::Required,
        }
    }

    fn select_from_eligible(
        &self,
        input: &SelectionInput<'_>,
        eligible: &EligibleCandidates<'_>,
    ) -> Result<BackendCandidate, LoadBalancerError> {
        self.verify_scope(input)?;
        let Some(key) = input.request_key() else {
            return Err(LoadBalancerError::MissingRequestKey {
                algorithm_id: Arc::from(self.id().as_str()),
            });
        };

        let key_hash = fnv1a_64(key.as_bytes());
        let slice: Vec<&BackendCandidate> = eligible.iter().collect();
        if slice.len() == 1 {
            return Ok(slice[0].clone());
        }

        // Highest-hash-above-key (clockwise ring walk) without retaining mutable ring state.
        let mut best_clockwise: Option<(u64, usize)> = None;
        let mut smallest: (u64, usize) = (u64::MAX, 0);

        for (idx, candidate) in slice.iter().enumerate() {
            let id_bytes = candidate.id().as_str().as_bytes();
            for vnode in 0..self.vnodes_per_backend {
                let h = hash_vnode(id_bytes, vnode as u32);
                if h < smallest.0 || (h == smallest.0 && idx < smallest.1) {
                    smallest = (h, idx);
                }
                if h >= key_hash {
                    match best_clockwise {
                        None => best_clockwise = Some((h, idx)),
                        Some((bh, bi)) if h < bh || (h == bh && idx < bi) => {
                            best_clockwise = Some((h, idx));
                        }
                        Some(_) => {}
                    }
                }
            }
        }

        let winner_idx = best_clockwise.unwrap_or(smallest).1;
        Ok(slice[winner_idx].clone())
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

fn hash_vnode(id_bytes: &[u8], vnode: u32) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &b in id_bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(PRIME);
    }
    hash ^= 0xff;
    hash = hash.wrapping_mul(PRIME);
    for b in vnode.to_be_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Static factory registering [`AlgorithmId::CONSISTENT_HASH`].
#[derive(Debug, Default)]
pub struct ConsistentHashFactory;

impl AlgorithmFactory for ConsistentHashFactory {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::CONSISTENT_HASH
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::Required,
        }
    }

    fn create(
        &self,
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError> {
        let ch_cfg = match config {
            AlgorithmConfig::ConsistentHash(c) => *c,
            _ => {
                return Err(LoadBalancerError::InvalidConfiguration {
                    reason: Arc::from(
                        "consistent-hash factory requires AlgorithmConfig::ConsistentHash",
                    ),
                });
            }
        };
        Ok(Arc::new(ConsistentHashBalancer::new(
            group_id, generation, ch_cfg,
        )?))
    }
}
