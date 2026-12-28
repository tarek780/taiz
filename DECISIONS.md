# Architecture decisions

## ADR-001 — Pingora is the initial proxy engine

- Status: Accepted
- Decision: Use Pingora as the initial data-plane engine.
- Boundary: Pingora-specific types and implementation details stay inside the
  Pingora adapter.
- Consequence: Product contracts and policies remain engine-independent.
- Revisit when: a measurable technical, security, licensing, maintenance, or
  operational reason justifies changing the engine.

## ADR-002 — Single-process MVP, hybrid future

- Status: Accepted
- Decision: Begin with one Rust OS process while maintaining logical separation
  between control and data plane.
- Consequence: Multi-process workers and IPC remain future options, not MVP
  prerequisites.

## ADR-003 — Reuse-first, per-component license review

- Status: Accepted
- Decision: Prefer mature upstream projects, but evaluate each crate/package and
  relevant transitive dependencies independently.
- Consequence: No license assumptions based solely on a repository's top-level
  license; no unreviewed code copying or dependency adoption.

## ADR-004 — No AI inside the product

- Status: Accepted
- Decision: AI coding tools may assist development externally, but the product itself
  does not include AI functionality.

## ADR-005 — Engine-neutral HTTP pipeline and dispatch seam

- Status: Accepted (2026-12-18; see `decisions/proposals/ADR-005-proposal-http-pipeline-dispatch-seam.md`)
- Decision: Expose a minimal engine-neutral `taiz::pipeline` module (`RequestDescription`,
  `RequestContext`, `DispatchPlan`, `RequestDispatcher`, `PipelineObserver`,
  `PipelineError`, `RequestOutcome`) consumed by adapters and implemented by WP-007+.
- Boundary: Pingora request/session/peer/error types stay private inside `engine::pingora`;
  fixed upstream dispatchers are permitted only in test code.

## ADR-006 — Path-prefix segment boundaries, authority normalization, candidate ordering, and WP-007/WP-008 seams

- Status: Accepted (2026-12-20; see `decisions/proposals/ADR-006-proposal-routing-semantics-and-seams.md`)
- Decision: Clarify `domain-v1` `PathPrefix::matches_path` as verbatim, case-sensitive, segment-boundary matching (`/` matches `/...`, `/api/` matches `/api/...`, `/api` matches `/api` or `/api/...` and never `/apix`); normalize HTTP authority host/port into `taiz_domain::Host`; order `UpstreamCandidates` canonically by `BackendId`; expose `taiz::routing` (`RoutingInput`, `RouteMatcher`, `UpstreamRegistry`, proposed `BackendSelector`, `RoutedDispatcher`).
- Boundary: Zero Pingora/Hyper/Tokio types in `taiz::routing`; no DNS lookup, load-balancing selection, health checks, or speculative trie dependency in WP-007.

## ADR-007 — Load-balancing contracts, deterministic algorithms, state ownership, and std entropy source

- Status: Accepted (2026-12-20; see `decisions/proposals/ADR-007-proposal-load-balancing-contracts-and-rng.md`)
- Decision: Expose `taiz::lb` (`AlgorithmId`, `AlgorithmConfig`, `LoadBalancingAlgorithm`, `AlgorithmRegistry`, `LoadBalancer`, `EligibilityFilter`, `RandomSource`) with Round Robin, Smooth Weighted Round Robin, and unbiased Random (`SystemRandomSource` seeded once from `/dev/urandom` in `std` + atomic SplitMix64); defer Consistent Hash, Least Connections, and latency-aware algorithms.
- Boundary: Zero new crate dependencies; per-group and per-generation isolated algorithm state; implements `taiz::routing::BackendSelector` without modifying WP-006/WP-007 internals or exposing Pingora/Tokio/lock/RNG-crate errors.

## ADR-008 — Health & Resilience state machines, epoch/generation safety, and additive WP-006/WP-010/WP-012 seams

- Status: Proposed (2026-12-20; see `decisions/proposals/ADR-008-proposal-health-resilience-and-pipeline-hooks.md`)
- Decision: Expose `taiz::resilience` with separated Health and Circuit Breaker state machines, explicit passive failure classification, bounded active probe scheduler over WP-010 `ProbeTransport`, retry/failover engine with retry budgets/deadlines, WP-012 telemetry sink, and additive backwards-compatible retry/timeout hooks on `taiz::pipeline::RequestDispatcher` + `DispatchPlan`.
- Boundary: Zero new Cargo dependencies; zero Pingora/Tokio/Hyper types in `taiz::resilience`; no duplicate DNS/TLS/socket stack; unsafe/non-replayable/post-commit retries strictly forbidden.

## ADR-009 — Crate extraction (`taiz-observability`, `taiz-lb`, `taiz-resilience`), error chains, and observability boundaries

- Status: Proposed (2026-12-25; see `decisions/proposals/ADR-009-proposal-crate-separation-errors-observability.md`)
- Decision: Extract `taiz-lb` and `taiz-resilience` into independent workspace crates over `taiz-domain` and `taiz-observability` (`thiserror` + `tracing` + bounded internal metrics/telemetry pipeline, keeping OTLP/SDK initialization strictly in composition roots); share `BackendCandidate`/`UpstreamCandidates` in `taiz-domain` so `taiz-lb` and `taiz-resilience` have zero cross-dependency.
- Boundary: Zero Pingora/Tokio/Hyper/OTLP types in `taiz-domain`, `taiz-observability`, `taiz-lb`, or `taiz-resilience`; `anyhow` restricted to application composition roots; telemetry failures/saturation never block or fail data-plane operations.

## ADR-010 — Network & connection management (`taiz-network`) and HTTP/3 provider selection (`quinn` + `h3`)

- Status: Proposed (2026-12-28; see `decisions/proposals/ADR-010-proposal-network-and-http3-providers.md`)
- Decision: Create `crates/taiz-network` owning engine-neutral contracts for DNS (TTL + negative cache + single-flight), TCP/UDP/Unix sockets, pool identity compatibility policy (reusing Pingora `0.9.1`'s pool), TLS/mTLS policy & expiry monitoring, real TCP/HTTP/1.1 `ProbeTransport`, graceful draining lifecycle, bounded network metrics, and HTTP/3 adapter contracts. Select `quinn` + `h3` (`MIT OR Apache-2.0`, pure Rust + `rustls`) over `quiche` (`BSD-2-Clause` + BoringSSL) behind `Http3Provider` with separate inbound/outbound capabilities and `enable_0rtt = false` default.
- Boundary: Zero Pingora/Quinn/h3/quiche/Tokio types in `taiz-network` public APIs; live `quinn`/`h3` crate linking deferred until available in Cargo cache.
