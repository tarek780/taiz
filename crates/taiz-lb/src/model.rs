//! Engine-neutral load-balancing inputs, configurations, outcomes, and eligibility contracts.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;

use taiz_domain::{
    BackendCandidate, BackendId, Host, RuntimeGeneration, Scheme, UpstreamCandidates,
    UpstreamGroupId,
};
use taiz_observability::CorrelationContext;

use crate::error::LoadBalancerError;

const MAX_ALGORITHM_ID_LEN: usize = 64;

#[derive(Debug, Clone)]
enum AlgorithmIdRepr {
    Static(&'static str),
    Shared(Arc<str>),
}

impl AlgorithmIdRepr {
    fn as_str(&self) -> &str {
        match self {
            Self::Static(s) => s,
            Self::Shared(s) => s,
        }
    }
}

/// Validated load-balancing algorithm identifier (for example `"round-robin"`).
#[derive(Clone)]
pub struct AlgorithmId(AlgorithmIdRepr);

impl AlgorithmId {
    /// Deterministic cyclic selection across ordered candidates.
    pub const ROUND_ROBIN: Self = Self(AlgorithmIdRepr::Static("round-robin"));
    /// Smooth Weighted Round Robin honoring positive per-backend weights.
    pub const WEIGHTED_ROUND_ROBIN: Self = Self(AlgorithmIdRepr::Static("weighted-round-robin"));
    /// Uniform random selection over eligible candidates.
    pub const RANDOM: Self = Self(AlgorithmIdRepr::Static("random"));
    /// Selects the eligible backend with the fewest active in-flight request reservations.
    pub const LEAST_REQUESTS: Self = Self(AlgorithmIdRepr::Static("least-requests"));
    /// Power of Two Choices (P2C) selecting the less-loaded of two random eligible backends.
    pub const POWER_OF_TWO_CHOICES: Self = Self(AlgorithmIdRepr::Static("power-of-two-choices"));
    /// Consistent hashing ring with virtual nodes for sticky key affinity.
    pub const CONSISTENT_HASH: Self = Self(AlgorithmIdRepr::Static("consistent-hash"));
    /// Peak EWMA latency- and load-aware adaptive selection.
    pub const PEAK_EWMA: Self = Self(AlgorithmIdRepr::Static("peak-ewma"));

    /// Validates an algorithm identifier (`1..=64` lowercase ASCII letters, digits, `'-'`, `'_'`).
    pub fn new(raw: impl AsRef<str>) -> Result<Self, LoadBalancerError> {
        let token = raw.as_ref();
        if token.is_empty() || token.len() > MAX_ALGORITHM_ID_LEN {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from("algorithm ID length must be 1..=64 bytes"),
            });
        }
        let Some(first) = token.bytes().next() else {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from("algorithm ID must not be empty"),
            });
        };
        if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from("algorithm ID must start with a lowercase ASCII letter or digit"),
            });
        }
        if !token
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
        {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from(
                    "algorithm ID may contain only lowercase ASCII letters, digits, '-', and '_'",
                ),
            });
        }

        let repr = match token {
            "round-robin" => AlgorithmIdRepr::Static("round-robin"),
            "weighted-round-robin" => AlgorithmIdRepr::Static("weighted-round-robin"),
            "random" => AlgorithmIdRepr::Static("random"),
            "least-requests" => AlgorithmIdRepr::Static("least-requests"),
            "power-of-two-choices" => AlgorithmIdRepr::Static("power-of-two-choices"),
            "consistent-hash" => AlgorithmIdRepr::Static("consistent-hash"),
            "peak-ewma" => AlgorithmIdRepr::Static("peak-ewma"),
            other => AlgorithmIdRepr::Shared(Arc::from(other)),
        };
        Ok(Self(repr))
    }

    /// Returns the algorithm identifier string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for AlgorithmId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("AlgorithmId").field(&self.as_str()).finish()
    }
}

