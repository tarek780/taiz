# WP-008 — Load Balancing Refactoring & Hardening

**Status:** Review Required  
**Depends on:** WP-002, WP-003, WP-004, WP-005, WP-006, WP-007  
**Blocks:** WP-010

## Objective

Refactor and harden the existing Load Balancing implementation. This is an extension, not a rewrite. Preserve current behavior unless a documented defect requires change.

## Mandatory decisions

- Keep LB independent from Pingora and Resilience.
- Extract it into an independent workspace crate, following naming conventions (suggested: `taiz-lb`).
- Do not make LB depend on Resilience.
- Keep public contracts engine-neutral.
- Give every implemented algorithm its own file.
- Keep `mod.rs` files focused on declarations and exports.
- Do not implement deferred algorithms in this WP.

## Audit

Inspect the actual repository, all call sites, algorithms, providers, registry, configuration, errors, tests, Cargo manifests/lockfile, and baseline benchmarks before changing code.

Record existing behavior and compatibility constraints.

## Suggested structure

```text
taiz-lb/src/
  lib.rs
  config.rs
  error.rs
  candidate.rs
  selection.rs
  feedback.rs
  registry.rs
  provider.rs
  algorithms/
    mod.rs
    <one-file-per-existing-algorithm>.rs
```

Adapt to actual responsibilities; do not create empty modules.

## Feedback loop

Selection alone is insufficient for algorithms that depend on runtime observations.

Model distinct lifecycle events:

- Candidate selection.
- Reservation/acquisition.
- Execution start.
- Success.
- Failure and failure classification.
- Timeout.
- Cancellation.
- Selection followed by execution that never starts.

Feedback should carry the information needed by algorithms, such as backend identity, elapsed time, outcome classification, attempt identity, and generation/group context where needed.

Feedback must not depend on remote telemetry or block request processing.

## Selection lease / reservation

Support lifecycle-safe reservation accounting for algorithms that need active-work tracking.

- Acquire when required by the algorithm.
- Release on completion, error, timeout, cancellation, and task termination.
- Prevent double release and leaked counters.
- Define selected-but-not-started behavior.
- Distinguish active requests from open transport connections.
- Scope accounting to the correct backend/group/generation.
- Cleanup must not depend on feedback or telemetry success.

Use RAII or an equivalent safe lifecycle mechanism where appropriate.

## Algorithm and registry requirements

- Preserve all currently implemented algorithms.
- One source file per implemented algorithm.
- Keep algorithm-specific state isolated.
- Keep configuration validated.
- Adding a future algorithm must not require modifying unrelated algorithms.
- Do not add future algorithms merely to increase feature count.

Potential future strategies include Least Requests, Consistent Hash, latency-aware, and adaptive algorithms; they remain deferred unless already implemented.

## Dependency policy

Inspect mature Rust capabilities and licenses before adding dependencies. Record changes in `DEPENDENCY_REGISTRY.md`. Do not add Pingora as a dependency to the LB public crate merely to reuse a Pingora selector; the selected architecture keeps LB engine-neutral. Any exception requires an ADR.

## Tests

Cover existing algorithm conformance, candidate membership, empty candidates, determinism where promised, distribution/fairness, reservation lifecycle, cancellation, task termination, concurrency, double-release prevention, feedback classification, timeout/failure reporting, generation/group isolation, registry/config validation, and telemetry failure isolation.

Use stress/property tests where useful and avoid flaky statistical assertions.

## Integration

Test with WP-003, WP-005, WP-006, WP-007, and WP-009.

Routing supplies candidates; Resilience eligibility is integrated through a neutral higher-level contract; LB selects only among eligible candidates. No Pingora types leak into public LB contracts.

## Documentation and verification

Document algorithm behavior, configuration, selection lifecycle, feedback, reservations, cancellation, concurrency, and limitations.

Run and report actual results:

```bash
cargo fmt --check
cargo check --workspace
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo test --workspace --all-features
cargo doc --workspace --no-deps
```

Benchmark hot paths against the pre-refactor baseline.

## Acceptance

Accept only when the crate is independently structured, each existing algorithm has its own file, behavior is preserved or migration is documented, feedback/reservation lifecycle is safe, no Pingora leakage or dependency cycle exists, tests/docs/benchmarks are supplied, and dependency choices are justified.

**Status remains Review Required until independently reviewed.**
