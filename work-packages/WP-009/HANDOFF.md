# WP-009 Handoff

## Summary
- Implemented:
  - Separated **Health Registry** (`HealthStatus::{Unknown, Healthy, Unhealthy}`, `HealthRegistry`) and **Circuit Breaker Registry** (`CircuitState::{Closed, Open, HalfOpen}`, `CircuitBreakerRegistry`, race-safe `AdmissionPermit`) under `taiz::resilience`.
  - **Active Probe Scheduler (`ActiveProbeScheduler`)**: bounded thread pool (`max_concurrent_probes`, `max_queued_probes`), injectable `ResilienceClock` + bounded `JitterSource`, `ProbeToken` epoch checks (`StaleEpoch`), slow-probe isolation across workers, and bounded `shutdown(timeout)` delegating actual transport through the WP-010 seam `ProbeTransport`.
  - **Explicit Passive Health Classification (`PassiveHealthConfig`, `PassiveOutcome`)**: opt-in `unhealthy_statuses` (empty by default; never blanket 4xx/5xx), client cancellation & client error neutrality (`ClientCancelled`, `ClientError`), and bounded cleanup (`reconcile_backends`).
  - **WP-008 Eligibility Integration**: `ResilienceCoordinator` integrates combined health + breaker eligibility (`LoadBalancer::select_with_filter`) without mutating WP-007 `UpstreamCandidates` or reviving excluded candidates, while enforcing half-open `half_open_max_trials` atomically via `try_acquire_permit`.
  - **Retry / Failover Decision Engine & Budgets (`RetryDecisionEngine`, `RetryBudget`, `TimeoutPolicy`)**: enforces idempotent methods, body replayability, no post-commit retry, no client-cancellation retry, `max_attempts`, `overall_deadline` arithmetic, bounded backoff + deterministic/injectable jitter, attempted-backend exclusion, failover selection via WP-008 `LoadBalancer`, and bounded token-bucket retry budgets (`PerBackend`, `PerUpstreamGroup`, `Process`).
  - **Additive WP-006/Pingora & WP-012 Seams**: Extended `taiz::pipeline::{DispatchPlan, RequestDispatcher}` (`ADR-008`) and `PipelineProxy` (`engine/pingora/mod.rs`) with per-try/connect timeouts, retry delay sleep, attempt outcome notifications, and pre-commit empty-body retry authorization (`ResilientDispatcher`); added `ResilienceTelemetrySink` (`NoopTelemetrySink` default) isolated from telemetry failures.
- Deferred:
  - Real socket/DNS/TLS active probe transport implementation (WP-010 owns `ProbeTransport` concrete mechanics).
  - Real downstream body-replay buffer for streaming non-empty request bodies (deferred to later WP-006/body-buffering work; adapter enforces pre-commit empty-body guard).
  - Real telemetry exporter implementation (WP-012 implements `ResilienceTelemetrySink`).
- Current status: **Review Required** (not self-accepted; awaiting project-owner approval).

## Prerequisites and seams
- Branch/commit: `main` on commit `bd8c75f` (`add lb and resilience`, crate version `0.1.3`)
- WP-007 candidate contract: Accepted (`UpstreamCandidates`, `BackendCandidate`, `SnapshotRouter`, `UpstreamRegistry`)
- WP-008 eligibility/selection contract: Accepted (`EligibilityFilter`, `LoadBalancer::select_with_filter`, `SelectionInput`, `SelectionOutcome`)
- WP-003 generation API: Accepted (`RuntimeStore`, `RuntimeHandle`, `RuntimeGeneration`)
- WP-006 replay/commit/cancellation: Extended additively (`ADR-008`) via `DispatchPlan::{with_resilience_timing, with_attempt_metadata}`, `RequestContext::{attempted_backends, reset_for_retry}`, and defaulted `RequestDispatcher::{on_attempt_complete, plan_retry}`. Pingora adapter refuses retries whenever `response_committed || failure == DownstreamDisconnected || req.body_state() != BodyStreamState::Empty`.
- WP-010 probe/connection seam: Defined `ProbeTransport`, `ProbeTarget`, `ProbeOutcome` and enforced `TimeoutPolicy::connect_timeout` / `per_try_timeout` on `HttpPeer::options` in `engine::pingora`.
- WP-012 telemetry seam: Defined `ResilienceTelemetrySink` (`TelemetryDeliveryError`, `ResilienceEvent`, `NoopTelemetrySink`); sink errors ignored cleanly.
- Blockers: None (remote GitHub Actions CI run pending push).

## Health
- Active probe model and limits: `ActiveProbeScheduler` bounded workers (`max_concurrent_probes`), bounded queue (`max_queued_probes`, rejects overflow with `ProbeSchedulerRejected`), injectable `ResilienceClock` + `JitterSource`, `ProbeOutcome::{Success, FailedStatus, Timeout, InfrastructureError}` distinguishing local probe failures from backend timeouts.
- Passive classification: Explicitly opt-in `unhealthy_statuses` (empty by default); connect/timeout/protocol failure toggles; `ClientCancelled` and `ClientError` ignored.
- States/thresholds: `Unknown`, `Healthy`, `Unhealthy`; configurable `healthy_threshold`, `unhealthy_threshold`, `unhealthy_failure_threshold`, `InitialHealthPolicy::{TreatUnknownAsEligible, RequireHealthy}`.
- State retention/reset: `GenerationStatePolicy::{RetainCompatibleBumpEpoch, ResetOnNewGeneration}`; `reconcile_backends` prunes removed backends (zero unbounded map growth) and increments epochs.
- Cancellation/shutdown: `ActiveProbeScheduler::shutdown(timeout)` clears unstarted pending jobs and waits up to `timeout` for active workers to finish.