impl fmt::Display for AlgorithmId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq for AlgorithmId {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for AlgorithmId {}

impl PartialOrd for AlgorithmId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for AlgorithmId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl std::hash::Hash for AlgorithmId {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

/// Declares whether an algorithm maintains mutable selection state across requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlgorithmStatefulness {
    /// No persistent mutable state is mutated across requests.
    Stateless,
    /// Per-upstream-group / per-generation selection state is maintained.
    Stateful,
}

/// Declares whether an algorithm depends on a per-request key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RequestKeyRequirement {
    /// No request key is needed.
    None,
    /// Request key is used if provided.
    Optional,
    /// Selection fails with `MissingRequestKey` if no key is provided.
    Required,
}

/// Capability and input requirements declared by each load-balancing algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AlgorithmRequirements {
    /// Whether selection mutates per-group algorithm state.
    pub statefulness: AlgorithmStatefulness,
    /// Request key requirement for selection.
    pub request_key: RequestKeyRequirement,
}

/// Strictly positive backend weight (`1..=u32::MAX`) used by Weighted Round Robin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BackendWeight(NonZeroU32);

impl BackendWeight {
    /// Default unit weight (`1`).
    pub const ONE: Self = match NonZeroU32::new(1) {
        Some(v) => Self(v),
        None => unreachable!(),
    };

    /// Validates a positive weight (`0` is rejected with [`LoadBalancerError::InvalidWeight`]).
    pub fn new(weight: u32) -> Result<Self, LoadBalancerError> {
        NonZeroU32::new(weight)
            .map(Self)
            .ok_or_else(|| LoadBalancerError::InvalidWeight {
                backend_id: None,
                reason: Arc::from("backend weight must be >= 1"),
            })
    }

    /// Returns the numeric positive weight.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

/// Validated configuration for Smooth Weighted Round Robin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeightedRoundRobinConfig {
    weights: BTreeMap<BackendId, BackendWeight>,
    default_weight: Option<BackendWeight>,
}

impl WeightedRoundRobinConfig {
    /// Constructs a validated weighted configuration from `(BackendId, u32)` entries.
    pub fn try_from_pairs(
        entries: impl IntoIterator<Item = (BackendId, u32)>,
    ) -> Result<Self, LoadBalancerError> {
        let mut weights = BTreeMap::new();
        for (id, raw_weight) in entries {
            let weight = BackendWeight::new(raw_weight).map_err(|err| match err {
                LoadBalancerError::InvalidWeight { reason, .. } => {
                    LoadBalancerError::InvalidWeight {
                        backend_id: Some(id.clone()),
                        reason,
                    }
                }
                other => other,
            })?;
            if weights.insert(id.clone(), weight).is_some() {
                return Err(LoadBalancerError::InvalidConfiguration {
                    reason: Arc::from(format!("duplicate weight entry for backend '{id}'")),
                });
            }
        }
        Self::new(weights, None)
    }

