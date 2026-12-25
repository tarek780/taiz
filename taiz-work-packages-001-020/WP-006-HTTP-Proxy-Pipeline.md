# WP-006 — HTTP Proxy Pipeline

**Status:** Implementation status must be verified from repository evidence.  
**Depends on:** WP-002, WP-003, WP-004, WP-005  
**Blocks:** WP-007, WP-008, WP-009, WP-010, WP-013

## Objective

Define and implement Taiz's HTTP request execution pipeline over the Pingora adapter while keeping policy ownership in engine-neutral Taiz components.

## Scope

- Request context and correlation context.
- Request/response lifecycle contracts.
- Pipeline/dispatcher orchestration.
- Body streaming boundaries.
- Dispatch plan and execution outcome.
- Cancellation and deadline propagation.
- Error mapping and terminal outcomes.
- Integration hooks for Routing, LB, Resilience, Cache, Security, and Observability.

## Non-goals

- Duplicating HTTP parsing already provided by Pingora.
- Implementing every future policy engine.
- Buffering entire request/response bodies by default.
- Assuming all hooks can be reordered independently of Pingora's actual lifecycle.

## Conceptual pipeline

The exact hook order must be verified against the pinned Pingora version:

1. Connection acceptance.
2. Protocol/TLS handling.
3. HTTP parsing.
4. Request context and runtime generation acquisition.
5. Mandatory validation/security admission.
6. Route matching.
7. Upstream candidate resolution.
8. Resilience eligibility and LB selection.
9. Cache lookup where enabled.
10. Upstream connection and execution.
11. Response policy and cache storage.
12. Finalization and observability.

This is a planning model, not a claim about the exact Pingora callback sequence.

## Requirements

- One request uses a consistent runtime generation.
- Request bodies are streamed where possible and bounded where buffering is necessary.
- Deadlines and cancellation propagate through downstream operations.
- Every terminal path produces a typed execution outcome.
- Selection reservations and concurrency permits are released on all terminal paths.
- Retry/failover attempts are represented distinctly.
- Errors preserve source information and meaningful classification.
- Telemetry is best-effort and cannot alter execution correctness.
- Avoid holding locks across network I/O or unbounded awaits.
- Define behavior for client disconnects and partial body forwarding.

## Tests

- Normal request/response.
- No route.
- No eligible backend.
- Upstream failure and timeout.
- Client disconnect and cancellation.
- Request/response streaming and size limits.
- Retry/failover attempt lifecycle.
- Reservation/permit cleanup.
- Runtime generation consistency.
- Error mapping and tracing context propagation.
- Integration with actual Pingora hooks.

## Acceptance criteria

- Pipeline lifecycle and hook mapping are documented.
- Streaming, cancellation, deadlines, and terminal outcomes are correct.
- No resource reservation leaks.
- Engine-specific behavior remains inside the adapter.
- Integration tests exercise real execution paths.

## Deliverables

Pipeline orchestration, request context contracts, tests, lifecycle documentation, and Pingora hook mapping.
