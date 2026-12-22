# WP-009 Specification — Health & Resilience Engine

## 1. Objective
Implement product-owned health and resilience mechanisms:
1. active and passive health assessment;
2. backend eligibility decisions for WP-008;
3. circuit-breaker state machines;
4. bounded retry/failover decisions;
5. timeout/deadline and retry-budget policies;
6. typed outcomes and deterministic tests.

Health and circuit breaker are separate state machines. Health asks whether policy currently considers a backend usable; circuit breaker asks whether recent request outcomes justify temporarily stopping attempts. A backend may be healthy with an open circuit, or unhealthy with a closed circuit.

## 2. Mandatory prerequisite inspection
Verify actual repository state and accepted APIs for WP-001..WP-008, especially:
- WP-007 candidate identity and endpoint types;
- WP-008 selection and eligibility seam;
- WP-003 generation/snapshot semantics;
- WP-006 body replay, idempotency, response-commit and cancellation capabilities;
- WP-010 connection/probe transport ownership;
- WP-012 bounded telemetry interface, if available.

Do not infer acceptance from conversation or package templates. If an API is absent, mark the relevant implementation blocked and propose a minimal contract; do not invent it.

## 3. Active health checks
Define a probe policy and runner abstraction supporting:
- interval and timeout;
- success/failure thresholds;
- initial/unknown state;
- optional bounded jitter;
- per-backend configuration;
- typed probe outcomes;
- bounded concurrency, cancellation and shutdown.

Probe execution is isolated from request handling. No unbounded task spawning, per-backend unbounded timers, or unbounded queues. The probe transport must use the approved WP-010 seam. WP-009 must not create a second DNS/TLS/socket/network stack.

## 4. Passive health
Observe real upstream outcomes through an engine-neutral interface:
- connect failures;
- explicitly configured response/status classifications;
- timeouts;
- safely classifiable transport/protocol failures.

Do not classify every 4xx/5xx as backend failure by default. Classification is explicit. Client cancellations and client-caused failures do not count against backend health.

## 5. Health states and lifecycle
At minimum define Unknown/Initial, Healthy and Unhealthy (use workspace naming conventions). Threshold transitions must be deterministic, race-safe and tested. State retention/reset across runtime generations is explicit. Late probe results must be validated against backend identity and policy/state epoch. Removed backend state must be cleaned up with bounded memory behavior.

## 6. Eligibility integration
- WP-007 provides immutable configured candidates.
- WP-009 derives an immutable eligibility-filtered view tied to the same request-pinned runtime generation.
- WP-008 selects from that view.
- Never mutate WP-007's snapshot or silently restore excluded candidates.
- No eligible candidates is a typed outcome.
- Ordinary eligibility must not bypass half-open trial admission limits.

## 7. Circuit breaker
Implement Closed, Open and Half-Open states with configurable:
- failure threshold/window;
- open duration;
- half-open trial/admission limit;
- success condition for closing;
- optional slow-call threshold only if reliable timing exists;
- per-backend or explicitly documented scope.

Admission and outcome recording must be race-safe. Every admission/outcome is associated with a breaker epoch so late results from an older epoch cannot close or mutate a newer state. Clock is injectable. Cancellation/neutral outcomes have explicit semantics. Circuit breaker does not schedule health probes.

## 8. Retry and failover decisions
Define a decision engine with:
- explicit retryable failure classifications;
- maximum attempts;
- per-try and overall deadlines;
- bounded backoff and injectable jitter;
- retry budget;
- bounded failover attempts;
- attempted-backend exclusion.

Safety rules:
- Never retry non-idempotent requests unless replay/idempotency safety is explicitly established.
- Never retry after downstream response bytes are committed.
- Never retry client cancellation.
- Do not treat all 5xx responses as retryable by default.
- Respect remaining overall deadline and retry budget.
- Never loop indefinitely.
- Failover asks WP-008 to select again from remaining eligible candidates; WP-009 does not implement a private LB algorithm.

Actual retry execution is integrated with WP-006 only to the extent its real body replay and response-commit capabilities support it. If these are absent, restrict retries to safe pre-commit failures with replayable/empty bodies.

## 9. Timeouts and overload
Define distinct policy values for:
- connect timeout (applied by WP-010);
- per-try upstream timeout (applied by WP-006/adapter);
- overall request/upstream deadline;
- health-probe timeout.

WP-009 decides policy; it does not implement socket timers. Retry budgets must be bounded and have explicit scope (backend/group/process). Any admission/overload decision must not introduce unbounded queues or block the request path.

## 10. Generation and observability
In-flight requests retain policy from their pinned WP-003 generation. New requests use the new generation. Late probe/outcome updates are epoch-checked. Bounded events/metrics may be emitted through a narrow interface, but remote telemetry availability must never be required for decisions.

## 11. Non-goals
- Route matching/candidate construction (WP-007).
- Backend selection algorithms (WP-008).
- HTTP parsing/forwarding/body-buffer implementation (WP-006).
- DNS/TLS/socket/connection-pool implementation (WP-010).
- Telemetry exporter/backend (WP-012).
- Distributed health consensus/shared cross-process state.
- UI, Marketplace, AI, WASM, Kubernetes control plane.
- Adaptive latency routing without a separately accepted measurement contract.

## 12. Dependencies
No new dependency is approved by this package. Reuse existing workspace runtime, clock, synchronization and telemetry abstractions. Any new async/timer/RNG/metrics dependency requires exact-version and transitive-license/security/maintenance review plus a Decision Proposal.

## 13. Deliverables
Health state machine; bounded active probe abstraction; passive classifier; eligibility filter; circuit breaker; retry/failover decision engine; timeout/deadline and retry-budget policies; generation/epoch-safe lifecycle; tests; dependency/decision records; handoff.

## 14. Acceptance
Prerequisites verified; health and breaker independently tested; probes bounded/cancellable; passive classification explicit; WP-009 filters before WP-008; breaker races/stale epochs tested; unsafe retries prevented; attempts/budgets/deadlines bounded; state cleanup safe; no Pingora or connection-stack leakage; workspace fmt/clippy/test/check/docs/CI pass; architecture review and handoff complete.
