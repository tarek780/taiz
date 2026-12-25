# WP-014 — Management Control Plane API

**Status:** Planned  
**Depends on:** WP-002, WP-003, WP-011, WP-012, WP-013  
**Blocks:** WP-015 through WP-020 and external integrations

## Objective

Provide a stable, versioned Management API that allows administrators and external applications to manage Taiz without depending on Pingora internals or a particular UI.

## Architectural position

`External UI/CLI/Automation -> SDK -> Management API -> Control Plane -> Runtime/Data Plane`

The Management API is the supported management boundary. It must not expose Pingora types or require clients to reproduce server-side policy logic.

## Scope

- REST API using Axum where appropriate.
- gRPC API where it provides meaningful internal or external value.
- API versioning and compatibility.
- Resource CRUD and lifecycle operations.
- Runtime status and generation operations.
- Validation and dry-run endpoints.
- Pagination, filtering, sorting, and structured errors.
- OpenAPI and/or Protobuf contracts.
- Authorization integration with WP-017.
- Streaming integration with WP-018.

## Managed resource areas

As implemented and authorized:

- Instances and runtime status.
- Routes and route groups.
- Backends and backend groups.
- LB policies and algorithms.
- Health and resilience policies.
- Cache configuration.
- TLS certificates/references and policies.
- Security policies.
- Plugins/extensions and capability status.
- Workers and clusters.
- Configuration generations, reload, rollback.
- Operational status and observability references.
- Users, roles, and tokens through WP-017.

The API must distinguish Planned, Available, Implemented, and Production Ready capabilities. Do not expose a planned feature as an operationally available resource.

## Requirements

- Version API paths/contracts explicitly.
- Use typed request/response models and stable error envelopes.
- Validate server-side; clients cannot be trusted to enforce policy.
- Support pagination/filtering for collections.
- Provide idempotency or concurrency controls for mutating operations where appropriate.
- Use optimistic concurrency/version preconditions for conflicting updates.
- Separate read, write, and administrative operations.
- Integrate server-side authorization with WP-017.
- Record auditable mutations through WP-017.
- Provide dry-run/validation before applying risky configuration.
- Return operation IDs/status for long-running actions.
- Do not block API handlers on long data-plane operations.
- Keep API handlers thin; domain/control-plane services own behavior.
- Document rate limits and request size limits.

## Tests

- Contract/schema tests.
- API version compatibility.
- Authentication/authorization integration.
- Validation and error envelope behavior.
- Pagination/filtering.
- Concurrent updates and stale versions.
- Idempotency.
- Dry-run vs apply.
- Long-running operation status.
- Audit event generation.
- No Pingora type leakage.

## Acceptance

- API contracts are versioned and documented.
- Management operations use Control Plane services rather than duplicating domain logic.
- Authorization and audit are enforced server-side.
- Compatibility and error semantics are tested.
- OpenAPI/Protobuf artifacts are reproducible.

## Deliverables

API server/contracts, schemas, integration tests, API reference, compatibility policy, and example requests.