    /// Constructs a validated weighted configuration from validated [`BackendWeight`] values.
    pub fn new(
        weights: BTreeMap<BackendId, BackendWeight>,
        default_weight: Option<BackendWeight>,
    ) -> Result<Self, LoadBalancerError> {
        if weights.is_empty() && default_weight.is_none() {
            return Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from(
                    "weighted round robin requires at least one backend weight or default_weight",
                ),
            });
        }

        let mut total: u32 = 0;
        for (id, weight) in &weights {
            total = total.checked_add(weight.get()).ok_or_else(|| {
                LoadBalancerError::InvalidWeight {
                    backend_id: Some(id.clone()),
                    reason: Arc::from("configured backend weight sum overflows u32::MAX"),
                }
            })?;
        }

        Ok(Self {
            weights,
            default_weight,
        })
    }

    /// Attaches a fallback positive weight for backends not explicitly listed in `weights`.
    #[must_use]
    pub const fn with_default_weight(mut self, default_weight: BackendWeight) -> Self {
        self.default_weight = Some(default_weight);
        self
    }

    /// Returns the explicit per-backend weights map.
    #[must_use]
    pub const fn weights(&self) -> &BTreeMap<BackendId, BackendWeight> {
        &self.weights
    }

    /// Returns the optional fallback weight for unlisted backends.
    #[must_use]
    pub const fn default_weight(&self) -> Option<BackendWeight> {
        self.default_weight
    }

    /// Resolves and validates checked weights for the ordered candidate slice.
    pub fn resolve_for_candidates(
        &self,
        candidates: &[BackendCandidate],
    ) -> Result<(Vec<u32>, u32), LoadBalancerError> {
        let mut resolved = Vec::with_capacity(candidates.len());
        let mut total: u32 = 0;
        for candidate in candidates {
            let weight = self
                .weights
                .get(candidate.id())
                .copied()
                .or(self.default_weight)
                .ok_or_else(|| LoadBalancerError::InvalidConfiguration {
                    reason: Arc::from(format!(
                        "missing weight configuration for backend '{}'",
                        candidate.id()
                    )),
                })?;
            total = total.checked_add(weight.get()).ok_or_else(|| {
                LoadBalancerError::InvalidWeight {
                    backend_id: Some(candidate.id().clone()),
                    reason: Arc::from("active candidate weight sum overflows u32::MAX"),
                }
            })?;
            resolved.push(weight.get());
        }
        Ok((resolved, total))
    }
}

/// Product-owned entropy source abstraction for [`AlgorithmId::RANDOM`].
pub trait RandomSource: Send + Sync {
    /// Produces the next 64-bit pseudo-random or OS-seeded unsigned integer.
    fn next_u64(&self) -> Result<u64, LoadBalancerError>;
}

/// Selects between production OS entropy and an injected custom/deterministic [`RandomSource`].
#[derive(Clone)]
pub enum RandomSourceConfig {
    /// Use production `SystemRandomSource::try_new()` seeded from OS entropy.
    System,
    /// Use an explicit caller-supplied [`RandomSource`] (for deterministic tests).
    Custom(Arc<dyn RandomSource>),
}

impl fmt::Debug for RandomSourceConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System => f.write_str("RandomSourceConfig::System"),
            Self::Custom(_) => f.write_str("RandomSourceConfig::Custom(..)"),
        }
    }
}

/// Configuration for the Random load-balancing algorithm.
#[derive(Debug, Clone)]
pub struct RandomConfig {
    source: RandomSourceConfig,
}

impl RandomConfig {
    /// Creates a production random configuration backed by OS entropy.
    #[must_use]
    pub const fn system() -> Self {
        Self {
            source: RandomSourceConfig::System,
        }
    }

    /// Creates a deterministic/custom random configuration wrapping `source`.
    #[must_use]
    pub fn with_source(source: Arc<dyn RandomSource>) -> Self {
        Self {
            source: RandomSourceConfig::Custom(source),
        }
    }

    /// Returns the configured random source mode.
    #[must_use]
    pub const fn source(&self) -> &RandomSourceConfig {
        &self.source
    }
}

impl Default for RandomConfig {
    fn default() -> Self {
        Self::system()
    }
}

/// Validated typed parameters for custom statically registered algorithms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomAlgorithmConfig {
    id: AlgorithmId,
    params: BTreeMap<String, String>,
}

impl CustomAlgorithmConfig {
    /// Creates a custom algorithm configuration with deterministic parameter ordering.
    #[must_use]
    pub fn new(id: AlgorithmId, params: BTreeMap<String, String>) -> Self {
        Self { id, params }
    }

    /// Returns the custom algorithm identifier.
    #[must_use]
    pub const fn id(&self) -> &AlgorithmId {
        &self.id
    }

    /// Returns custom configuration parameters.
    #[must_use]
    pub const fn params(&self) -> &BTreeMap<String, String> {
        &self.params
    }
}

/// Validated configuration for Consistent Hashing ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsistentHashConfig {
    /// Virtual nodes placed on the ring per backend (`1..=4096`).
    pub vnodes_per_backend: usize,
}

impl Default for ConsistentHashConfig {
    fn default() -> Self {
        Self {
            vnodes_per_backend: 128,
        }
    }
}

