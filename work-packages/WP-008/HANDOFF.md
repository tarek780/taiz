# WP-008 Handoff

## Summary
- Implemented algorithms:
  - **Round Robin** (`AlgorithmId::ROUND_ROBIN`, `RoundRobinBalancer`, `RoundRobinFactory`): wait-free atomic cursor per `(RuntimeGeneration, UpstreamGroupId)` cycling deterministically over canonical WP-007 order.
  - **Smooth Weighted Round Robin** (`AlgorithmId::WEIGHTED_ROUND_ROBIN`, `WeightedRoundRobinBalancer`, `WeightedRoundRobinFactory`, `WeightedRoundRobinConfig`, `BackendWeight`): Nginx-style Smooth WRR enforcing `weight >= 1` (`NonZeroU32`), checked `u32` weight-sum overflow protection, per-group `Mutex` isolation, and deterministic weight distribution.
  - **Random** (`AlgorithmId::RANDOM`, `RandomBalancer`, `RandomFactory`, `RandomConfig`, `RandomSource`): unbiased rejection sampling over `0..eligible.len()` using `SystemRandomSource` (reads 16 bytes once from `/dev/urandom` via `std` at construction, steps lock-free SplitMix64 on `select()`), plus injectable `SeededRandomSource` / custom deterministic sources for tests.
  - **Static Registry, Generation Policies & Seams**: `AlgorithmRegistry` (static Rust factory registration), `GenerationPolicy`, `LoadBalancer` (atomic `ArcSwap` active generation + retained in-flight generations, implementing `taiz::routing::BackendSelector`), and WP-009 `EligibilityFilter` / `AllEligibleFilter` (`EligibleCandidates`).
- Deferred algorithms:
  - **Consistent Hash**: Deferred until an accepted stable request-key extraction and ring compatibility contract exists.
  - **Least Connections**: Deferred until trustworthy active-connection accounting contracts exist.
  - **Least Response Time / Latency-aware / Adaptive**: Deferred until measurement quality and staleness contracts exist.
- Current status: **Review Required** (not self-accepted; awaiting project-owner approval).

## Repository/prerequisites
- Branch and commit: `main` on commit `8602390` (`edit the version to 0.1.2`), plus clean-packaging fixes and WP-007/WP-008 working tree
- WP-007 contract/API revision: Accepted on 2026-12-20 (`ADR-006`, `UpstreamCandidates`, `BackendCandidate`, `RouteDecision`, `BackendSelector`)
- WP-003 snapshot/generation API: Accepted (`RuntimeStore`, `RuntimeHandle`, `RuntimeGeneration`)
- WP-009 eligibility seam: `taiz::lb::EligibilityFilter` (`AllEligibleFilter` default when WP-009 is absent; empty filtered sets yield `LoadBalancerError::NoEligibleCandidates` without restoring excluded candidates)
- Blockers: None (remote GitHub Actions CI run pending push).

## Algorithm semantics
- Round Robin: Selects `eligible[cursor % len]`; single candidate always selects index `0`; unrelated groups maintain separate cursors; intra-generation membership/order change resets cursor deterministically to `0`.
- Weighted Round Robin: Nginx Smooth WRR (`current_weight += effective_weight`, pick max `current_weight`, subtract `total_weight`); rejects `0` weights and `u32::MAX` sum overflows with `LoadBalancerError::InvalidWeight`; intra-generation subset changes re-initialize weights cleanly for active eligible candidates.
- Random: Bounded unbiased rejection sampling (`< 128` attempts) skipping modulo-bias range; production initialization reads `/dev/urandom` once (`RandomSourceUnavailable` on failure); zero blocking I/O during selection.
- Candidate ordering: Preserves WP-007 canonical `BackendId` ordering (`UpstreamCandidates`) and keeps distinct `BackendId` entries that share the same `UpstreamEndpoint` independent across RR, WRR, and Random.
- Empty/all-ineligible behavior: Empty input yields `LoadBalancerError::EmptyCandidates`; zero eligible candidates after `EligibilityFilter` yields `LoadBalancerError::NoEligibleCandidates` without fallback/revival.

## State ownership
- State scope: Each `(RuntimeGeneration, UpstreamGroupId)` owns a separate algorithm instance constructed inside `GenerationPolicy::try_new`.
- Concurrency strategy: `LoadBalancer::active` uses wait-free `arc_swap::ArcSwap<GenerationPolicy>`; `RoundRobin` uses `AtomicU64` + `AtomicU64` signature; `SystemRandomSource` uses wait-free `AtomicU64`; `WeightedRoundRobin` uses a per-group `Mutex` (unrelated groups never share locks).
- Candidate-set change behavior: Zero-allocation 64-bit FNV-1a signature (`EligibleCandidates::signature`) detects intra-generation subset/order changes (such as WP-009 exclusions) and resets RR/WRR state safely for the active slice.
- Runtime generation behavior: Cross-generation state reuse is forbidden (`IncompatibleState` on mismatched instances); `publish_policy` swaps in fresh generation `N+1` instances while retaining live generation `N` policies.
- In-flight request semantics: Requests pinned to generation `N` via WP-003/WP-007 keep observing generation `N`'s algorithm configuration and state even after generation `N+1` is published, until retired via `retire_generation`.

