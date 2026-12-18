# WP-006 — HTTP Proxy Pipeline

**Package type:** implementation work package  
**Domain:** 01 — Proxy & Traffic Runtime  
**Initial status:** Ready only after WP-005 is formally Accepted in the target checkout; otherwise Blocked.

## Objective

Turn the accepted Pingora adapter from a lifecycle/smoke integration into Taiz's first real, bounded HTTP/1.1 request/response forwarding pipeline. Keep the product-owned request context and contracts independent of Pingora, and keep routing/upstream registry/load balancing owned by later work packages.

## Read first

1. Repository `AGENTS.md`, `ARCHITECTURE.md`, `DECISIONS.md`, `IMPLEMENTATION_STATUS.md`, `WORK_PACKAGE_INDEX.md`.
2. Accepted WP-002 domain and error contracts.
3. Accepted WP-003 runtime lifecycle contract and implementation.
4. Accepted WP-004 engine/capability contracts and implementation.
5. Accepted WP-005 adapter contract, exact Pingora version/features, implementation, tests, `STATUS.md`, and `HANDOFF.md`.
6. This package's `SPEC.md`, `TASK.md`, `TESTS.md`, and `contracts/http-pipeline-v1.md`.

The repository checkout is authoritative. This ZIP is a work specification, not evidence that prerequisites or implementation have been accepted.

## Scope boundary

WP-006 owns the HTTP request/response execution lifecycle and the safe bridge from product-owned request planning into Pingora's private callbacks. WP-007 owns route matching, route/upstream registries, backend selection, and production resolution. Until WP-007 exists, only test fixtures may provide a fixed upstream. Do not turn that fixture into production routing.

## Files

- `SPEC.md` — normative scope and architecture.
- `TASK.md` — execution steps, ownership, and handoff.
- `TESTS.md` — required automated tests and acceptance gates.
- `STATUS.md` — status template and prerequisite gate.
- `HANDOFF.md` — evidence template.
- `contracts/http-pipeline-v1.md` — product-owned pipeline boundary.
- `decisions/README.md` — change-control requirements.
