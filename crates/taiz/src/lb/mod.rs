//! Product-owned, engine-neutral load balancing engine (`load-balancing-v1`).
//!
//! Consumes immutable [`crate::routing::UpstreamCandidates`] from WP-007 and selects
//! a single backend candidate using statically registered algorithms (`round-robin`,
//! `weighted-round-robin`, `random`) with isolated per-group and per-generation state.
//! Health/resilience eligibility belongs to WP-009 via [`EligibilityFilter`].

mod algorithm;
mod error;
mod model;
mod registry;

pub use algorithm::{
    AlgorithmFactory, LoadBalancingAlgorithm, RandomBalancer, RandomFactory, RoundRobinBalancer,
    RoundRobinFactory, WeightedRoundRobinBalancer, WeightedRoundRobinFactory,
};
pub use error::{LoadBalancerError, LoadBalancerErrorCode};
pub use model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, AllEligibleFilter,
    BackendWeight, CustomAlgorithmConfig, EligibilityFilter, EligibleCandidates, RandomConfig,
    RandomSource, RandomSourceConfig, RequestKeyRequirement, SeededRandomSource, SelectionInput,
    SelectionOutcome, SystemRandomSource, WeightedRoundRobinConfig,
};
pub use registry::{AlgorithmRegistry, GenerationPolicy, LoadBalancer};
