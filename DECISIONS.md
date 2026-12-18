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

- Status: Proposed (2026-12-18; see `decisions/proposals/ADR-006-proposal-routing-semantics-and-seams.md`)
- Decision: Clarify `domain-v1` `PathPrefix::matches_path` as verbatim, case-sensitive, segment-boundary matching (`/` matches `/...`, `/api/` matches `/api/...`, `/api` matches `/api` or `/api/...` and never `/apix`); normalize HTTP authority host/port into `taiz_domain::Host`; order `UpstreamCandidates` canonically by `BackendId`; expose `taiz::routing` (`RoutingInput`, `RouteMatcher`, `UpstreamRegistry`, proposed `BackendSelector`, `RoutedDispatcher`).
- Boundary: Zero Pingora/Hyper/Tokio types in `taiz::routing`; no DNS lookup, load-balancing selection, health checks, or speculative trie dependency in WP-007.
