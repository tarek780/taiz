# ADR-008 Proposal — Health & Resilience state machines, epoch/generation safety, and additive WP-006/WP-010/WP-012 seams

- **Status:** Proposed for review (2026-12-20)
- **Work package:** WP-009 — Health & Resilience Engine

## Context

WP-001 through WP-008 establish domain models, runtime snapshot leases, the Pingora HTTP/1.1 adapter, deterministic routing (`taiz::routing`), and load balancing (`taiz::lb` with `EligibilityFilter`). WP-010 (DNS/TLS/probe transport) and WP-012 (telemetry export) do not yet exist in the workspace, and WP-006 (`taiz::pipeline` + `engine::pingora`) currently executes exactly one upstream attempt without body replay or failover re-planning.

## Proposed architecture & boundary decisions

1. **Product-owned `taiz::resilience` module (no new Cargo dependencies)**:
   - Separates **Health State** (`HealthStatus::{Unknown, Healthy, Unhealthy}`) from **Circuit Breaker** (`CircuitState::{Closed, Open, HalfOpen}`), each tracked per `(UpstreamGroupId, BackendId)` with explicit `policy_generation` and monotonic `breaker_epoch` / `health_epoch` checks.
   - **Clock & Jitter injection**: `ResilienceClock` trait (`MonotonicClock` production impl via `std::time::Instant`, `ManualClock` deterministic test impl) and `JitterSource` trait (`ZeroJitter`, deterministic test impl, or OS-seeded SplitMix64).
   - **Explicit Passive Health Classification (`PassiveHealthPolicy`)**: Connect failures and upstream timeouts/transport errors degrade backend health only according to explicit policy; HTTP status codes never trigger failure unless explicitly listed in `unhealthy_statuses` (empty by default). Client cancellations (`DownstreamCancelled`) and downstream-caused failures (`MalformedRequest`, `UnsupportedRequest`, `DownstreamDisconnected`) are neutral and never penalize backends.
   - **Circuit Breaker Admission & Half-Open Trial Bounds**: Ordinary WP-008 eligibility filtering excludes `Open` circuits and reserves `HalfOpen` strictly via bounded trial permits (`max_half_open_trials`), preventing thundering-herd bypasses. Late outcomes with stale `breaker_epoch` are discarded.
   - **Active Health Probes & Bounded Scheduler (`ActiveProbeScheduler`)**: Defines the narrow WP-010 `ProbeTransport` seam (`probe(&ProbeTarget) -> ProbeOutcome`), enforces a strict `max_concurrent_probes` bound and bounded pending capacity using worker threads / wait slots without unbounded spawning or a duplicate network stack, distinguishes `ProbeOutcome::Timeout` from `TransportError` / `Success` / `Failure`, rejects stale probe epochs, and supports bounded `shutdown(timeout)`.
   - **Retry & Failover Decision Engine + Retry Budgets (`RetryPolicy`, `RetryBudget`)**: Enforces:
     - explicit retryable failures (connect/timeout/transport opt-ins; opt-in status set empty by default);
     - strict safety gates: **never** retry after downstream response commit, **never** retry downstream cancellations, **never** retry non-idempotent methods or non-replayable bodies (`BodyStreamState != Empty` unless explicit replay capability);
     - per-try, connect, overall request deadline, and probe timeout separation with saturating arithmetic;
     - bounded token/window retry budgets (`RetryBudgetScope::{PerBackend, PerUpstreamGroup, Process}`);
     - attempted `BackendId` exclusion with failover delegating backend selection to WP-008 (`LoadBalancer` / `BackendSelector`) without reviving excluded candidates.
   - **Bounded Cleanup & Generation Isolation**: In-flight requests retain their pinned `RuntimeGeneration` policy snapshot; removing backends or retiring generations prunes obsolete per-backend state without unbounded memory growth.
   - **WP-012 Narrow Telemetry Seam**: `ResilienceTelemetrySink` (`NoopTelemetrySink` default) receives bounded `ResilienceEvent` notifications fallibly; telemetry failures never block or alter resilience decisions.

2. **Minimal additive WP-006 / Pingora pre-commit retry & timeout hook**:
   - Extend `taiz::pipeline::DispatchPlan` additively with optional `connect_timeout`, `per_try_timeout`, and `retry_delay` (all `None` by default, leaving WP-005..WP-008 unchanged).
   - Add two backwards-compatible defaulted methods to `taiz::pipeline::RequestDispatcher`: `on_attempt_complete(...)` and `plan_retry(...)` (defaulting to `Ok(None)` so existing dispatchers keep single-attempt behavior).
   - Update `PipelineProxy` in `crates/taiz/src/engine/pingora/mod.rs` to apply `DispatchPlan` timeouts (`connection_timeout`, `read_timeout`, `write_timeout`), await `pingora::prelude::sleep(delay)` on retries when requested, notify `on_attempt_complete`, and honor `plan_retry` up to a hard `ServerConf.max_retries` ceiling **only** when `!response_committed` and `body_state == BodyStreamState::Empty`.

## Alternatives considered & compatibility

- Creating a separate HTTP client or duplicate socket stack inside WP-009 for probes or retries was rejected per WP-009 boundaries; probes delegate through `ProbeTransport` (WP-010 seam) and live request retries execute inside Pingora via `RequestDispatcher::plan_retry`.
- Adding external timer/scheduler/metrics dependencies (`tokio`, `metrics`, `governor`) was rejected because Rust `std` + `pingora::prelude::sleep` cover every requirement with zero new Cargo dependencies or license additions.
- Compatibility: 100% backwards-compatible with WP-001..WP-008 public APIs and tests.
