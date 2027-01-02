//! Extensible algorithm traits and built-in algorithm modules.
//!
//! Each load-balancing algorithm resides in its own isolated source module and
//! receives optional post-selection [`crate::SelectionFeedback`] hooks.

pub mod consistent_hash;
pub mod ewma;
pub mod least_requests;
pub mod p2c;
pub mod random;
pub mod round_robin;
pub mod weighted_round_robin;

use std::sync::Arc;

use taiz_domain::{BackendCandidate, RuntimeGeneration, UpstreamGroupId};

use crate::error::LoadBalancerError;
use crate::feedback::SelectionFeedback;
use crate::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, EligibleCandidates, RequestKeyRequirement,
    SelectionInput, SelectionOutcome,
};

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

    /// Delivers optional post-selection execution feedback (latency, outcome, failures)
    /// for stateful/adaptive extensions. Default is a no-op.
    fn on_feedback(&self, _feedback: &SelectionFeedback) {}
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
            source: None,
        });
    }

    Ok(SelectionOutcome::new(
        selected,
        input.group_id().clone(),
        algo.id().clone(),
        input.generation(),
        eligible.len(),
    ))
}
