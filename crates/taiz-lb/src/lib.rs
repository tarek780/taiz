//! Engine-neutral load balancing engine (`WP-008`, refactored & hardened).
//!
//! Zero dependency on Pingora, Hyper, Tokio, or `taiz-resilience`.
//! Provides static algorithm registration, generation-isolated policies,
//! active request reservation leases ([`SelectionLease`]), and post-selection
//! feedback contracts ([`SelectionFeedback`]).

pub mod algorithms;
pub mod error;
pub mod feedback;
pub mod model;
pub mod registry;

pub use algorithms::consistent_hash::{ConsistentHashBalancer, ConsistentHashFactory};
pub use algorithms::ewma::{PeakEwmaBalancer, PeakEwmaFactory};
pub use algorithms::least_requests::{LeastRequestsBalancer, LeastRequestsFactory};
pub use algorithms::p2c::{PowerOfTwoChoicesBalancer, PowerOfTwoChoicesFactory};
pub use algorithms::random::{
    RandomBalancer, RandomFactory, SeededRandomSource, SystemRandomSource,
};
pub use algorithms::round_robin::{RoundRobinBalancer, RoundRobinFactory};
pub use algorithms::weighted_round_robin::{WeightedRoundRobinBalancer, WeightedRoundRobinFactory};
pub use algorithms::{AlgorithmFactory, LoadBalancingAlgorithm};
pub use error::{LoadBalancerError, LoadBalancerErrorCode};
pub use feedback::{
    ActiveRequestTracker, SelectionFailureClass, SelectionFeedback, SelectionLease,
    SelectionOutcomeKind,
};
pub use model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, AllEligibleFilter,
    BackendWeight, ConsistentHashConfig, CustomAlgorithmConfig, EligibilityFilter,
    EligibleCandidates, PeakEwmaConfig, RandomConfig, RandomSource, RandomSourceConfig,
    RequestKeyRequirement, SelectionInput, SelectionOutcome, WeightedRoundRobinConfig,
};
pub use registry::{AlgorithmRegistry, GenerationPolicy, LoadBalancer};
