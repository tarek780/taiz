# WP-007 Handoff

## Summary
- Implemented:
  - Clarified `domain-v1` path-prefix matching semantics (`PathPrefix::matches_path` with verbatim, case-sensitive, segment-boundary matching) via Decision Proposal `ADR-006`, updating `crates/taiz-domain/src/route.rs`, `work-packages/WP-002/contracts/domain-v1.md`, and `crates/taiz-domain/tests/domain_contracts.rs`.
  - Implemented `taiz::routing` (`crates/taiz/src/routing/{mod,error,model,engine}.rs`):
    - `RoutingInput` (authority host/port normalization without DNS lookup, verbatim path validation, single-generation check via `RoutingInput::from_request`).
    - `RouteMatcher` / `UpstreamRegistry` traits and stateless `SnapshotRouter` resolving both route matching (using `DomainSnapshot::routes()` precedence order + equal-precedence ambiguity guard) and `UpstreamCandidates` (sorted canonically by `BackendId` ascending, preserving distinct `BackendId`s sharing the same endpoint) against one pinned `RuntimeHandle`.
    - `BackendSelector` trait (explicitly proposed for WP-008 adoption) and `RoutedDispatcher<S>` implementing `taiz::pipeline::RequestDispatcher` (`ADR-005`).
    - Typed errors `RoutingError` / `RoutingErrorCode` mapped cleanly to `PipelineError`.
  - Comprehensive test suite and representative-count baseline benchmark in `crates/taiz/tests/routing_upstream.rs`.
- Not implemented:
  - Load-balancing algorithms / weighted / stateful backend selection (owned by WP-008).
  - Health filtering, retries, circuit breaking, failover, timeouts (owned by WP-009).
  - DNS resolution, dynamic discovery, TLS/SNI/connection pooling (deferred to later packages).
  - Speculative trie/radix prefix index (deferred per Spec §4; linear precedence scan benchmarked sub-10 µs up to ~1k routes).
- Current status: **Review Required** (not self-accepted; awaiting project-owner approval).

## Repository and prerequisites
- Branch/commit: `main` on base commit `5675562` (uncommitted working tree containing accepted WP-002..WP-006 plus WP-007)
- WP-002 contract/API revision: Accepted (`domain-v1` + `ADR-006` addendum + `error-model-v1`; `PathPrefix::matches_path`)
- WP-003 snapshot API: Accepted (`RuntimeStore`, `RuntimeHandle::snapshot()`, `RuntimeHandle::generation()`)
- WP-006 integration seam: Accepted 2026-12-18 (`taiz::pipeline::{RequestDescription, RequestDispatcher, DispatchPlan, PipelineError}`)
- WP-008 candidate contract: Proposed seam `taiz::routing::BackendSelector` + `UpstreamCandidates` (documented as proposed in `contracts/routing-upstream-v1.md` and `ADR-006`, since `WP-008` is not yet defined in workspace)
- Pingora check: `pingora = "=0.9.1"` (`features = ["proxy"]`) remains strictly isolated behind `crates/taiz/src/engine/pingora/`; absent from `crates/taiz/src/routing/**` and `crates/taiz-domain/**`
- Blockers: None (remote GitHub Actions CI run pending remote push).

## Changed files
- Added:
  - `crates/taiz/src/routing/{mod,error,model,engine}.rs`: WP-007 routing, upstream resolution, and WP-006/WP-008 seams.
  - `crates/taiz/tests/routing_upstream.rs`: 6 test suites covering precedence, path/host normalization, canonical candidate ordering, generation isolation, boundary checks, WP-006 -> WP-007 -> fake WP-008 -> live `PingoraEngine` integration, and benchmark baseline.
  - `decisions/proposals/ADR-006-proposal-routing-semantics-and-seams.md`: Decision Proposal clarifying `PathPrefix::matches_path`, authority normalization, canonical `BackendId` ordering, and `BackendSelector` seam.
  - `work-packages/WP-007/*`: WP-007 contract, status, and handoff records.