/// Validated configuration for Peak EWMA latency-aware selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeakEwmaConfig {
    /// Decay factor in basis points (`1..=9999`, higher = slower decay). Default `8000` (0.8).
    pub decay_bps: u32,
    /// Penalty latency (microseconds) applied on upstream failure feedback.
    pub failure_penalty_us: u64,
}

impl Default for PeakEwmaConfig {
    fn default() -> Self {
        Self {
            decay_bps: 8_000,
            failure_penalty_us: 250_000,
        }
    }
}

/// Validated configuration union consumed by [`crate::AlgorithmRegistry`].
#[derive(Debug, Clone)]
pub enum AlgorithmConfig {
    /// Cyclic deterministic Round Robin.
    RoundRobin,
    /// Nginx-style Smooth Weighted Round Robin.
    WeightedRoundRobin(WeightedRoundRobinConfig),
    /// Uniform random selection.
    Random(RandomConfig),
    /// Least in-flight active requests.
    LeastRequests,
    /// Power of Two Choices using the configured [`RandomSource`].
    PowerOfTwoChoices(RandomConfig),
    /// Consistent hash ring requiring `SelectionInput::request_key`.
    ConsistentHash(ConsistentHashConfig),
    /// Peak EWMA latency- and load-aware balancer.
    PeakEwma(PeakEwmaConfig),
    /// Custom statically registered algorithm.
    Custom(CustomAlgorithmConfig),
}

impl AlgorithmConfig {
    /// Returns the [`AlgorithmId`] targeted by this configuration.
    #[must_use]
    pub const fn algorithm_id(&self) -> &AlgorithmId {
        match self {
            Self::RoundRobin => &AlgorithmId::ROUND_ROBIN,
            Self::WeightedRoundRobin(_) => &AlgorithmId::WEIGHTED_ROUND_ROBIN,
            Self::Random(_) => &AlgorithmId::RANDOM,
            Self::LeastRequests => &AlgorithmId::LEAST_REQUESTS,
            Self::PowerOfTwoChoices(_) => &AlgorithmId::POWER_OF_TWO_CHOICES,
            Self::ConsistentHash(_) => &AlgorithmId::CONSISTENT_HASH,
            Self::PeakEwma(_) => &AlgorithmId::PEAK_EWMA,
            Self::Custom(cfg) => cfg.id(),
        }
    }
}

/// Narrow typed eligibility filtering seam consumed by load balancing without coupling
/// `taiz-lb` directly to `taiz-resilience`.
pub trait EligibilityFilter: Send + Sync {
    /// Returns `true` when this filter selects all candidates unchanged without allocation.
    fn is_passthrough(&self) -> bool {
        false
    }

    /// Returns zero-based indices into `candidates` identifying eligible backends.
    fn eligible_indices(
        &self,
        group_id: &UpstreamGroupId,
        generation: RuntimeGeneration,
        candidates: &[BackendCandidate],
    ) -> Result<Vec<usize>, LoadBalancerError>;
}

/// Default pass-through filter used when no external eligibility policy narrows candidates.
#[derive(Debug, Clone, Copy, Default)]
pub struct AllEligibleFilter;

impl EligibilityFilter for AllEligibleFilter {
    fn is_passthrough(&self) -> bool {
        true
    }

    fn eligible_indices(
        &self,
        _group_id: &UpstreamGroupId,
        _generation: RuntimeGeneration,
        candidates: &[BackendCandidate],
    ) -> Result<Vec<usize>, LoadBalancerError> {
        Ok((0..candidates.len()).collect())
    }
}

/// Immutable, validated view of selectable candidates produced after eligibility checks.
#[derive(Debug, Clone)]
pub enum EligibleCandidates<'a> {
    /// Unfiltered candidate slice.
    All(&'a UpstreamCandidates),
    /// Non-empty subset of indices into `source` validated against duplicates/out-of-bounds.
    Subset {
        /// Underlying domain candidate collection.
        source: &'a UpstreamCandidates,
        /// Non-empty ordered list of unique valid indices into `source.candidates()`.
        indices: Vec<usize>,
    },
}

