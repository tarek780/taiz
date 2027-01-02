//! Peak EWMA latency- and load-aware load-balancing algorithm (`peak-ewma`).
//!
//! Tracks per-backend exponentially weighted moving average latency updated via
//! [`SelectionFeedback`] and selects the eligible backend minimizing
//! `predicted_latency_us * (active_requests + 1)`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use taiz_domain::{BackendCandidate, BackendId, RuntimeGeneration, UpstreamGroupId};

use crate::algorithms::{AlgorithmFactory, LoadBalancingAlgorithm};
use crate::error::LoadBalancerError;
use crate::feedback::{SelectionFeedback, SelectionOutcomeKind};
use crate::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, EligibleCandidates,
    PeakEwmaConfig, RequestKeyRequirement, SelectionInput,
};

const DEFAULT_INITIAL_EWMA_US: u64 = 1_000;

#[derive(Debug, Default, Clone, Copy)]
struct BackendEwmaState {
    ewma_us: u64,
    active: u64,
}

/// Peak EWMA adaptive balancer scoped to `(UpstreamGroupId, RuntimeGeneration)`.
#[derive(Debug)]
pub struct PeakEwmaBalancer {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    decay_bps: u32,
    failure_penalty_us: u64,
    stats: Mutex<BTreeMap<BackendId, BackendEwmaState>>,
    tie_cursor: AtomicU64,
}

impl PeakEwmaBalancer {
    /// Creates a validated [`PeakEwmaBalancer`].
    pub fn new(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: PeakEwmaConfig,
    ) -> Result<Self, LoadBalancerError> {
        if config.decay_bps == 0 || config.decay_bps >= 10_000 {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from("peak-ewma decay_bps must be in 1..=9999"),
            });
        }
        Ok(Self {
            group_id,
            generation,
            decay_bps: config.decay_bps,
            failure_penalty_us: config.failure_penalty_us,
            stats: Mutex::new(BTreeMap::new()),
            tie_cursor: AtomicU64::new(0),
        })
    }

    /// Records a latency observation in microseconds (used internally by `on_feedback` and tests).
    pub fn record_latency_us(&self, backend_id: &BackendId, sample_us: u64) {
        if let Ok(mut map) = self.stats.lock() {
            let entry = map.entry(backend_id.clone()).or_insert(BackendEwmaState {
                ewma_us: sample_us,
                active: 0,
            });
            // Peak EWMA rises immediately on slow samples and decays smoothly on fast ones.
            if sample_us >= entry.ewma_us {
                entry.ewma_us = sample_us;
            } else {
                let old_w = u128::from(self.decay_bps);
                let new_w = 10_000u128 - old_w;
                let blended = (u128::from(entry.ewma_us) * old_w + u128::from(sample_us) * new_w)
                    / 10_000u128;
                entry.ewma_us = blended as u64;
            }
        }
    }

    fn verify_scope(&self, input: &SelectionInput<'_>) -> Result<(), LoadBalancerError> {
        if input.generation() != self.generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("peak-ewma instance is pinned to another generation"),
            });
        }
        if input.group_id() != &self.group_id {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("peak-ewma instance is pinned to another upstream group"),
            });
        }
        Ok(())
    }
}

impl LoadBalancingAlgorithm for PeakEwmaBalancer {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::PEAK_EWMA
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
        let len = slice.len();
        let start = (self.tie_cursor.fetch_add(1, Ordering::Relaxed) as usize) % len;
        let map = self
            .stats
            .lock()
            .map_err(|_| LoadBalancerError::InternalFailure {
                reason: Arc::from("peak-ewma stats lock poisoned"),
                source: None,
            })?;

        let score = |id: &BackendId| -> u128 {
            let st = map.get(id).copied().unwrap_or(BackendEwmaState {
                ewma_us: DEFAULT_INITIAL_EWMA_US,
                active: 0,
            });
            u128::from(st.ewma_us).saturating_mul(u128::from(st.active.saturating_add(1)))
        };

        let mut best_idx = start;
        let mut best_score = score(slice[start].id());

        for offset in 1..len {
            let idx = (start + offset) % len;
            let s = score(slice[idx].id());
            if s < best_score {
                best_score = s;
                best_idx = idx;
            }
        }
        Ok(slice[best_idx].clone())
    }

    fn on_feedback(&self, feedback: &SelectionFeedback) {
        if feedback.generation != self.generation || feedback.group_id != self.group_id {
            return;
        }
        let sample_us = match feedback.outcome {
            SelectionOutcomeKind::Failed | SelectionOutcomeKind::TimedOut => self
                .failure_penalty_us
                .max(feedback.latency.as_micros() as u64),
            SelectionOutcomeKind::Completed => feedback.latency.as_micros() as u64,
            SelectionOutcomeKind::Cancelled | SelectionOutcomeKind::NotExecuted => return,
        };
        self.record_latency_us(&feedback.backend_id, sample_us);
    }
}

/// Static factory registering [`AlgorithmId::PEAK_EWMA`].
#[derive(Debug, Default)]
pub struct PeakEwmaFactory;

impl AlgorithmFactory for PeakEwmaFactory {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::PEAK_EWMA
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
        let cfg = match config {
            AlgorithmConfig::PeakEwma(c) => *c,
            _ => {
                return Err(LoadBalancerError::InvalidConfiguration {
                    reason: Arc::from("peak-ewma factory requires AlgorithmConfig::PeakEwma"),
                });
            }
        };
        Ok(Arc::new(PeakEwmaBalancer::new(group_id, generation, cfg)?))
    }
}
