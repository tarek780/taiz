# Load Balancing Contract v1

**Owner:** Taiz product runtime (`crates/taiz/src/lb/`)  
**Status:** Implemented (`ADR-007`) — Review Required

## 1. Input (`taiz::lb::SelectionInput`)
`SelectionInput<'a>` wraps `&'a UpstreamCandidates` from WP-007 (zero candidate cloning) with optional `request_key: Option<&'a str>`. `SelectionInput::from_resolved(&RouteDecision, &UpstreamCandidates)` enforces matching `UpstreamGroupId` and `RuntimeGeneration`. Contains zero Pingora, Hyper, or Tokio types.

## 2. Result (`taiz::lb::SelectionOutcome`)
Returns the selected `BackendCandidate`, `BackendId`, `AlgorithmId`, `RuntimeGeneration`, and `eligible_count`. `run_algorithm_selection` guarantees the returned candidate matches an eligible `BackendCandidate` by both `BackendId` and `UpstreamEndpoint` (endpoint-only identity is insufficient, and excluded candidates are never restored).

## 3. Algorithm contract & static registry
- `LoadBalancingAlgorithm` defines `id() -> &AlgorithmId`, `requirements() -> AlgorithmRequirements` (`statefulness`, `request_key`), and `select_from_eligible(...)`.
- `AlgorithmFactory` and `AlgorithmRegistry` provide static Rust registration (`AlgorithmRegistry::with_defaults()`, extensible via `register` without editing WP-006 or WP-007).
- Configurations (`AlgorithmConfig`, `BackendWeight`, `WeightedRoundRobinConfig`, `RandomConfig`) are validated upfront before serving requests (`GenerationPolicy::try_new`).

## 4. State ownership & generations
- Stateful instances are scoped to `(RuntimeGeneration, UpstreamGroupId)`. Unrelated groups own separate cursors/locks (`Mutex` per WRR instance, `AtomicU64` per RR instance) and never share a coarse global lock.
- `LoadBalancer` holds an atomic active `ArcSwap<GenerationPolicy>` plus retained older generations, so in-flight requests pinned to generation `N` retain generation `N` algorithms/state while `N+1` starts fresh.
- Within a generation, if eligible candidate membership or order changes (e.g. via WP-009 filtering), RR and WRR reset deterministically for the active eligible slice.

## 5. Initial & deferred algorithms
- **Implemented:** `round-robin` (atomic cyclic), `weighted-round-robin` (Nginx Smooth WRR with positive `NonZeroU32` weights and checked `u32` total weight sum), `random` (unbiased rejection sampling via `RandomSource`; `SystemRandomSource` seeded once from `/dev/urandom` in `std` + atomic SplitMix64, `SeededRandomSource` / custom sources for deterministic tests).
- **Deferred:** `consistent-hash` (until stable request-key/ring contract), Least Connections (until active-connection accounting contract), latency-aware/adaptive (until measurement/staleness contract).

## 6. Eligibility seam (`EligibilityFilter`)
WP-009 owns health and resilience eligibility via `EligibilityFilter::eligible_indices`. `AllEligibleFilter` passes all candidates through zero-copy when WP-009 is not integrated. If filtering leaves zero eligible candidates, selection returns `LoadBalancerError::NoEligibleCandidates` without reviving excluded backends.

## 7. Errors (`LoadBalancerError`, `LoadBalancerErrorCode`)
Typed outcomes cover `EmptyCandidates`, `NoEligibleCandidates`, `UnknownAlgorithm`, `InvalidConfiguration`, `InvalidWeight`, `MissingRequestKey`, `IncompatibleState`, `UnknownUpstreamGroup`, `RandomSourceUnavailable`, and `InternalFailure` without exposing Pingora, Tokio, RNG-crate, I/O, or lock-poisoning types.

## 8. WP-007 bridge
`LoadBalancer` implements `taiz::routing::BackendSelector` cleanly, plugging directly into `RoutedDispatcher<LoadBalancer>`.
