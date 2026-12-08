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
