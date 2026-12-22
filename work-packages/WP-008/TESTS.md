# WP-008 Test Plan

## A. Shared algorithm conformance
- [ ] Same valid input and initial state produce the documented result.
- [ ] Empty candidate set returns a typed outcome; never panic.
- [ ] Duplicate endpoints with distinct BackendIds remain distinct.
- [ ] Selected BackendId belongs to the supplied candidate set.
- [ ] Invalid configuration rejected before serving requests.
- [ ] No hidden dependency on HashMap iteration order.

## B. Round Robin
- [ ] Cycles through candidates in documented order and wraps correctly.
- [ ] Single candidate is always selected.
- [ ] Different upstream groups do not share an unintended cursor.
- [ ] Concurrent calls are safe; do not assert stronger fairness than guaranteed.
- [ ] Candidate reorder/membership changes reset or migrate state as documented.

## C. Weighted Round Robin
- [ ] Positive weights honored according to the selected algorithm definition.
- [ ] Zero/invalid and overflowing weights rejected or handled as documented.
- [ ] Weight-sum overflow tested.
- [ ] Ratios verified over deterministic cycles/windows, not flaky statistical thresholds.
- [ ] One candidate and equal weights behave correctly.
- [ ] Candidate/weight changes across generations do not corrupt old state.

## D. Random
- [ ] Injected deterministic source produces predictable selections.
- [ ] Every result belongs to the supplied candidates.
- [ ] Empty input fails predictably.
- [ ] Production source initialization/failure behavior covered.
- [ ] Any statistical smoke test is non-gating or has justified tolerances and fixed seeds.

## E. State, generation, concurrency
- [ ] State scoped by upstream group and algorithm configuration.
- [ ] Generation changes follow documented reset/migration semantics.
- [ ] In-flight generation N requests retain their N-consistent algorithm view.
- [ ] New generation N+1 requests use N+1 configuration.
- [ ] Concurrent selections are memory-safe and do not deadlock.
- [ ] Multiple upstream groups can select concurrently.
- [ ] No unjustified global lock serializes unrelated groups.

## F. Boundaries and integration
- [ ] Consume WP-007 candidate set without re-resolving routes/groups.
- [ ] WP-009 eligibility filtering, if available, uses an explicit typed seam.
- [ ] No health checks, retry, failover, circuit breaker, or DNS in WP-008.
- [ ] No Pingora/Hyper/Tokio types in product-owned selection contracts.
- [ ] No network I/O or connection creation during selection.
- [ ] Integration: request -> WP-007 candidates -> WP-008 selected BackendId -> fake consumer.

## G. Quality gates
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- [ ] `cargo test --workspace --all-features`
- [ ] `cargo check --workspace --all-targets --all-features`
- [ ] `cargo doc --workspace --all-features --no-deps`
- [ ] Existing CI passes from a clean checkout.

Coverage/mutation tools remain optional unless already adopted or approved.
