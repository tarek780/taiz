# WP-015 — SDK Architecture & Rust SDK

**Status:** Planned  
**Depends on:** WP-014  
**Blocks:** WP-016, WP-019, WP-020

## Objective

Define a consistent SDK architecture and deliver the first-party Rust SDK so Rust applications can manage Taiz through the public Management API without depending on internal crates.

## Scope

- Shared SDK conventions.
- Rust client crate.
- Typed API models.
- Authentication helpers.
- Request execution and error mapping.
- Pagination and filtering helpers.
- Timeouts, retries, and cancellation.
- Streaming compatibility with WP-018.
- Examples and compatibility tests.

## Non-goals

- Exposing internal Control Plane implementation types.
- Making SDKs bypass the Management API.
- Duplicating server-side business rules.
- Automatically retrying unsafe mutations without idempotency guarantees.

## Requirements

- SDK communicates only through supported API contracts.
- Provide typed requests, responses, and errors.
- Support API version negotiation or explicit version selection.
- Support token and supported authentication mechanisms.
- Provide configurable timeouts.
- Retry only safe operations or operations protected by idempotency keys.
- Support pagination and filtering ergonomically.
- Preserve server error codes and request/trace identifiers.
- Provide streaming/event support when WP-018 is available.
- Avoid forcing Tokio on users unless async API design requires it; document runtime requirements.
- Keep generated code reviewable and hand-maintain wrappers only where justified.
- Maintain compatibility tests against the API schema.

## Tests

- Serialization compatibility.
- Error mapping.
- Authentication.
- Pagination.
- Timeout and cancellation.
- Safe retry/idempotency behavior.
- API version compatibility.
- Streaming tests when available.

## Acceptance

- Rust SDK is independently consumable.
- It does not depend on internal Taiz engine crates.
- Examples compile.
- Public API and compatibility policy are documented.
- Contract tests detect server/SDK drift.

## Deliverables

Rust SDK crate, examples, API compatibility tests, docs, and release/versioning policy.
