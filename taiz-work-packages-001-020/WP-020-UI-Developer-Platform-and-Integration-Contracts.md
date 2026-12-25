# WP-020 — UI Developer Platform & Integration Contracts

**Status:** Planned  
**Depends on:** WP-014, WP-015, WP-016, WP-017, WP-018  
**Blocks:** Independent first-party and third-party UI implementations

## Objective

Make Taiz straightforward to manage through independently developed Web, Desktop, and other interfaces. This WP defines the developer platform and integration contracts; it does not require building the official UI.

## Architectural position

`Web/Desktop/Third-party UI -> TypeScript or Rust SDK -> Management API -> Control Plane -> Data Plane`

The UI is a client. It must not contain a second implementation of proxy, routing, LB, resilience, configuration, or cluster business logic.

## Scope

- UI integration guide.
- Capability discovery and feature status model.
- API/SDK compatibility guidance.
- Resource lifecycle and long-running operation patterns.
- Event subscription patterns.
- Authentication and delegated administration guidance.
- Error presentation contract.
- Pagination/filtering conventions.
- Version compatibility and deprecation policy.
- Example integration/reference client where useful.

## Non-goals

- Building a full official Web or Desktop UI.
- Duplicating backend logic in UI code.
- Making UI the only way to administer Taiz.
- Exposing internal engine APIs.

## Requirements

- Any UI must use supported SDKs or the public Management API.
- Feature availability must distinguish Planned, Available, Implemented, and Production Ready.
- UI clients must discover server capabilities rather than assume every feature exists.
- Server-side RBAC remains authoritative.
- Long-running operations must use operation status/events rather than blocking UI requests.
- Use WP-018 for live management events where available.
- Provide consistent handling for validation errors, conflicts, stale generations, partial failures, and unsupported capabilities.
- Support pagination and filtering for large resource collections.
- Define compatibility between UI, SDK, API, and server versions.
- Document local-instance and centralized/cluster management flows.
- A future desktop UI may manage a local instance; centralized UI may manage multiple instances/clusters. Both use the same public API and authorization model.
- UI must not assume a single deployment topology.
- Provide examples showing how to build a basic third-party management interface.

## Tests and validation

- SDK/API contract conformance.
- Capability discovery behavior.
- RBAC enforcement.
- Event/reconnect behavior.
- Long-running operation lifecycle.
- Version compatibility.
- Example client build and integration tests.

## Acceptance

- Developer documentation is sufficient to build an independent UI.
- No internal Pingora or Data Plane types are required.
- Capability status and version compatibility are explicit.
- Local and centralized management patterns are documented.
- Security and authorization remain server-side.

## Deliverables

UI developer guide, integration examples, capability schema, compatibility policy, and example client/reference implementation if justified.
