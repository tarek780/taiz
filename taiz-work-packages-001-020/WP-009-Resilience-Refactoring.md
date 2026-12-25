# WP-009 — Resilience Refactoring & Hardening

**Status:** Review Required  
**Depends on:** WP-002, WP-003, WP-005, WP-006, WP-007, WP-008  
**Blocks:** WP-010

## Objective

Refactor and harden existing Active/Passive Health, Circuit Breaker, Retry, and Failover. Add the agreed foundational resilience capabilities while preserving existing behavior unless a documented defect requires change.

## Mandatory decisions

- Extract into an independent workspace crate (suggested: `taiz-resilience`).
- Keep Resilience independent from Pingora and from a direct dependency on LB.
- Avoid circular dependencies.
- Separate subsystems into focused modules and files.
- Keep `mod.rs` files small.
- Keep telemetry separate from correctness.

## Suggested structure

```text
taiz-resilience/src/
  lib.rs
  config.rs
  error.rs
  policy.rs
  execution.rs
  outcome.rs
  health/{mod.rs,active.rs,passive.rs,scheduler.rs}
  circuit_breaker/{mod.rs,state.rs,strategy.rs}
  retry/{mod.rs,classifier.rs,backoff.rs,budget.rs}
  failover/{mod.rs,policy.rs}
  bulkhead/{mod.rs,concurrency.rs}
  load_shedding/{mod.rs,policy.rs}
  outlier/{mod.rs,detector.rs}
  fallback/{mod.rs,policy.rs}
```

Create modules only for responsibilities actually implemented or explicitly contracted.

## Audit

Inspect all existing behavior, call sites, state ownership, scheduling, cancellation, stale observations, error paths, dependencies, and tests. Establish baseline verification and record compatibility constraints.

## Existing capabilities

### Active and Passive Health

Review probe scheduling, timeouts, concurrency, cancellation, shutdown, stale results, generation changes, classification, observation windows, and recovery.

Do not treat every application error as proof of backend unhealthiness. Define which failures are attributable to the backend.

### Circuit Breaker

Support and test Closed/Open/Half-Open states, thresholds/windows, controlled probes, concurrent transitions, stale outcomes, cancellation, generation isolation, and recovery.

Keep Circuit Breaker distinct from Health. Document how both influence eligibility.

### Retry

Cover classification, maximum attempts, overall deadline, backoff/jitter, budgets, replay safety, cancellation, body replay constraints, and amplification prevention.

Retries must not exceed caller deadlines or configured budgets.

### Failover

Re-select through the higher-level LB integration contract. Avoid repeating a failed backend within the same attempt chain unless policy explicitly permits it. Respect eligibility, deadlines, retry budgets, and attempt identity.

## Bulkhead and concurrency limiting

Implement bounded concurrency controls for appropriate scopes such as Backend and Service.

- Isolate slow backends.
- Release permits on every terminal path.
- Prevent double release/leaks.
- Distinguish request concurrency from connection limits.
- Define overload behavior.
- Avoid one global semaphore becoming a cross-service failure domain.

Start with static limits. Prepare an extension point for adaptive concurrency; do not add a complex adaptive algorithm without separate evidence and review.

## Load shedding

Define saturation signals and thresholds, priority-aware admission where supported, deadline awareness, typed rejection outcomes, and bounded behavior.

Keep Load Shedding distinct from Rate Limiting.

## Outlier detection

Detect abnormal backend behavior using classified errors, latency deviation, and other justified signals.

Require minimum samples, bounded observation windows, configurable thresholds, bounded ejection, recovery/re-entry, stale/duplicate observation handling, group/generation isolation, and protection against ejecting every backend.

Do not mistake small samples or a shared outage for an individual backend outlier.

## Fallback contracts

Define engine-neutral fallback policies for cached response, static response, or alternate service providers.

Do not depend directly on the future Cache Engine. Define eligibility, replay/method semantics, response validity, security requirements, fallback failure, and loop prevention. Implement only what belongs in this WP.

## Rate Limiting ownership

Rate Limiting primarily belongs to Traffic/Security admission policy. Do not implement duplicate limiters in Resilience.

Document integration contracts and ownership. Token Bucket, Leaky Bucket, distributed quotas, and policy management may belong to a dedicated future scope.

## Hedged Requests

Prepare a design/contract only unless separately approved. Account for idempotency, replay safety, maximum parallel attempts, cancellation, deadlines, concurrency/retry budgets, per-attempt feedback, and amplification. Do not enable unrestricted duplicate execution.

## Integration ownership

- Routing: candidate resolution.
- Resilience: eligibility, health, circuit state, retry/failover, admission and execution resilience.
- LB: selection among eligible candidates.
- Proxy/transport: actual network operations.
- Cache/Security/Traffic: their own policy/provider responsibilities.

Connect through neutral contracts at a suitable higher-level boundary; no LB↔Resilience crate cycle.

## Tests

Cover health scheduling and cancellation, stale probes, circuit state concurrency, retry classification/deadlines/budgets/replay safety, failover exclusion, bulkhead isolation, permit lifecycle, load shedding, outlier sample/ejection/recovery, all-backend protection, fallback failure/loops, generation/group isolation, and typed error propagation.

## Dependency policy

Review mature Rust libraries, runtime primitives, licenses, maintenance, performance, and transitive dependencies before adding anything. Update `DEPENDENCY_REGISTRY.md`; reimplementation requires an ADR.

## Verification

Run and report actual results for:

```bash
cargo fmt --check
cargo check --workspace
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo test --workspace --all-features
cargo doc --workspace --no-deps
```

Benchmark relevant changed hot paths. Report platform limitations honestly.

## Acceptance

Accept only when the crate is independently structured, existing capabilities are preserved or changes documented, agreed foundational features are implemented/tested, deferred Rate Limiting/Hedging ownership is explicit, cancellation/deadlines/stale observations are safe, no Pingora leakage or dependency cycle exists, and tests/docs are complete.

**Status remains Review Required until independently reviewed.**
