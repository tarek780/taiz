# ADR-009 Proposal — Workspace crate extraction (`taiz-observability`, `taiz-lb`, `taiz-resilience`), structured error chains, and observability boundaries

- **Status:** Proposed for review (2026-12-25)
- **Work packages:** WP-009-O (Observability & Error Handling Foundation) and WP-008/WP-009 Refactor & Hardening (prior to WP-010)

## 1. Context

`crates/taiz` currently bundles runtime lifecycle, engine adapter, HTTP pipeline, routing, load balancing (`lb/`), and resilience (`resilience/`) inside a single crate, with `resilience::engine::ResilienceCoordinator` depending directly on `lb::LoadBalancer`. Error conversions across boundaries stringify underlying errors via `.to_string()`, discarding source chains. There is no shared `tracing` instrumentation, correlation context, or bounded metrics foundation.

## 2. Crate topology & dependency direction

Extract three independent workspace crates while keeping `crates/taiz` as the composition, pipeline, routing, and Pingora adapter root:

- `crates/taiz-domain`: remains zero-third-party-dependencies (`std` only); owns `BackendCandidate` and `UpstreamCandidates` alongside existing `UpstreamGroup`, `Route`, `RuntimeGeneration`, IDs, and `DomainError`.
- `crates/taiz-observability`: depends on `taiz-domain`, `thiserror = "=2.0.24"`, and `tracing = "=0.1.45"` (optional `"subscriber"` feature for `tracing-subscriber = "=0.3.24"` used only at composition roots/tests).
- `crates/taiz-lb`: depends on `taiz-domain`, `taiz-observability`, `arc-swap = "=1.9.5"`, `thiserror = "=2.0.24"`, `tracing = "=0.1.45"`. Zero dependency on `taiz-resilience` or Pingora.
- `crates/taiz-resilience`: depends on `taiz-domain`, `taiz-observability`, `arc-swap = "=1.9.5"`, `thiserror = "=2.0.24"`, `tracing = "=0.1.45"`. Zero dependency on `taiz-lb` or Pingora.
- `crates/taiz`: depends on `taiz-domain`, `taiz-observability`, `taiz-lb`, `taiz-resilience`, `arc-swap`, `pingora`, `thiserror`, `tracing`, `tracing-subscriber`, `anyhow = "=1.0.105"`. Bridges `taiz-resilience` eligibility + admission -> `taiz-lb` selection/lease -> `engine::pingora` request execution cleanly, and re-exports `observability`, `lb`, and `resilience`.

## 3. Thin metrics & OpenTelemetry boundary decision (WP-009-O §5–§6)

**Decision:** Use `tracing` + a thin internal bounded metrics & telemetry abstraction (`taiz_observability::MetricsRecorder` / `BoundedTelemetryDispatcher`) inside domain/LB/resilience crates rather than linking `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, and `tracing-opentelemetry` directly into data-plane library crates.

**Rationale:**
1. Enforces compile-time bounded metric dimensions (enumerated labels; `RequestId`, `TraceId`, and arbitrary URL paths cannot become metric tags).
2. Guarantees zero collector/exporter runtime coupling inside `taiz-lb`, `taiz-resilience`, and `taiz::routing`.
3. Allows lock-step OpenTelemetry SDK version alignment in WP-012 (`opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, and `tracing-opentelemetry` must share exact compatible minor releases, e.g. matching `0.27`+ / `opentelemetry-semantic-conventions`, which can be wired solely inside `taiz`'s WP-012 composition root via `ObservabilityProvider` + `TelemetryExporter`).
4. Guarantees local zero-collector operation and offline builds with zero network dependency.

## 4. Error handling & source-chain preservation

- All library error enums in `taiz-observability`, `taiz-lb`, `taiz-resilience`, and `taiz` adopt `#[derive(thiserror::Error)]`, stable machine-readable error codes, `TaizErrorMetadata` (`subsystem`, `operation`, `category`, `is_retryable`), and typed `Arc<dyn std::error::Error + Send + Sync>` / `#[source]` causal chains instead of `.to_string()` flattening.
- `anyhow` is restricted exclusively to binary/application composition boundaries (`crates/taiz/src/main.rs` and `ObservabilityRuntime` bootstrap).

## 5. Backpressure, failure isolation, and telemetry loss policy

- `BoundedTelemetryDispatcher` uses a fixed capacity queue (`max_queue_size`). On queue saturation (`try_send`), events are dropped immediately without blocking request threads (`DropPolicy::DropNewest` default or `DropOldest`), incrementing `telemetry_dropped_events_total`.
- Background worker handles exporter errors and panics without unwinding into data-plane threads; `shutdown(timeout)` drains queued events cleanly up to timeout.

## 6. Compatibility & rollback

- `taiz` re-exports `taiz_lb` as `taiz::lb`, `taiz_resilience` as `taiz::resilience`, and `taiz_observability` as `taiz::observability`; `taiz::routing` re-exports `BackendCandidate` and `UpstreamCandidates` from `taiz_domain`.
- Existing WP-001..WP-007 contracts remain preserved; error types and new LB/Resilience modules gain structured error chains, leases, feedback, bulkhead, concurrency limiters, load shedding, outlier detection, fallback, and observability hooks.
