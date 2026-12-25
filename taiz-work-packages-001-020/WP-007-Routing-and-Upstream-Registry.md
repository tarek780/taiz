# WP-007 — Routing & Upstream Registry

**Status:** Implementation status must be verified from repository evidence.  
**Depends on:** WP-002, WP-003, WP-006  
**Blocks:** WP-008, WP-009, WP-013

## Objective

Resolve an incoming request to a route and produce an ordered or otherwise well-defined set of candidate backends. Routing owns matching and candidate resolution, not backend selection, health state, DNS, or transport.

## Scope

- Route representation and validation.
- Host/path/method/header matching as supported by current scope.
- Route priority and conflict detection.
- Backend/group registry references.
- Candidate resolution.
- Snapshot-based routing.
- Deterministic matching semantics.
- Route diagnostics and metrics hooks.

## Non-goals

- Selecting a backend (WP-008).
- Active/passive health or Circuit Breaker (WP-009).
- DNS resolution and connection pooling (WP-010).
- Management API or Kubernetes reconciliation.
- Implementing a full policy language without a defined requirement.

## Requirements

- Use validated WP-002 domain types.
- Route matching must be deterministic and documented.
- Define precedence and tie-breaking rules.
- Detect ambiguous or conflicting routes during configuration validation where possible.
- Resolve backend/group references against one immutable runtime generation.
- Return candidate backends and required routing metadata; do not pick the final backend.
- Do not silently reorder candidates in a way that changes downstream algorithm semantics.
- Keep DNS and transport concerns outside Routing.
- Define behavior for no match, invalid route state, and missing references.
- Ensure route updates do not mutate in-flight request snapshots.

## Tests

- Exact and wildcard host matching where supported.
- Path prefix and precedence.
- Method and header predicates where supported.
- Conflicting/ambiguous routes.
- No route and missing backend group.
- Deterministic candidate ordering.
- Runtime generation isolation.
- Large route set behavior and benchmarks.
- Security-sensitive normalization and path edge cases.

## Acceptance criteria

- Routing only matches and resolves candidates.
- LB, Health, DNS, and transport responsibilities are not duplicated.
- Matching and precedence semantics are documented.
- Snapshot and conflict behavior are tested.
- No hidden dependency on Pingora-specific types.

## Deliverables

Routing implementation, route validation, candidate contracts, tests, benchmarks, and docs.
