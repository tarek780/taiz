# WP-005 Implementation Task

## Objective
Implement the Pingora adapter against the accepted WP-004 contract and prove a minimal HTTP/1.1 local proxy path without implementing WP-006.

## Context
Taiz owns its domain, runtime snapshots, engine contract, and product-facing errors. Pingora is an internal execution engine behind a private adapter. The public repository README currently identifies this adapter as the next implementation milestone, but always trust the checked-out repository state over this note.

## Prerequisites
- [ ] WP-001 accepted.
- [ ] WP-002 accepted; committed tests and contracts inspected.
- [ ] WP-003 accepted; runtime publication and handle semantics inspected.
- [ ] WP-004 accepted; exact engine and capability signatures inspected.
- [ ] Current branch is clean or existing changes are understood and preserved.

If any item is false, set status to `Blocked` with evidence. Do not proceed by guessing missing contracts.

## Scope
- [ ] Read project governance and all prerequisite contracts.
- [ ] Inspect Pingora release docs/source and workspace MSRV.
- [ ] Record selected version, features, license review, and rationale.
- [ ] Implement private Pingora engine adapter.
- [ ] Implement explicit conversions and error mapping.
- [ ] Implement conservative capability reporting and negotiation integration.
- [ ] Implement prepare/start/readiness/state/shutdown bridge.
- [ ] Add minimal private HTTP proxy smoke service and local fixtures.
- [ ] Add adapter contract tests and local end-to-end smoke test.
- [ ] Update dependency registry, WP index/status, and handoff.

## Non-goals
- [ ] No production HTTP pipeline or route matching.
- [ ] No dynamic upstream selection or LB algorithms.
- [ ] No retries, circuit breakers, health checks, cache, or traffic policies.
- [ ] No TLS management subsystem or certificate rotation policy.
- [ ] No HTTP/2/3 promise unless explicitly implemented and tested; HTTP/3 is out of scope.
- [ ] No TCP/UDP proxy, WASM, eBPF, Kubernetes, UI, or Marketplace.
- [ ] No changes to WP-002/003/004 contracts without an approved Decision Proposal.

## File ownership
Own only the Pingora adapter module/package, Pingora dependency and lockfile changes, adapter tests/fixtures, dependency registry entry, and WP-005 documentation/status. Do not overwrite unrelated files or reformat unrelated modules.

## Implementation steps
1. Verify prerequisites and record exact commit hashes / contract versions in `HANDOFF.md`.
2. Inspect current Cargo workspace, toolchain, lockfile, and CI.
3. Inspect Pingora API from the exact candidate release. Confirm Server ownership, service registration, readiness, shutdown, listener behavior, and ProxyHttp signatures.
4. Complete `DEPENDENCY_REVIEW.md`; add the minimum dependency set and commit Cargo.lock.
5. Implement product-to-Pingora private conversion types and typed error mapping.
6. Implement `PingoraEngine` against WP-004 with no public Pingora types.
7. Implement a minimal fixed-upstream loopback smoke service privately.
8. Add tests incrementally; do not implement routing/LB logic to make the smoke test pass.
9. Run all WP-005 tests and all workspace gates.
10. Review public API leakage, capability truthfulness, resource ownership, and lifecycle failure paths.
11. Update status and handoff with exact evidence and limitations.

## Contracts
- WP-002 domain-v1 and error-model-v1: consume only.
- WP-003 runtime lifecycle contract: consume; WP-003 remains sole publisher.
- WP-004 proxy-engine-v1 and capabilities-v1: implement exactly.
- WP-005 pingora-adapter-v1: this package's adapter boundary.

## Acceptance criteria
- [ ] Adapter implements the exact WP-004 contract.
- [ ] Pingora types are private to adapter implementation and absent from public product APIs.
- [ ] Capability declarations are evidence-based and tested.
- [ ] Startup/readiness/failure/shutdown semantics are explicit and tested.
- [ ] Prepare/start failure preserves WP-003's last-known-good runtime.
- [ ] Minimal HTTP/1.1 loopback proxy smoke test passes against a local fixture upstream.
- [ ] No WP-006 behavior has been implemented.
- [ ] Exact Pingora version/features/license review is recorded.
- [ ] `cargo fmt --all -- --check` passes.
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes.
- [ ] `cargo test --workspace --all-features` passes.
- [ ] `cargo check --workspace --all-targets --all-features` passes.
- [ ] Linux CI passes.
- [ ] WP-005 status/handoff are complete and reproducible.

## Deliverables
Adapter code, tests/fixtures, dependency and license record, updated work-package status, and handoff evidence.

## Handoff
Record: prerequisite commit hashes; Pingora exact version and features; selected TLS provider or reason for none; files changed; test commands/results; capability matrix; lifecycle behavior and limitations; unresolved risks; CI run reference; and whether WP-006 can begin.
