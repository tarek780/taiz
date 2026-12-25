# Health & Resilience Contract v1

**Owner:** Taiz product runtime (`crates/taiz/src/resilience/`)  
**Status:** Implemented (`ADR-008`) — Review Required

## 1. Separation of concerns
Health (`HealthRegistry`, `HealthStatus::{Unknown, Healthy, Unhealthy}`) and circuit breakers (`CircuitBreakerRegistry`, `CircuitState::{Closed, Open, HalfOpen}`) are strictly separate state machines tracked per `(UpstreamGroupId, BackendId)`:
- Health reflects active probe results and explicitly configured passive request classifications.
- Circuit breakers reflect recent request-window failures, open cooldowns, and bounded half-open trial admission permits (`AdmissionPermit`).
- A backend may be `Healthy` with an `Open` circuit, or `Unhealthy` with a `Closed` circuit.

## 2. Active & passive health (`taiz::resilience::health`)
- **Active probes (`ActiveProbeScheduler`)**: Bounded worker pool (`max_concurrent_probes`, `max_queued_probes`), injectable `ResilienceClock` + bounded `JitterSource`, `ProbeToken` epoch/generation verification (rejects stale outcomes with `ResilienceError::StaleEpoch`), slow-probe isolation across workers, and bounded `shutdown(timeout)`.
- **WP-010 transport seam (`ProbeTransport`)**: Distinguishes `ProbeOutcome::Success`, `ProbeOutcome::FailedStatus`, `ProbeOutcome::Timeout`, and `ProbeOutcome::InfrastructureError`. WP-009 owns no sockets, DNS, or TLS stack.
- **Passive classification (`PassiveHealthConfig`)**: Explicitly configures connect failures, upstream timeouts, protocol failures, and opt-in `unhealthy_statuses` (empty by default; never treats all 4xx/5xx as failure). `PassiveOutcome::ClientCancelled` and `ClientError` never penalize backends.
- **Generation reconciliation (`reconcile_backends`)**: Prunes removed backends for bounded memory and follows `GenerationStatePolicy` (`RetainCompatibleBumpEpoch` or `ResetOnNewGeneration`).

## 3. Eligibility & WP-008 integration
`ResilienceCoordinator` integrates `HealthRegistry` + `CircuitBreakerRegistry` into WP-008 `LoadBalancer` via `EligibilityFilter` (`LoadBalancer::select_with_filter`) without mutating WP-007 `UpstreamCandidates` or reviving excluded candidates. `select_and_admit` enforces race-safe `try_acquire_permit` so half-open `half_open_max_trials` limits cannot be bypassed by ordinary filtering.

## 4. Circuit breaker (`taiz::resilience::breaker`)
- `Closed` -> `Open` after `failure_threshold` failures inside `failure_window` (`ResilienceClock`).
- `Open` denies normal requests until `open_duration` elapses, transitioning to `HalfOpen`.
- `HalfOpen` admits at most `half_open_max_trials` concurrent trials, closes after `half_open_success_threshold` consecutive successes, or reopens on failure.
- Every state transition advances `epoch`; late old-epoch outcomes yield `ResilienceError::StaleEpoch`. Client cancellation releases half-open trial slots neutrally (`NeutralReleaseTrial`).

## 5. Retry, failover, budgets & timeouts (`taiz::resilience::retry`)
- **Retry decision (`RetryDecisionEngine`)**: Explicit failure opt-ins, idempotent method checks, body replayability enforcement, **no retry after `response_committed`**, **no retry on `DownstreamCancelled`**, `max_attempts` cap, remaining `overall_deadline` arithmetic, bounded backoff + deterministic/injectable jitter, attempted-`BackendId` exclusion, and failover selection delegated exclusively to WP-008 `LoadBalancer`.
- **Retry budget (`RetryBudget`)**: Concurrency-safe token bucket scoped by `RetryBudgetScope::{PerBackend, PerUpstreamGroup, Process}`.
- **Distinct timeouts (`TimeoutPolicy`)**: `connect_timeout`, `per_try_timeout`, `overall_deadline`, `probe_timeout`.

## 6. WP-006 / WP-012 integration seams
- **WP-006 (`taiz::pipeline` + `engine::pingora`)**: Additive `DispatchPlan` timeouts/retry metadata and defaulted `RequestDispatcher::{on_attempt_complete, plan_retry}` methods consumed by `ResilientDispatcher`. Pingora enforces a hard safety guard at the adapter boundary: never retries post-commit, downstream disconnects, or non-empty streaming request bodies.
- **WP-012 (`ResilienceTelemetrySink`)**: Bounded `ResilienceEvent` stream (`NoopTelemetrySink` default); sink errors never break resilience decisions.