impl<'a> EligibleCandidates<'a> {
    /// Applies `filter` to `source` without reviving excluded candidates.
    pub fn filter(
        source: &'a UpstreamCandidates,
        filter: &dyn EligibilityFilter,
    ) -> Result<Self, LoadBalancerError> {
        let slice = source.candidates();
        if slice.is_empty() {
            return Err(LoadBalancerError::EmptyCandidates {
                group_id: source.group_id().clone(),
                generation: source.generation(),
            });
        }
        if filter.is_passthrough() {
            return Ok(Self::All(source));
        }

        let raw_indices = filter.eligible_indices(source.group_id(), source.generation(), slice)?;
        if raw_indices.is_empty() {
            return Err(LoadBalancerError::NoEligibleCandidates {
                group_id: source.group_id().clone(),
                generation: source.generation(),
            });
        }

        let mut seen = vec![false; slice.len()];
        let mut validated = Vec::with_capacity(raw_indices.len());
        for idx in raw_indices {
            let Some(slot) = seen.get_mut(idx) else {
                return Err(LoadBalancerError::InternalFailure {
                    reason: Arc::from("eligibility filter returned out-of-bounds candidate index"),
                    source: None,
                });
            };
            if *slot {
                return Err(LoadBalancerError::InternalFailure {
                    reason: Arc::from("eligibility filter returned duplicate candidate index"),
                    source: None,
                });
            }
            *slot = true;
            validated.push(idx);
        }

        Ok(Self::Subset {
            source,
            indices: validated,
        })
    }

    /// Returns the upstream group identifier.
    #[must_use]
    pub const fn group_id(&self) -> &UpstreamGroupId {
        match self {
            Self::All(s) | Self::Subset { source: s, .. } => s.group_id(),
        }
    }

    /// Returns the pinned runtime generation.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        match self {
            Self::All(s) | Self::Subset { source: s, .. } => s.generation(),
        }
    }

    /// Returns the number of eligible candidates.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::All(s) => s.len(),
            Self::Subset { indices, .. } => indices.len(),
        }
    }

    /// Returns `true` when zero eligible candidates exist.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Materializes eligible candidate reference at `pos`.
    #[must_use]
    pub fn get(&self, pos: usize) -> Option<&'a BackendCandidate> {
        match self {
            Self::All(s) => s.candidates().get(pos),
            Self::Subset { source, indices } => {
                indices.get(pos).and_then(|&i| source.candidates().get(i))
            }
        }
    }

    /// Iterates over eligible candidates in stable order.
    pub fn iter(&self) -> impl Iterator<Item = &'a BackendCandidate> + '_ {
        (0..self.len()).filter_map(move |i| self.get(i))
    }

    /// Computes a compact 64-bit deterministic signature over eligible `(BackendId, Endpoint)` order
    /// with zero heap allocation.
    #[must_use]
    pub fn signature(&self) -> u64 {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        fnv_u64(&mut h, self.len() as u64);
        for candidate in self.iter() {
            fnv_bytes(&mut h, candidate.id().as_str().as_bytes());
            fnv_bytes(&mut h, &[0xFF]);
            let ep = candidate.endpoint();
            let scheme_tag = match ep.scheme() {
                Scheme::Http => 1_u8,
                Scheme::Https => 2_u8,
            };
            fnv_bytes(&mut h, &[scheme_tag]);
            match ep.host() {
                Host::Ipv4(v4) => {
                    fnv_bytes(&mut h, &[4]);
                    fnv_bytes(&mut h, &v4.octets());
                }
                Host::Ipv6(v6) => {
                    fnv_bytes(&mut h, &[6]);
                    fnv_bytes(&mut h, &v6.octets());
                }
                Host::Dns(dns) => {
                    fnv_bytes(&mut h, &[9]);
                    fnv_bytes(&mut h, dns.as_str().as_bytes());
                }
            }
            fnv_u64(&mut h, u64::from(ep.port().get()));
            fnv_bytes(&mut h, &[0xFE]);
        }
        h
    }
}

