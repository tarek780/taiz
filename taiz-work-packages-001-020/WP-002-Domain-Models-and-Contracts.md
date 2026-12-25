# WP-002 — Domain Models & Contracts

**Status:** Reported implemented and tested by project owner; verify current repository state.  
**Depends on:** WP-001  
**Blocks:** WP-003 onward

## Objective

Define stable, engine-neutral domain models and contracts for Taiz. Domain types must describe the product's concepts without depending on Pingora, Axum, Tokio, Hyper, a database, or a specific transport implementation unless a type is genuinely part of the domain boundary.

## Scope

- Typed identifiers.
- Backend, endpoint, group, route, listener, host, path, scheme, and port models.
- Domain validation and normalization.
- Stable error model and error codes.
- Runtime generation identifiers and domain snapshots.
- Serialization contracts where required by configuration or APIs.
- Contract tests and compatibility rules.

## Non-goals

- Runtime publication or concurrency implementation.
- Pingora integration.
- Routing algorithms, LB algorithms, health checks, or network I/O.
- Management API or persistence implementation.

## Required design

- Use strong types for identifiers and validated values.
- Preserve explicitly defined ordering and case semantics.
- Validate at construction or parsing boundaries; avoid invalid states where practical.
- Keep domain errors typed, stable, and machine-readable.
- Preserve source errors at infrastructure boundaries without leaking infrastructure types into domain contracts.
- Define equality, ordering, hashing, and serialization deliberately.
- Define compatibility/versioning for externally persisted or exchanged contracts.
- Avoid embedding runtime handles, sockets, tasks, or engine-specific objects in domain models.

## Error model

The domain error contract should support:

- Stable code/category.
- Safe human-readable message.
- Relevant entity or field context.
- Validation details where appropriate.
- Snapshot/context information where already part of the design.

Do not use error strings as the only machine-readable contract.

## Tests

- Identifier validation and preservation rules.
- Valid and invalid host/path/port/scheme values.
- Ordering, case sensitivity, and normalization rules.
- Serialization/deserialization compatibility.
- Error code stability and error detail behavior.
- Boundary tests for empty, oversized, malformed, and ambiguous values.
- Compile-time checks where type separation is important.

## Acceptance criteria

- Domain crate has no accidental runtime/engine dependency.
- Public models and errors are documented.
- Contract tests cover validation and compatibility behavior.
- No duplicate or conflicting identifier definitions exist.
- Downstream crates can consume the contracts without importing Pingora types.

## Deliverables

Domain crate(s), contract tests, docs.rs documentation, compatibility notes, and dependency review.
