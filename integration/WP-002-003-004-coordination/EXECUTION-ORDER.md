# Execution order and acceptance gates

## Why one batch, but layered execution?

WP-003 consumes domain types from WP-002. WP-004 consumes RuntimeHandle from WP-003. Therefore, implementation and test execution must respect the dependency direction even if all work is delivered together.

`WP-002 -> WP-003 -> WP-004 -> cross-package integration`

## Stage A — WP-002 Domain Models & Contracts

1. Inspect the current `taiz-domain` implementation and compare it with `WP-002/contracts/domain-v1.md` and `error-model-v1.md`.
2. Preserve the user's existing tests. Add the missing checks from `WP-002-TEST-ADDENDUM.md` only where not already covered.
3. Ensure docs describe actual behavior, especially host normalization, path-prefix preservation, method semantics, route conflict detection, and duplicate endpoint policy.
4. Run WP-002 targeted tests and workspace gates.
5. Record evidence. Mark WP-002 `Accepted` only after API/contract review and tests pass.

**Gate A:** WP-002 Accepted. Do not let WP-003 compensate for missing or unstable domain invariants.

## Stage B — WP-003 Runtime Lifecycle

1. Implement in the existing `taiz` crate's bounded runtime module, adapting to actual layout.
2. Consume WP-002 `DomainSnapshot` and `RuntimeGeneration`; do not redefine them.
3. Add the tests in `WP-003-TEST-ADDENDUM.md`.
4. Test read consistency, immutable leases, stale publication rejection, concurrent writers/readers, and failure atomicity.
5. Review implementation to confirm readers do not acquire the writer mutex. A passing test alone cannot prove this property.
6. Run WP-003 targeted tests and workspace gates; record dependency/license evidence for any synchronization dependency.

**Gate B:** WP-003 Accepted. RuntimeStore remains the only owner of active snapshot publication.

## Stage C — WP-004 Proxy Engine Abstraction

1. Implement the product-owned abstraction without importing Pingora, Tokio, or Hyper into its public API.
2. Use the WP-003 `RuntimeHandle` as the preparation input; do not add a second runtime store.
3. Implement a test-only fake engine and reusable contract tests.
4. Run descriptor, capability negotiation, lifecycle, failure, and runtime-boundary tests.
5. Confirm optional unsupported capabilities do not block startup and required unsupported/unsatisfied conditional capabilities do.

**Gate C:** WP-004 Accepted only after Gates A and B and its own review pass.

## Stage D — Cross-package integration

Run the scenarios in `INTEGRATION-TESTS.md`:
- Build a valid DomainSnapshot using WP-002 types.
- Initialize RuntimeStore and acquire RuntimeHandle.
- Prepare a fake engine using that exact handle.
- Publish a newer snapshot while retaining the old handle.
- Verify the old handle remains stable and a newly acquired handle sees the new generation.
- Verify the fake engine sees only the generation supplied at prepare time and cannot publish or mutate runtime state.
- Verify failed/stale publication does not alter the generation visible to subsequently acquired handles.

No Pingora server or network service is required in this batch. Pingora's concrete adapter is WP-005; HTTP request forwarding is WP-006.

## Required CI commands

Run from workspace root, using the actual workspace's supported features/toolchain:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check --workspace --all-targets --all-features
cargo doc --workspace --no-deps
```

Targeted commands (adapt package names if repository differs):

```bash
cargo test -p taiz-domain
cargo test -p taiz
```

Do not add `--all-features` if a feature is intentionally incompatible with the target environment; document the exact supported CI matrix rather than silently skipping it.

## Evidence required in each HANDOFF

- commit SHA and working-tree status;
- OS/architecture;
- `rustc --version` and `cargo --version`;
- exact commands, exit codes, test counts, ignored/skipped tests;
- relevant test names;
- `cargo tree -p <crate> -e normal` for dependency-boundary review;
- license evidence for new direct/transitive dependencies;
- known limitations and any decision proposals;
- reviewer name/role and explicit acceptance decision.

## Final batch acceptance

- [ ] WP-002 Accepted
- [ ] WP-003 Accepted
- [ ] WP-004 Accepted
- [ ] Cross-package integration tests pass
- [ ] Workspace CI gates pass
- [ ] Public API and dependency boundaries reviewed
- [ ] Handoffs and status files reflect actual evidence