fn fnv_bytes(state: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *state ^= u64::from(b);
        *state = state.wrapping_mul(0x0100_0000_01B3);
    }
}

fn fnv_u64(state: &mut u64, val: u64) {
    fnv_bytes(state, &val.to_le_bytes());
}

/// Engine-neutral selection input passed into WP-008 algorithms.
#[derive(Debug, Clone)]
pub struct SelectionInput<'a> {
    candidates: &'a UpstreamCandidates,
    request_key: Option<&'a str>,
    correlation: Option<&'a CorrelationContext>,
}

impl<'a> SelectionInput<'a> {
    /// Creates selection input directly from immutable [`UpstreamCandidates`].
    #[must_use]
    pub const fn new(candidates: &'a UpstreamCandidates) -> Self {
        Self {
            candidates,
            request_key: None,
            correlation: None,
        }
    }

    /// Attaches an optional per-request key for algorithms requiring or supporting one.
    #[must_use]
    pub const fn with_request_key(mut self, key: &'a str) -> Self {
        self.request_key = Some(key);
        self
    }

    /// Attaches a request correlation context for structured tracing and feedback linkage.
    #[must_use]
    pub const fn with_correlation(mut self, correlation: &'a CorrelationContext) -> Self {
        self.correlation = Some(correlation);
        self
    }

    /// Returns the underlying immutable candidate collection.
    #[must_use]
    pub const fn candidates(&self) -> &'a UpstreamCandidates {
        self.candidates
    }

    /// Returns the upstream group identity.
    #[must_use]
    pub const fn group_id(&self) -> &UpstreamGroupId {
        self.candidates.group_id()
    }

    /// Returns the pinned runtime generation.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.candidates.generation()
    }

    /// Returns the optional request key, if provided.
    #[must_use]
    pub const fn request_key(&self) -> Option<&'a str> {
        self.request_key
    }

    /// Returns the optional correlation context, if attached.
    #[must_use]
    pub const fn correlation(&self) -> Option<&'a CorrelationContext> {
        self.correlation
    }
}

/// Typed load-balancing selection outcome containing candidate membership and algorithm identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionOutcome {
    candidate: BackendCandidate,
    group_id: UpstreamGroupId,
    algorithm_id: AlgorithmId,
    generation: RuntimeGeneration,
    eligible_count: usize,
}

impl SelectionOutcome {
    /// Creates a selection outcome for a verified eligible candidate.
    #[must_use]
    pub const fn new(
        candidate: BackendCandidate,
        group_id: UpstreamGroupId,
        algorithm_id: AlgorithmId,
        generation: RuntimeGeneration,
        eligible_count: usize,
    ) -> Self {
        Self {
            candidate,
            group_id,
            algorithm_id,
            generation,
            eligible_count,
        }
    }

    /// Returns the upstream group identifier evaluated during selection.
    #[must_use]
    pub const fn group_id(&self) -> &UpstreamGroupId {
        &self.group_id
    }

    /// Returns the selected [`BackendId`].
    #[must_use]
    pub const fn backend_id(&self) -> &BackendId {
        self.candidate.id()
    }

    /// Returns the selected [`BackendCandidate`].
    #[must_use]
    pub const fn candidate(&self) -> &BackendCandidate {
        &self.candidate
    }

    /// Consumes this outcome into the selected [`BackendCandidate`].
    #[must_use]
    pub fn into_candidate(self) -> BackendCandidate {
        self.candidate
    }

    /// Returns the algorithm identifier that performed the selection.
    #[must_use]
    pub const fn algorithm_id(&self) -> &AlgorithmId {
        &self.algorithm_id
    }

    /// Returns the pinned runtime generation observed during selection.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.generation
    }

    /// Returns the number of eligible candidates considered.
    #[must_use]
    pub const fn eligible_count(&self) -> usize {
        self.eligible_count
    }
}
