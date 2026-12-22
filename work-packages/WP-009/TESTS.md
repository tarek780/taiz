# WP-009 Test Plan

## A. Health state machine
- [ ] Initial/Unknown behavior explicit.
- [ ] Success/failure thresholds transition exactly as configured.
- [ ] Interleaved outcomes deterministic.
- [ ] Client cancellation excluded from backend failures.
- [ ] Probe timeout differs from probe infrastructure failure.
- [ ] Passive status classification explicit; no blanket 5xx rule.
- [ ] Stale probe result from old backend/config epoch ignored.
- [ ] Generation reset/retention follows policy.
- [ ] Removed backend state cleaned without unbounded growth.

## B. Active probes
- [ ] Scheduling uses injected clock and respects interval/timeout.
- [ ] Concurrency limit enforced.
- [ ] No unbounded task or queue growth.
- [ ] Shutdown cancels/drains within documented bounds.
- [ ] Slow probe does not block unrelated backends.
- [ ] Uses approved WP-010 transport seam; no duplicate network stack.

## C. Eligibility
- [ ] Unhealthy backend excluded according to policy.
- [ ] Healthy backend with open circuit excluded from ordinary attempts.
- [ ] Source snapshot remains immutable.
- [ ] Filtered view preserves BackendIds and deterministic ordering.
- [ ] Empty eligible set is typed.
- [ ] WP-008 receives only eligible candidates.
- [ ] Half-open admission cannot be bypassed by ordinary filtering.

## D. Circuit breaker
- [ ] Closed -> Open at configured threshold.
- [ ] Open denies normal attempts before recovery time.
- [ ] Half-Open admits no more than configured trial limit under concurrency.
- [ ] Successful trial closes according to policy.
- [ ] Failed trial reopens.
- [ ] Late old-epoch outcome cannot mutate newer state.
- [ ] Cancellation/neutral outcomes follow explicit policy.
- [ ] State for unrelated backends is isolated.

## E. Retry/failover
- [ ] Max attempts never exceeded.
- [ ] Only explicitly retryable failures retried.
- [ ] Non-idempotent/non-replayable requests not retried.
- [ ] No retry after downstream response commit.
- [ ] Client cancellation stops retries.
- [ ] Per-try and overall deadlines respected.
- [ ] Retry budget exhaustion stops attempts.
- [ ] Backoff bounded; injected jitter deterministic.
- [ ] Attempted BackendId excluded from failover unless explicitly allowed.
- [ ] New selection delegates to WP-008.
- [ ] Excluded health/circuit candidates are never revived.

## F. Timeouts, budgets, concurrency, boundaries
- [ ] Connect/per-try/overall/probe timeout meanings distinct.
- [ ] Deadline arithmetic handles zero, overflow and elapsed deadlines.
- [ ] Retry budget bounded and concurrency-safe.
- [ ] Budget scope isolated as documented.
- [ ] No unbounded overload queue or blocking request path.
- [ ] In-flight request retains pinned policy generation.
- [ ] New generation uses new policy without corrupting old requests.
- [ ] Concurrent health/breaker updates are race-safe.
- [ ] Epoch checks prevent stale mutation.
- [ ] No Pingora/Hyper/Tokio concrete types in product public contracts.
- [ ] No DNS/network/socket/TLS implementation in WP-009 core.
- [ ] Telemetry outage does not break decisions.

## G. Integration and quality gates
- [ ] WP-007 candidates -> WP-009 eligibility -> WP-008 selection.
- [ ] WP-006 retry execution tested with fake upstreams and controlled failures.
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- [ ] `cargo test --workspace --all-features`
- [ ] `cargo check --workspace --all-targets --all-features`
- [ ] `cargo doc --workspace --all-features --no-deps`
- [ ] Existing CI passes from clean checkout.

Coverage/mutation tools are optional unless already adopted or approved.
