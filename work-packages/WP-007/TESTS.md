# WP-007 Test Plan

Tests should use the project's current test framework and avoid unnecessary dependencies.

## A. Route matching correctness
- [ ] Exact host route wins over any-host route when both otherwise match.
- [ ] Longer path prefix wins over shorter prefix.
- [ ] Explicit method restriction wins over method-agnostic route according to WP-002 precedence.
- [ ] Every precedence dimension is tested independently and in combination.
- [ ] No-match returns the documented typed outcome.
- [ ] Host case/normalization behavior matches WP-002 exactly.
- [ ] Host with/without port behavior matches the accepted routing-input contract.
- [ ] Path-prefix boundary, trailing slash, repeated slash, percent-encoding, and case behavior are tested according to the approved semantics.
- [ ] Method comparison and normalization match WP-002.
- [ ] Equal-precedence ambiguity never falls back to insertion/hash iteration order.
- [ ] Route order permutations produce identical results.

## B. Upstream group resolution
- [ ] Route resolves to its exact `UpstreamGroupId`.
- [ ] Missing group yields the expected typed consistency error.
- [ ] Empty group follows WP-002's validation policy.
- [ ] Backend candidates retain their `BackendId`, endpoint, and required metadata.
- [ ] Distinct BackendIds with the same endpoint remain distinct candidates.
- [ ] Candidate order is stable across repeated runs and input construction order where the contract requires canonical ordering.
- [ ] No backend is selected by WP-007.

## C. Snapshot and generation isolation
- [ ] Route and group resolution use one snapshot handle.
- [ ] Publishing generation N+1 during a request does not alter that request's decision/candidates from generation N.
- [ ] A new request using N+1 observes the new routes/groups.
- [ ] Old snapshot handles remain valid after publication, per WP-003.
- [ ] Concurrent readers produce deterministic results under repeated publication.
- [ ] No mutable global "current generation" lookup occurs mid-request.

## D. Boundary and negative tests
- [ ] No Pingora, Hyper, or Tokio types in product-owned public routing contracts.
- [ ] No DNS lookup or network I/O occurs in matcher/resolver.
- [ ] No health filtering, retries, circuit breaking, or load-balancer selection occurs.
- [ ] Invalid snapshot data yields typed errors, not panic.
- [ ] Malformed routing input yields typed validation errors.
- [ ] No accidental panic on empty route/group collections.

## E. Integration tests
- [ ] WP-006 request input maps to WP-007 input without semantic loss.
- [ ] WP-007 route decision and candidates map to WP-008 input without Pingora types.
- [ ] End-to-end test: request -> route match -> group resolution -> fake WP-008 selector -> expected backend ID.
- [ ] Two concurrent requests pinned to different runtime generations resolve independently.

## F. Quality gates
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- [ ] `cargo test --workspace --all-features`
- [ ] `cargo check --workspace --all-targets --all-features`
- [ ] `cargo doc --workspace --all-features --no-deps`
- [ ] Existing CI workflow passes from a clean checkout.

Do not add coverage tools or mutation testing as mandatory gates unless the repository already uses them or a Decision Proposal approves them.