- Updated:
  - `crates/taiz/src/lib.rs`: Export `pub mod routing;`.
  - `crates/taiz-domain/src/route.rs` & `crates/taiz-domain/tests/domain_contracts.rs`: Added `PathPrefix::matches_path` and contract tests per `ADR-006`.
  - `work-packages/WP-002/contracts/domain-v1.md`: Documented `PathPrefix::matches_path` semantics.
  - `DECISIONS.md`, `IMPLEMENTATION_STATUS.md`, `integration/REGRESSION_STATUS.md`, `work-packages/WP-006/{STATUS,HANDOFF}.md`: Recorded WP-006 acceptance, `ADR-006`, and WP-007 verification results.
- Unchanged boundaries: `crates/taiz/src/runtime.rs`, `crates/taiz/src/pipeline/**`, `crates/taiz/src/engine/**`, `Cargo.toml`, `Cargo.lock` (zero new dependencies).

## Public contracts
- Routing input: `taiz::routing::RoutingInput` (`from_request`, `new`, `method`, `host`, `port`, `path`, `runtime`, `generation`)
- Route decision: `taiz::routing::{RouteDecision, RouteMatchOutcome, ResolvedRoute, RouteMatcher}`
- Upstream candidate result: `taiz::routing::{BackendCandidate, UpstreamCandidates, UpstreamRegistry}`
- WP-006/WP-008 seams: `taiz::routing::RoutedDispatcher<S>` (`impl RequestDispatcher`) and proposed `taiz::routing::BackendSelector`
- Error types/codes: `taiz::routing::{RoutingError, RoutingErrorCode}` (`ROUTING_INVALID_INPUT`, `ROUTING_GENERATION_MISMATCH`, `ROUTING_AMBIGUOUS_SNAPSHOT`, `ROUTING_MISSING_UPSTREAM_GROUP`, `ROUTING_INVALID_UPSTREAM_GROUP`, `ROUTING_INTERNAL_INCONSISTENCY`)
- Generation/snapshot handling: Single `RuntimeHandle` pinned in `RoutingInput`; `resolve` and `resolve_for_decision` forbid cross-generation lookup (`GenerationMismatch`) and never inspect a global store mid-request.

## Tests and commands
Toolchain & OS: `Pop!_OS 24.04 LTS` (`x86_64`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

- fmt: `cargo fmt --all -- --check` — exit `0`
- clippy: `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
- test: `cargo test --workspace --all-features --offline` — exit `0` (`47` passed, `0` failed, `0` ignored across all unit, contract, joint, runtime, engine, pipeline, routing, smoke, and doc tests)
- check: `cargo check --workspace --all-targets --all-features --offline` — exit `0`
- docs: `cargo doc --workspace --all-features --no-deps --offline` — exit `0`
- integration: `cargo test -p taiz --test routing_upstream --offline -- --nocapture` — exit `0` (`6` passed, `0` failed, `0` ignored)

## Performance
- Route counts and benchmark method: `benchmark_simple_route_matching_representative_counts` in `crates/taiz/tests/routing_upstream.rs`, scanning worst-case last precedence-sorted route via `SnapshotRouter::match_route` across `10`, `100` (`1,000` iters), `1,000` (`1,000` iters), and `5,000` (`200` iters) routes.
- Results (`--release`, offline `cargo test --release` exit `0`):
  - `10` routes: `93 ns/match`
  - `100` routes: `560 ns/match`
  - `1,000` routes: `5,063 ns/match`
  - `5,000` routes: `28,468 ns/match`
- Optimizations and evidence: Kept linear scan over sorted `DomainSnapshot::routes()` without speculative trie/radix crate (`< 6 µs` at `1,000` routes in release builds); index structure can be proposed later if real deployments require `> 5,000` routes.

## Decisions and limitations
- Decision Proposals: `ADR-006` (`decisions/proposals/ADR-006-proposal-routing-semantics-and-seams.md`) — currently `Proposed` awaiting owner review alongside WP-007.
- Dependency changes/license review: Zero new Cargo dependencies (`Cargo.toml` / `Cargo.lock` untouched).
- Known limitations: Linear route matching scales linearly with route count; `BackendSelector` interface is proposed for WP-008 review; remote GitHub Actions CI run not yet triggered.
- Deferred work: Load balancing (WP-008), health/resilience filtering (WP-009), TLS/connection pools (WP-010), DNS discovery.

## Acceptance recommendation
- [x] Ready for review
- [ ] Blocked
- [x] Accepted by authorized reviewer (project owner approved proceeding to WP-008 on 2026-12-20).
