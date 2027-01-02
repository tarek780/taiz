//! Least Requests load-balancing algorithm (`least-requests`).
//!
//! Picks the eligible backend with the fewest active in-flight requests, breaking ties
//! with a rotating atomic cursor so equal-load backends receive balanced traffic.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use taiz_domain::{BackendCandidate, BackendId, RuntimeGeneration, UpstreamGroupId};

use crate::algorithms::{AlgorithmFactory, LoadBalancingAlgorithm};
use crate::error::LoadBalancerError;
use crate::feedback::SelectionFeedback;
use crate::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, EligibleCandidates,
    RequestKeyRequirement, SelectionInput,
};

/// Least Requests balancer scoped to `(UpstreamGroupId, RuntimeGeneration)`.
#[derive(Debug)]
pub struct LeastRequestsBalancer {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    active: Mutex<BTreeMap<BackendId, u64>>,
    tie_cursor: AtomicU64,
}

impl LeastRequestsBalancer {
    /// Creates an isolated [`LeastRequestsBalancer`].
    #[must_use]
    pub const fn new(group_id: UpstreamGroupId, generation: RuntimeGeneration) -> Self {
        Self {
            group_id,
            generation,
            active: Mutex::new(BTreeMap::new()),
            tie_cursor: AtomicU64::new(0),
        }
    }

    /// Manually sets or updates the active request count for `backend_id` (useful for
    /// external trackers or deterministic tests).
    pub fn set_active_requests(&self, backend_id: BackendId, count: u64) {
        if let Ok(mut map) = self.active.lock() {
            if count == 0 {
                map.remove(&backend_id);
            } else {
                map.insert(backend_id, count);
            }
        }
    }

    /// Increments the active count for `backend_id`.
    pub fn acquire_slot(&self, backend_id: &BackendId) {
        if let Ok(mut map) = self.active.lock() {
            let entry = map.entry(backend_id.clone()).or_insert(0);
            *entry = entry.saturating_add(1);
        }
    }

    /// Decrements the active count for `backend_id` (saturating at `0`).
    pub fn release_slot(&self, backend_id: &BackendId) {
        if let Ok(mut map) = self.active.lock()
            && let Some(entry) = map.get_mut(backend_id)
        {
            *entry = entry.saturating_sub(1);
            if *entry == 0 {
                map.remove(backend_id);
            }
        }
    }

    fn verify_scope(&self, input: &SelectionInput<'_>) -> Result<(), LoadBalancerError> {
        if input.generation() != self.generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("least-requests instance is pinned to another generation"),
            });
        }
        if input.group_id() != &self.group_id {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("least-requests instance is pinned to another upstream group"),
            });
        }
        Ok(())
    }
}

impl LoadBalancingAlgorithm for LeastRequestsBalancer {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::LEAST_REQUESTS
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
        let start = (self.tie_cursor.fetch_add(1, Ordering::Relaxed) as usize) % len;
        let active_map = self
            .active
            .lock()
            .map_err(|_| LoadBalancerError::InternalFailure {
                reason: Arc::from("least-requests active map lock poisoned"),
                source: None,
            })?;

        let slice: Vec<&BackendCandidate> = eligible.iter().collect();
        let mut best_idx = start;
        let mut best_load = active_map.get(slice[start].id()).copied().unwrap_or(0);

        for offset in 1..len {
            let idx = (start + offset) % len;
            let load = active_map.get(slice[idx].id()).copied().unwrap_or(0);
            if load < best_load {
                best_load = load;
                best_idx = idx;
            }
        }
        Ok(slice[best_idx].clone())
    }

    fn on_feedback(&self, feedback: &SelectionFeedback) {
        if feedback.generation == self.generation && feedback.group_id == self.group_id {
            self.release_slot(&feedback.backend_id);
        }
    }
}

/// Static factory registering [`AlgorithmId::LEAST_REQUESTS`].
#[derive(Debug, Default)]
pub struct LeastRequestsFactory;

impl AlgorithmFactory for LeastRequestsFactory {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::LEAST_REQUESTS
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
        if !matches!(config, AlgorithmConfig::LeastRequests) {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from("least-requests factory requires AlgorithmConfig::LeastRequests"),
            });
        }
        Ok(Arc::new(LeastRequestsBalancer::new(group_id, generation)))
    }
}
