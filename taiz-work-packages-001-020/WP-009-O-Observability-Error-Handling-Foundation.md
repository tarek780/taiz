# WP-009-O — Observability & Error Handling Foundation

**Status:** Review Required  
**Depends on:** WP-002, WP-003, WP-005, WP-006, WP-007, WP-008, WP-009  
**Blocks:** WP-010  
**Related:** WP-012 — Full Observability

## Objective

Establish consistent typed error handling and foundational instrumentation before WP-010. This work does not replace the full production Observability scope in WP-012.

## Decisions

- Adopt Rust `tracing` as the instrumentation foundation.
- Library crates emit spans/events but do not initialize a global subscriber.
- Subscriber, SDK, provider, and exporter initialization belongs at the application composition root.
- Keep OTLP exporters and remote collectors out of LB and Resilience crates.
- Keep errors typed and preserve source chains.
- Telemetry must never become a correctness dependency of the Data Plane.

## Audit

Inspect all crates for error types, swallowed/ignored errors, incorrect conversions, `unwrap`, `expect`, silent fallbacks, discarded Results, existing logs/metrics, and dependency compatibility.

Reuse WP-002 error contracts where appropriate. Do not mechanically replace every `unwrap` or `expect`; determine whether each is justified by an invariant.

Produce an audit report with findings, severity, impact, proposed fixes, and compatibility notes.

## Structured errors

- Preserve typed domain and subsystem errors.
- Reuse stable codes from WP-002 where applicable.
- Preserve source chains.
- Add operation/subsystem context without erasing causes.
- Distinguish expected operational failures from programming defects.
- Define retryability and backend-attribution classification where appropriate.
- Avoid generic strings as machine-readable errors.
- Avoid silent error discards.
- Do not expose internal engine types in public error contracts.

Use `thiserror` where appropriate. Use `anyhow` only at application/composition boundaries, not instead of domain contracts. Evaluate `tracing-error` rather than adding it automatically.

## Tracing

Evaluate compatible versions of `tracing`, `tracing-subscriber`, `tracing-opentelemetry`, and `tracing-error`.

Instrument routing, LB selection/feedback/leases, request outcomes, health transitions, Circuit Breaker, retry, failover, bulkhead, load shedding, outlier detection, fallback, runtime publication/reload, and Pingora adapter boundaries.

Use appropriate levels: ERROR for actionable failures, WARN for handled abnormal conditions, INFO for lifecycle transitions, DEBUG for diagnostics, TRACE for detailed execution.

Avoid duplicate logging at every propagation layer. Redact secrets, credentials, tokens, authorization headers, and sensitive payloads.

## Correlation context

Reuse existing RequestContext and RuntimeGeneration contracts. Propagate Request ID, Trace ID, Span ID, generation, route/backend IDs, operation, and attempt identity where available.

Do not create duplicate identifiers. Background tasks and health checks need their own context when no HTTP request exists.

Never use unbounded IDs or arbitrary paths as metric labels.

## Metrics foundation

Prepare bounded metrics for request/upstream outcomes and latency, selection, retries, failovers, circuit states, health probes, reservations, bulkhead utilization/rejection, load shedding, outlier ejection/recovery, fallback, and runtime reload/publication.

Define metric names, units, ownership, and dimensions. Avoid duplicate counters/gauges and high-cardinality labels. Decide between OpenTelemetry Metrics API and a thin internal abstraction based on actual needs.

## OpenTelemetry boundary

Evaluate compatible versions of `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, and `tracing-opentelemetry`.

- Configure SDK/providers/exporters at the composition root.
- Keep exporters out of engine crates.
- Support local operation without a collector.
- Keep vendor/backend choice independent of business logic.
- Verify actual version and feature compatibility.

## Failure isolation

- Exporter or collector failure must not break request processing.
- Queues must be bounded.
- Define backpressure and saturation behavior.
- Avoid blocking synchronous exporters on request paths.
- Define shutdown/flush behavior.
- Document telemetry loss under overload.
- Instrumentation failure must not leak LB reservations or Bulkhead permits or alter health, retry, or circuit decisions.

Do not claim lossless telemetry unless it is guaranteed.

## Tests

Test error classification/source preservation, context propagation, span relationships, state-transition instrumentation, metric correctness/cardinality, redaction, exporter failure, collector outage, queue saturation, shutdown, permit/lease cleanup, and absence of telemetry dependencies in correctness paths.

Use test subscribers and in-memory exporters where suitable.

## Deferred to WP-012

Production OTLP deployment, collector operations, vendor integrations, dashboards, alerts, retention/storage, full sampling strategy, SLOs, and telemetry administration remain in WP-012.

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

Report dependency versions, feature combinations, failure-isolation tests, and platform limitations.

## Acceptance

Accept only when error conventions are consistent, important paths are instrumented, context is propagated, metric cardinality is bounded, SDK/exporter ownership is clear, telemetry failure is isolated, sensitive data is not emitted, tests pass, and WP-012 deferrals are explicit.

**Status remains Review Required until independently reviewed.**
