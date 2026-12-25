# Taiz Error Handling & Observability Foundation (`WP-009-O`)

> Status: **Review Required**  
> Scope: Foundation only. Full OTLP delivery, dashboards, alerting, and production deployment telemetry remain deferred to **WP-012**.

## 1. Error Handling Conventions

- Library crates (`taiz-domain`, `taiz-observability`, `taiz-lb`, `taiz-resilience`, and `taiz` library modules) use **`thiserror`** with strongly typed domain/subsystem error enums.
- **`anyhow`** is used strictly at the application composition root (`crates/taiz/src/main.rs`) and never replaces typed library error contracts.
- Typed errors implement `taiz_observability::TaizErrorMetadata` exposing:
  - Stable machine-readable `code_str()` (e.g., `RESILIENCE_CIRCUIT_OPEN`, `LB_EMPTY_CANDIDATES`).
  - `subsystem()` and `operation()` context.
  - `ErrorCategory` (`Validation`, `Configuration`, `Routing`, `Selection`, `Resilience`, `Transport`, `Lifecycle`, `Telemetry`, `Internal`).
  - `ErrorKindClass` (`ExpectedOperational`, `ClientCaused`, `ProgrammingDefect`).
  - `is_retryable()` classification.
- Underlying causal chains are preserved with `#[source]` and cloneable `SharedErrorSource` rather than flattening errors into generic strings.
- Public errors never expose internal lock details, Pingora/Tokio internals, credentials, tokens, or raw payloads.

## 2. Error Code Ownership

| Crate / Subsystem | Prefix |
| --- | --- |
| `taiz-domain` | `DOMAIN_*` |
| `taiz-observability` | `OBS_*` |
| `taiz-lb` | `LB_*` |
| `taiz-resilience` | `RESILIENCE_*` |
| `taiz::runtime` | `RUNTIME_*` |
| `taiz::routing` | `ROUTING_*` |
| `taiz::pipeline` | `PIPELINE_*` |

## 3. Tracing & Logging Conventions

- Library crates emit structured `tracing` events and spans and **never** initialize a global subscriber.
- Global subscriber initialization (`try_init_local_subscriber`) belongs strictly in the composition root (`crates/taiz/src/main.rs`, gated behind the `subscriber` feature on `taiz-observability`).
- Span naming uses lowercase dotted `<subsystem>.<operation>` (e.g., `resilience.active_probe`, `lb.select`).
- Log levels:
  - `error`: unexpected internal failures or startup/reload failures preserving LKG.
  - `warn`: degraded operational transitions (outlier ejection, load shedding, telemetry drops).
  - `info`: significant lifecycle and state transitions (health/circuit transitions, generation publication, fallback served).
  - `debug`: per-attempt operational decisions (retry denials, bulkhead saturation, probe ticks).
- Never log secrets, authorization headers, cookies, tokens, or raw request/response bodies.
- Avoid duplicate error logging at every propagation layer.

## 4. Correlation Context

- `CorrelationContext` reuses existing `RuntimeGeneration`, `RouteId`, `UpstreamGroupId`, and `BackendId` without duplicating identifiers.
- Adds `RequestId`, `TraceId`, `SpanId`, optional `parent_span_id`, and `OperationScope`.
- Background tasks (`HealthProbe`, `RuntimeReload`, `Resilience`) use `CorrelationContext::for_background(...)` with `request_id: None` so HTTP request IDs are never fabricated for non-request work.

## 5. Metrics Foundation & Cardinality Restrictions

- Implemented via the thin engine-neutral `MetricsRecorder` trait + `AtomicMetricsRegistry` in `taiz-observability`, avoiding multiple overlapping metrics systems before WP-012.
- Covered operational metrics:
  - Request and upstream outcomes (count + latency, bounded `StatusClassLabel`).
  - Backend selection outcomes & post-selection feedback (count + latency, bounded `AlgorithmLabel`).
  - Active request reservations gauge (`+1` acquire / `-1` release).
  - Retry attempts & failover outcomes.
  - Circuit breaker & health state transitions + active probe outcomes.
  - Bulkhead in-flight gauge & admission rejections (`RejectionLabel`).
  - Outlier ejection/recovery events & fallback outcomes.
  - Runtime reload outcomes (`ReloadOutcomeLabel`) & telemetry drop counter.
- **Cardinality rule**: All metric dimensions are finite enums. `RequestId`, `TraceId`, raw URLs, headers, or arbitrary strings are forbidden as metric labels.

## 6. OpenTelemetry Integration Boundaries

- `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, and `tracing-opentelemetry` are **not** linked into `taiz-domain`, `taiz-lb`, or `taiz-resilience` (and are not yet cached offline in this workspace; full OTLP SDK wiring is deferred to WP-012).
- `OtelBoundaryConfig` and `ObservabilityProvider` in `taiz-observability` define the composition-root boundary supporting `CollectorMode::LocalOnly` (default, zero remote collector required) and future `CollectorMode::OtlpConfigured`.

## 7. Failure Isolation & Backpressure

- Telemetry must never block or fail the data plane.
- `BoundedTelemetryDispatcher` uses a bounded queue (`max_queue_capacity`, default 1024) and explicit non-blocking `BackpressurePolicy` (`DropNewest` default or `DropOldest`).
- Exporter failures, collector unavailability, and queue saturation increment the bounded drop counter and never affect load-balancing selection, reservation release, health transitions, circuit breakers, or fallback decisions.
- Graceful shutdown drains/flushes queued events up to a bounded `shutdown_timeout`.