## Circuit breaker
- States/transitions: `Closed` -> `Open` -> `HalfOpen` -> (`Closed` or `Open`).
- Threshold/window: Configurable `failure_threshold` inside sliding `failure_window`, `open_duration` cooldown, `half_open_max_trials`, and `half_open_success_threshold`.
- Half-open admission: Atomic per-backend lock inside `CircuitBreakerRegistry::try_acquire_permit` caps active trials to `half_open_max_trials`; ordinary routing filter checks active trial slots and `ResilienceCoordinator::select_and_admit` re-loops on concurrent races.
- Epoch/race handling: Every transition advances `epoch`; `record_outcome` validates `permit.epoch == entry.epoch`, returning `ResilienceError::StaleEpoch` for late results from earlier epochs.
- Cancellation policy: `CircuitCancellationPolicy::NeutralReleaseTrial` releases active trial slots on client cancellation without affecting failure counts.

## Retry/failover
- Retryable classifications: Opt-in `retry_on_connect_failed`, `retry_on_timeout`, `retry_on_protocol_failure`, and `retryable_statuses` (empty by default; never blanket 5xx). `DownstreamCancelled` is always denied.
- Replay/idempotency: Enforces configured `idempotent_methods` (defaults: `GET`, `HEAD`, `OPTIONS`, `PUT`, `DELETE`) and `require_replayable_body` + adapter pre-commit/empty-body hard floor.
- Max attempts/deadlines: Enforces `max_attempts`, `per_try_timeout`, and saturating `overall_deadline` arithmetic across attempt delays.
- Retry budget scope: Token bucket with `RetryBudgetScope::{PerBackend, PerUpstreamGroup, Process}`.
- Backoff/jitter: Bounded exponential backoff clamped by `max_backoff` + injectable `JitterSource` bounded by `max_jitter`.
- Attempted-backend exclusion: `exclude_attempted_backends` forwards `RequestContext::attempted_backends()` to `ResilienceCoordinator::select_and_admit`, delegating backend choice strictly to WP-008 `LoadBalancer`.

## Changed files
- Added:
  - `crates/taiz/src/resilience/{mod,error,clock,health,breaker,retry,engine}.rs`: WP-009 product-owned health & resilience implementation.
  - `crates/taiz/tests/health_resilience.rs`: 6 comprehensive test suites covering every `TESTS.md` category + live Pingora pre-commit failover and post-commit/POST no-retry tests.
  - `decisions/proposals/ADR-008-proposal-health-resilience-and-pipeline-hooks.md`: WP-009 Decision Proposal.
  - `work-packages/WP-009/*`: Contract, status, and handoff documentation.
- Updated:
  - `crates/taiz/src/lib.rs`: Exported `pub mod resilience;`.
  - `crates/taiz/src/lb/registry.rs`: Added `LoadBalancer::select_with_filter` per `ADR-008`.
  - `crates/taiz/src/pipeline/{mod,context,dispatch}.rs` and `crates/taiz/src/engine/pingora/mod.rs`: Additive pre-commit retry, timeout, and attempt outcome hooks (`ADR-008`).
  - `DECISIONS.md`, `IMPLEMENTATION_STATUS.md`, `integration/REGRESSION_STATUS.md`, `work-packages/WP-008/{STATUS,HANDOFF}.md`, `decisions/proposals/ADR-007-proposal-load-balancing-contracts-and-rng.md`.

## Tests
Toolchain & OS: `Pop!_OS 24.04 LTS` (`x86_64`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

- fmt: `cargo fmt --all -- --check` — exit `0`
- clippy: `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
- test: `cargo test --workspace --all-features --offline` — exit `0` (`60` passed, `0` failed, `0` ignored)
- check: `cargo check --workspace --all-targets --all-features --offline` — exit `0`
- docs: `cargo doc --workspace --all-features --no-deps --offline` — exit `0`
- integration/concurrency: `cargo test -p taiz --test health_resilience --offline` — exit `0` (`6` passed, `0` failed, `0` ignored)

## Dependencies/decisions/limitations
- Dependencies added: None (zero changes to `Cargo.toml` or `Cargo.lock`).
- License review: Unchanged from WP-005 (`DEPENDENCY_REGISTRY.md`).
- Decision Proposals: `ADR-008` (`decisions/proposals/ADR-008-proposal-health-resilience-and-pipeline-hooks.md`) — `Proposed` for owner review alongside WP-009.
- Known limitations: Retries on non-empty request bodies remain disabled until a body replay buffer exists in WP-006; active probe execution relies on callers/WP-010 supplying a concrete `ProbeTransport`; remote GitHub Actions CI run pending push.

## Acceptance recommendation
- [x] Ready for review (`Review Required` — all local gates pass)
- [ ] Blocked
- [ ] Accepted by authorized reviewer
