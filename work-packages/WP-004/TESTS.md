# WP-004 — Automated Test Plan

Tests must run locally and in GitHub Actions without Pingora or network services.

## Descriptor
- Stable engine identifier is non-empty and validated.
- Display name is available for diagnostics.
- Optional version fields may be absent.
- Identifier does not depend on Rust type names.

## Capability representation
- All initial roadmap capability areas are representable.
- Supported, Unsupported and Conditional are distinguishable.
- Conditional state carries typed condition data.
- Capability iteration/results are deterministic.
- No unbounded arbitrary metadata bag is exposed.

## Negotiation
- All required capabilities supported -> success.
- Required unsupported capability -> typed error naming the capability.
- Required conditional capability with satisfied condition -> success.
- Required conditional capability with unsatisfied condition -> typed error.
- Optional unsupported capability does not block validation.
- Outcome is independent of insertion order.
- Duplicate requirements are handled deterministically.

## Lifecycle state machine
- Created -> Prepared -> Running.
- Running -> shutdown-requested/stopped according to documented semantics.
- Prepare failure does not yield Prepared.
- Start failure does not yield Running.
- Start before prepare is rejected.
- Repeated prepare/start/shutdown behavior matches the contract.
- Shutdown from unstarted state follows documented policy.
- Error paths never report false success.

## Fake engine contract tests
A test-only fake engine must report descriptor/capabilities, accept a valid RuntimeHandle, simulate prepare/start/shutdown failures, and record calls without timing-dependent sleeps. Contract tests should be reusable by future adapters.

## Runtime boundary
- Preparation consumes the WP-003 RuntimeHandle (or approved equivalent).
- Engine API cannot mutate DomainSnapshot.
- Engine abstraction does not publish snapshots or create a second store.

## Dependency/public API boundary
- `cargo tree -p taiz -e normal` has no Pingora/Tokio/Hyper dependency introduced by WP-004.
- Public signatures expose no concrete engine types.
- `taiz-domain` does not depend on `taiz` or engine abstractions.
- No unapproved dependency is added.
- Public docs build successfully.

## Workspace gates
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check --workspace --all-targets --all-features
cargo doc --workspace --no-deps
```
Targeted development command: `cargo test -p taiz`.

## Evidence
Record exact Rust/Cargo versions, commands and results, test names, dependency tree and limitations. Never claim a command passed unless it was run.
