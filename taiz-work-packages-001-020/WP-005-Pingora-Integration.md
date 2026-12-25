# WP-005 — Pingora Integration

**Status:** Reported completed with tests by project owner; verify current repository state.  
**Depends on:** WP-003, WP-004  
**Blocks:** WP-006 and proxy runtime integration

## Objective

Integrate the selected Pingora version behind the Taiz proxy-engine boundary. Reuse Pingora's mature capabilities rather than reimplementing them, while keeping Taiz's control plane and domain model independent.

## Scope

- Pin and document the Pingora version and relevant crates.
- Implement the Pingora engine adapter.
- Map Taiz lifecycle to Pingora server/service lifecycle.
- Configure listeners and engine startup/shutdown.
- Integrate supported hooks and capabilities required by WP-006.
- Translate errors and lifecycle events.
- Document exact Pingora features used and limitations.

## Non-goals

- Moving routing, management, configuration ownership, or LB policy into Pingora.
- Blindly adopting Pingora's composite LoadBalancer if it merges responsibilities Taiz intentionally separates.
- Forking Pingora without a documented necessity.
- Claiming support for protocols or features not verified against the pinned version.

## Reuse requirements

Inspect the exact pinned version and source/API documentation for relevant capabilities, including where applicable:

- Proxy services and hooks.
- Listener and background service lifecycle.
- HTTP/TLS protocol support.
- Upstream connection facilities.
- Timeouts and limits.
- Health and load-balancing components.
- Cache components.
- Graceful shutdown and reload behavior.
- Observability integration points.

Use only APIs actually present and suitable in the pinned version. Record the evidence and limitations.

## Requirements

- Keep Pingora-specific types inside the adapter or explicitly engine-owned modules.
- Do not make Pingora responsible for Management API or control-plane policy.
- Keep runtime generation handoff consistent with WP-003.
- Ensure shutdown and failure behavior are explicit.
- Document which Pingora services are listener-based and which are background services where relevant.
- Record dependency versions and licenses in `DEPENDENCY_REGISTRY.md`.

## Tests

- Adapter lifecycle tests.
- Listener startup failure.
- Graceful shutdown.
- Runtime generation integration.
- Error translation.
- Engine capability tests.
- Smoke tests using the supported Linux environment.
- Tests proving engine-specific types do not leak through public Taiz contracts.

## Acceptance criteria

- Pinned Pingora integration builds and runs in the supported environment.
- Adapter boundaries are respected.
- Actual Pingora capabilities and limitations are documented.
- No duplicated engine functionality is implemented without a Decision Proposal.
- Tests and reproducible run instructions exist.

## Deliverables

Pingora adapter, dependency/license record, integration tests, docs, and capability matrix.
