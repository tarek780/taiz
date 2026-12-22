# ADR-007 Proposal — Load-balancing contracts, deterministic algorithms, state ownership, and std entropy source

- **Status:** Accepted (approved by project owner on 2026-12-20)
- **Work package:** WP-008 — Load Balancing Engine (consuming WP-007 `UpstreamCandidates` and WP-003 `RuntimeGeneration`)

## Context

WP-007 produces canonically ordered, immutable `UpstreamCandidates` for one `(UpstreamGroupId, RuntimeGeneration)` and proposes `taiz::routing::BackendSelector` as the seam between route resolution and backend selection. WP-008 must implement an extensible, engine-neutral load-balancing subsystem supporting Round Robin, Weighted Round Robin, and Random without leaking Pingora, Tokio, Hyper, lock internals, or third-party RNG types, and without inventing health/resilience behavior owned by WP-009.

## Proposed architecture (`taiz::lb`)

1. **Product-owned contracts & static registry**:
   - `AlgorithmId` (validated ASCII token with `ROUND_ROBIN`, `WEIGHTED_ROUND_ROBIN`, `RANDOM`), `AlgorithmRequirements` (`AlgorithmStatefulness`, `RequestKeyRequirement`), `AlgorithmConfig`, `LoadBalancingAlgorithm`, `AlgorithmFactory`, and `AlgorithmRegistry` (static Rust registration).
   - `SelectionInput<'a>` consumes `&'a UpstreamCandidates` directly without cloning snapshots or candidates, with optional `request_key` support for future key-requiring algorithms (`ConsistentHash` explicitly deferred).
   - `SelectionOutcome` returns the selected `BackendCandidate`, `BackendId`, `AlgorithmId`, `RuntimeGeneration`, and optional bounded diagnostics. The engine verifies that every selected candidate belongs to the eligible candidate slice by `BackendId` and `UpstreamEndpoint`.
   - `EligibilityFilter` defines the typed WP-009 seam; `AllEligibleFilter` treats all WP-007 candidates as eligible when WP-009 is absent. If WP-009 filters down to zero candidates, selection fails with `LoadBalancerError::NoEligibleCandidates` without restoring excluded backends.

2. **Algorithm semantics**:
   - **Round Robin (`round-robin`)**: Wait-free `AtomicU64` cursor per `(RuntimeGeneration, UpstreamGroupId)` selecting `eligible[cursor % len]`. If intra-generation candidate membership or order changes (e.g. eligibility filtering), state resets deterministically to index `0`.
   - **Weighted Round Robin (`weighted-round-robin`)**: Smooth Weighted Round Robin (Nginx algorithm) with validated positive `BackendWeight(NonZeroU32)` and checked `u32` total-weight sum (`InvalidWeight` on `0` or sum overflow). Each upstream group instance owns its own `Mutex<WrrState>` (no global lock across groups), holding `i64` `current_weight` counters bounded in `[-total, +total]`. Resets deterministically if eligible candidates change within the generation.
   - **Random (`random`)**: Wait-free `RandomSource` trait using unbiased rejection sampling over `0..eligible.len()`. Deterministic tests inject `SequenceRandomSource` or `SeededRandomSource`. Production uses `SystemRandomSource` backed solely by Rust `std`: reads 16 entropy bytes once from `/dev/urandom` during `SystemRandomSource::try_new()` (returning typed `LoadBalancerError::RandomSourceUnavailable` on failure, never panicking or exposing `std::io::Error`), then advances an atomic SplitMix64 state on each `select()` with zero runtime I/O or extra crate dependencies.

3. **State ownership & generation isolation**:
   - `GenerationPolicy` validates all upstream group algorithm configs upfront before serving requests and builds isolated per-group algorithm instances bound to that `RuntimeGeneration`.
   - `LoadBalancer` holds an atomic `arc_swap::ArcSwap<GenerationPolicy>` active generation pointer plus retained older live generations (`GenerationMismatch` on unconfigured/retired generations), ensuring in-flight generation `N` requests observe generation `N` state/config while generation `N+1` starts with fresh state.
   - `LoadBalancer` implements `taiz::routing::BackendSelector`, bridging cleanly into `RoutedDispatcher` without modifying WP-006 or WP-007.

4. **Explicitly deferred algorithms**:
   - **Consistent Hash**: Deferred until an accepted stable request-key extraction and ring-hash compatibility contract exists.
   - **Least Connections / Latency-aware / Adaptive**: Deferred until accepted connection-accounting and latency-telemetry contracts exist.

## Dependency & security impact

- Zero new Cargo dependencies (`std` + already-approved `arc-swap = "=1.9.5"`, `taiz-domain`).
- Zero `unsafe` code, zero `.unwrap()`/`.expect()` in production paths, zero blocking I/O or DNS on selection hot paths.

## Alternatives considered

1. Adding `rand = "=0.8.8"` or `getrandom = "=0.4.4"` directly to `crates/taiz/Cargo.toml`: Rejected to avoid expanding direct dependency surface and churn in `DEPENDENCY_REGISTRY.md` when `/dev/urandom` initialization + atomic SplitMix64 in `std` satisfies Linux production entropy without runtime syscalls or external RNG error leakage.
2. Global cursor or coarse mutex across all upstream groups: Rejected per WP-008 spec; per-group instances and `ArcSwap` active generation eliminate cross-group contention.
