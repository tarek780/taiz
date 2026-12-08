# WP-003 — Automated Test Plan

All tests must run locally and in GitHub Actions. No AI is required for routine pass/fail checks.

## 1. Construction and initial state
- Store initializes from a valid `DomainSnapshot`.
- Initial handle returns the same generation and domain contents.
- Cloned `RuntimeStore` values share one active state.

## 2. Successful publication
- Publishing a strictly newer generation succeeds.
- A handle acquired after publication observes the new generation.
- Successive generations publish correctly.
- Publication does not mutate candidate domain data.

## 3. LKG and rejection
- Equal generation is rejected.
- Lower generation is rejected.
- Rejected publication leaves active generation and contents unchanged.
- Candidate validation failure before `publish` leaves store untouched.
- Generation exhaustion never wraps to zero.

## 4. Snapshot lease semantics
- Acquire handle for generation N, publish N+1, and prove old handle still reads N and original contents.
- A new handle reads N+1.
- Dropping one cloned handle does not invalidate another.

## 5. Concurrency
Use deterministic synchronization (barriers/channels with bounded waits); avoid sleeps as correctness mechanisms.
- Many readers repeatedly acquire snapshots while a writer publishes a sequence of generations.
- Every observed handle contains a self-consistent generation and matching payload marker.
- No reader sees partially updated data.
- Competing writers cannot publish a lower generation after a higher generation is active.
- Store clones used across threads observe the same active state.
- Tests have bounded timeouts to avoid hanging CI.

## 6. Dependency and architecture boundary
- Public API does not expose `ArcSwap`, mutex, Pingora, Tokio, or Hyper types.
- `taiz-domain` remains independent of runtime synchronization dependencies.
- Inspect `cargo tree -p taiz -e normal`.
- Confirm no Pingora/Tokio/Hyper dependency was introduced.
- Confirm direct/transitive licenses are recorded.

## 7. Workspace gates
Run from repository root:
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check --workspace --all-targets --all-features
```
Targeted development command:
```bash
cargo test -p taiz
```

## 8. Required evidence
Record exact Rust toolchain, commands, pass/fail, relevant test names, dependency tree/license evidence, and limitations. A green test run alone does not prove architectural acceptance; reviewer must inspect that readers do not take the writer lock and no engine-specific types leak into API.
