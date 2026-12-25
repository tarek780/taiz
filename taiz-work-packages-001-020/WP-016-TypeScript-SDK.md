# WP-016 — TypeScript SDK

**Status:** Planned  
**Depends on:** WP-014, WP-015  
**Blocks:** WP-020 and third-party Web UI development

## Objective

Deliver a typed TypeScript SDK for web applications, desktop shells, automation, and third-party developer interfaces.

## Scope

- TypeScript package.
- Typed API contracts.
- Authentication support.
- Request/error handling.
- Pagination and filtering.
- AbortSignal/cancellation.
- Streaming integration with WP-018.
- Package publishing and compatibility checks.

## Non-goals

- Building the official UI.
- Reimplementing server-side validation or authorization.
- Embedding secrets in browser applications.
- Depending on Taiz internal Rust crates at runtime.

## Requirements

- Consume the versioned Management API.
- Prefer generated types from OpenAPI/Protobuf where reliable; review generated output.
- Provide ergonomic typed wrappers without hiding server semantics.
- Support browser and supported Node.js environments with clearly documented differences.
- Support cancellation via standard platform mechanisms.
- Handle authentication without encouraging long-lived privileged secrets in browser storage.
- Preserve structured server errors and correlation identifiers.
- Provide pagination helpers.
- Retry only safe/idempotent operations.
- Define package/module format and supported TypeScript versions.
- Maintain schema compatibility tests and examples.

## Security

- Never embed administrator credentials in distributable UI bundles.
- Document browser token risks and recommended delegated/session-based auth.
- Do not bypass server-side RBAC.

## Tests

- Type checking.
- API schema compatibility.
- Browser/Node transport behavior.
- Authentication/error handling.
- Abort/cancellation.
- Pagination.
- Streaming when WP-018 is available.

## Acceptance

- Package builds and publishes reproducibly.
- API types remain synchronized with versioned contracts.
- Examples compile.
- Security limitations are documented.
- No business logic is duplicated from the server.

## Deliverables

TypeScript package, tests, examples, docs, and package release workflow.
