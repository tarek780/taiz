# Health & Resilience Contract v1 (Proposed)
**Owner:** Taiz product runtime
**Status:** Proposed; reconcile with accepted WP-002/003/006/007/008 contracts.

## Separation
Health and circuit breaker are independent. Health reflects active/passive assessment; breaker reflects recent request outcomes and attempt admission. A backend is eligible for ordinary traffic only when applicable policies permit it. Half-open trial admission is a separate bounded reservation, not a boolean health flag.

## Health
Inputs: backend identity, probe/passive outcome, policy/state epoch, injected-clock timestamp.
Outputs: health state and bounded transition event.
States: Unknown/Initial, Healthy, Unhealthy.
Active probes use a bounded scheduler and approved WP-010 transport. Passive classification excludes client-caused cancellation and uses explicit status/error policy.

## Eligibility
Input: immutable WP-007 candidates plus request-pinned health/circuit policy view.
Output: immutable ordered eligible view preserving BackendIds and generation.
WP-009 filters; WP-008 selects. Never mutate WP-007 snapshot. Half-open requires bounded trial reservation.

## Circuit breaker
Closed/Open/Half-Open. Thresholds, recovery duration, trial concurrency and outcome classification are configured. Every admission/outcome is associated with a breaker epoch; stale outcomes cannot mutate newer epochs. Clock is injectable.

## Retry/failover
Retry requires classified retryable failure, remaining attempts/deadline/budget, replay/idempotency safety, no downstream commit and no client cancellation.
Failover requests a new WP-008 selection from remaining eligible candidates. WP-009 does not implement balancing algorithms.

## Timeouts/state
Connect timeout is applied by WP-010; per-try/overall by WP-006/adapter; probe timeout by approved probe runner. In-flight requests retain their WP-003 generation policy. State cleanup is bounded.

## Ownership
WP-007 candidates; WP-008 selection; WP-009 health/eligibility/circuit/retry policy; WP-006 HTTP execution/replay/commit; WP-010 connection/probe transport; WP-012 telemetry export.
