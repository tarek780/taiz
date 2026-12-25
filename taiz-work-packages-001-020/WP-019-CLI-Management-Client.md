# WP-019 — CLI Management Client

**Status:** Planned  
**Depends on:** WP-014, WP-017; WP-015 recommended  
**Blocks:** Operational usability and automation workflows

## Objective

Provide a scriptable CLI for inspecting and managing Taiz through the public Management API. The CLI must be a client, not a second Control Plane implementation.

## Scope

- CLI command structure.
- Authentication and context/profile management.
- Resource inspection and mutation.
- Configuration validation/dry-run/apply.
- Runtime status, reload, rollback, and operation status.
- Output formats suitable for humans and automation.
- Safe confirmation for destructive actions.
- Shell completion and documentation.

## Non-goals

- Directly modifying Data Plane memory.
- Bypassing Management API or RBAC.
- Embedding privileged credentials.
- Reimplementing server-side business rules.

## Requirements

- Use Management API contracts, preferably through the Rust SDK.
- Support explicit server/context selection.
- Support secure credential storage using platform facilities where available; avoid plaintext defaults.
- Support non-interactive automation.
- Provide stable machine-readable output (JSON at minimum).
- Keep human-readable output separate from machine-readable output.
- Return meaningful exit codes.
- Require confirmation or explicit flags for destructive operations.
- Support dry-run/validation for configuration changes.
- Preserve API error codes and request identifiers in diagnostics.
- Do not print secrets.
- Provide shell completion where practical.

## Tests

- Command parsing.
- Authentication and context selection.
- JSON output stability.
- Exit code behavior.
- Destructive action safeguards.
- API error handling.
- Non-interactive operation.
- Secret redaction.

## Acceptance

- CLI uses the public API and server-side authorization.
- Commands are documented and scriptable.
- Machine-readable output and exit codes are stable.
- Destructive actions are guarded.
- No direct dependency on Pingora internals.

## Deliverables

CLI binary, SDK integration, tests, command reference, examples, and release packaging.