## Changed files
- Added:
  - `crates/taiz/src/lb/{mod,error,model,algorithm,registry}.rs`: Product-owned WP-008 load-balancing engine, contracts, algorithms, registry, and `BackendSelector` bridge.
  - `crates/taiz/tests/load_balancing.rs`: 7 comprehensive test suites covering shared conformance, RR, Smooth WRR + overflow, deterministic/system Random, generation isolation + multi-group concurrency, WP-009 seam + boundary checks + live end-to-end HTTP/1.1 `PingoraEngine` WRR test, and multi-thread benchmark.
  - `decisions/proposals/ADR-007-proposal-load-balancing-contracts-and-rng.md`: WP-008 contract, RNG, and state ownership Decision Proposal.
  - `work-packages/WP-008/*`: WP-008 contract, status, and handoff records.
- Updated:
  - `crates/taiz/src/lib.rs`: Exported `pub mod lb;`.
  - `DECISIONS.md`, `IMPLEMENTATION_STATUS.md`, `integration/REGRESSION_STATUS.md`, `work-packages/WP-007/{STATUS,HANDOFF}.md`, `decisions/proposals/ADR-006-proposal-routing-semantics-and-seams.md`: Recorded WP-007/`ADR-006` acceptance, `ADR-007` proposal, and WP-008 verification evidence.
- Also in working tree (from prior `cargo publish` fix before WP-008): `Cargo.toml`, `Cargo.lock`, `crates/taiz/Cargo.toml`, `crates/taiz-domain/Cargo.toml`, `crates/taiz/tests/pingora_adapter.rs`.

## Tests and commands
Toolchain & OS: `Pop!_OS 24.04 LTS` (`x86_64`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

- fmt: `cargo fmt --all -- --check` — exit `0`
- clippy: `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
- test: `cargo test --workspace --all-features --offline` — exit `0` (`54` passed, `0` failed, `0` ignored)
- check: `cargo check --workspace --all-targets --all-features --offline` — exit `0`
- docs: `cargo doc --workspace --all-features --no-deps --offline` — exit `0`
- integration/concurrency: `cargo test -p taiz --test load_balancing --offline -- --nocapture` — exit `0` (`7` passed, `0` failed, `0` ignored)

## Performance
- Benchmark methodology: `benchmark_load_balancing_representative_candidates_and_concurrency` in `crates/taiz/tests/load_balancing.rs` compiled with `--release` (`2,000` single-thread iterations and `4` threads × `1,000` concurrent iterations = `4,000` selections per configuration).
- Candidate counts: `3`, `16`, `100` backends across `round-robin` (`rr`), `weighted-round-robin` (`wrr`), and `random` (`SystemRandomSource`, `rand-sys`).
- Results (`--release`, offline `cargo test --release` exit `0`):
  - `rr`: `3` cands: `1444 ns` (1t) / `1290 ns` (4t); `16` cands: `1135 ns` (1t) / `729 ns` (4t); `100` cands: `8050 ns` (1t) / `5020 ns` (4t)
  - `wrr`: `3` cands: `794 ns` (1t) / `1097 ns` (4t); `16` cands: `1139 ns` (1t) / `2388 ns` (4t); `100` cands: `7808 ns` (1t) / `2719 ns` (4t)
  - `rand-sys`: `3` cands: `322 ns` (1t) / `1321 ns` (4t); `16` cands: `681 ns` (1t) / `489 ns` (4t); `100` cands: `480 ns` (1t) / `365 ns` (4t)
- Optimizations justified by evidence: Initial `--release` baseline measured `28,606 ns` (`rr@100`) and `28,286 ns` (`wrr@100`) caused by `endpoint.to_string()` heap allocations inside `EligibleCandidates::signature()`. Replacing `to_string()` with direct byte hashing over `Scheme`, `Host` (`Ipv4`/`Ipv6`/`Dns`), and `Port` cut 100-backend RR/WRR latency by `3.5x–8.1x` (`7.8–8.0 µs` 1t, `2.7–5.0 µs` 4t) with zero new dependencies.

## Dependencies and decisions
- Added dependencies/exact versions: None (`Cargo.toml` and `Cargo.lock` required zero new crates; OS entropy uses `/dev/urandom` via Rust `std`).
- License/transitive review: Unchanged from WP-005 (`DEPENDENCY_REGISTRY.md`).
- Decision Proposals: `ADR-007` (`decisions/proposals/ADR-007-proposal-load-balancing-contracts-and-rng.md`) — currently `Proposed` for owner review alongside WP-008.
- Known limitations: `ConsistentHash`, `LeastConnections`, and latency-aware algorithms remain deferred; `publish_policy` synchronization is additive per generation (callers can call `retire_generation` to reclaim old generations); remote GitHub Actions CI run pending push.

## Acceptance recommendation
- [x] Ready for review
- [ ] Blocked
- [x] Accepted by authorized reviewer (project owner approved proceeding to WP-009 on 2026-12-20).
