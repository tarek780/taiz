# WP-011 — Runtime Configuration & Hot Reload

**Status:** Planned  
**Depends on:** WP-002, WP-003, WP-006, WP-007, WP-008, WP-009, WP-010  
**Blocks:** WP-013, WP-014 and operational integrations

## Objective

Provide a complete configuration lifecycle, initially using TOML, that safely builds and publishes runtime generations while preserving Last Known Good configuration.

## Scope

- TOML configuration schema.
- Parsing and normalization.
- Validation and conflict detection.
- Defaults and explicit inheritance rules.
- Secret references (not secret values in ordinary config).
- Provider-specific configuration.
- Runtime generation construction.
- Reload, rollback, versioning, and concurrent update protection.
- Resource compatibility and staged replacement.
- Configuration diagnostics and reference documentation.

## Non-goals

- Management API implementation (WP-014).
- Distributed configuration consensus.
- Assuming every setting can hot reload.
- Storing secrets in plaintext configuration or logs.

## Lifecycle

`Source -> Parse -> Normalize -> Validate -> Resolve references/inheritance -> Detect conflicts -> Build candidate generation -> Check resource compatibility -> Publish through WP-003 -> Drain old resources`

## Requirements

- TOML is the preferred initial format.
- YAML may be considered only with a documented need; avoid supporting formats without a compatibility plan.
- Every option must have type, default, validation, scope, reloadability, security classification, and docs.
- Provider-specific options must be documented next to the provider/config implementation using docs.rs comments, with generated reference documentation where useful.
- Unknown fields must have deliberate strictness/forward-compatibility behavior.
- Validation errors must identify the relevant path/field safely.
- Secrets must be referenced through a secret provider or secure mechanism; never log secret values.
- Config updates must be versioned and protected against stale concurrent writes.
- Failed parse/validation/resource preparation must leave the active generation unchanged.
- Rollback must be explicit and safe.
- Listener/socket/process-level changes may require staged reconfiguration, socket handoff, rolling replacement, or restart; never claim universal hot reload.
- Preserve LKG on control-plane failure.
- Define how external sources (files, environment, Kubernetes, API) map into normalized configuration without duplicating domain validation.

## Tests

- Parse valid/invalid TOML.
- Defaults and normalization.
- Unknown and deprecated fields.
- Inheritance resolution and cycles.
- Cross-field and reference validation.
- Secret redaction.
- Concurrent update conflicts.
- Failed reload preserves LKG.
- Rollback.
- Reloadable vs restart-required resources.
- Generation publication and draining.
- Compatibility tests for config schema versions.

## Acceptance

- Configuration lifecycle is deterministic and documented.
- LKG and rollback are verified.
- Reloadability is specified per option/resource.
- TOML reference docs cover every public option.
- Secrets are handled safely.
- WP-003 publication is reused rather than duplicated.

## Deliverables

Config schema/parser/validator, reload orchestration, tests, generated/reference docs, migration guide, and compatibility policy.
