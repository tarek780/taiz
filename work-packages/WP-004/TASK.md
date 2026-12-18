# WP-004 — Implementation Tasks

## Before coding
1. Read `AGENTS.md`, `ARCHITECTURE.md`, `DECISIONS.md`, `DEPENDENCY_REGISTRY.md`, `WORK_PACKAGE_INDEX.md`, WP-003 contract and this package.
2. Inspect actual `taiz` layout, Cargo edition/MSRV, public exports, error conventions and WP-003 `RuntimeHandle` API.
3. Verify WP-001, WP-002 and WP-003 are `Accepted` in authoritative project files. Otherwise stop and report `Blocked`.
4. Record baseline checks. Do not rewrite existing WP-002 tests.
5. Extend existing code if a partial abstraction already exists; do not duplicate it.

## Implementation
1. Add a bounded engine abstraction module to the existing `taiz` crate.
2. Define stable engine identity/descriptor.
3. Define typed capability identifiers and support status.
4. Define capability requirements and deterministic compatibility validation.
5. Define lifecycle states and allowed transitions.
6. Define typed engine errors with stable machine-readable classification.
7. Define the minimal engine API. It may consume WP-003 `RuntimeHandle`, but must not own snapshot publication.
8. Implement a test-only fake engine.
9. Test failure paths and repeated lifecycle calls.
10. Add public API boundary checks proving no Pingora/Tokio/Hyper types leak.
11. Add docs.rs documentation.
12. Update status and handoff with exact evidence.

## File ownership
May create/modify existing engine module files under `crates/taiz/`, its public exports, tests owned by `taiz`, and project dependency registry only if an approved dependency is needed. Update this package's status/handoff.

Do not modify `crates/taiz-domain/**` unless an approved contract defect is found. Do not change WP-003 RuntimeStore ownership, implement Pingora (WP-005), implement HTTP pipeline (WP-006), or modify unrelated modules.

## Dependency policy
No new dependency is expected. Any proposal must include alternatives, exact version/license/transitive licenses, MSRV impact, maintenance/security evidence and replacement strategy. Do not add `async-trait` by default.

## Completion
Run all commands in `TESTS.md`, update status and handoff, and set status to `Review Required`, never `Accepted`.
