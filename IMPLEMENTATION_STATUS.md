# Implementation status

Last updated: 2026-12-25

> Reconciled against [`TAIZ-WORK-PACKAGES-001-020-INDEX.md`](TAIZ-WORK-PACKAGES-001-020-INDEX.md).  
> Status values: `Not Started` / `Ready` / `In Progress` / `Review Required` / `Accepted` / `Blocked`.

## Domain 01 — Proxy & Traffic Runtime

| Work package | Status | Notes |
|---|---|---|
| WP-001 Project Foundation | Accepted | Approved by user on 2026-12-08 after passing workspace checks. |
| WP-002 Domain Models & Contracts | Accepted | `crates/taiz-domain` (`std` only), extended with canonical `BackendCandidate` / `UpstreamCandidates`. |
| WP-003 Runtime Lifecycle | Accepted | `taiz::runtime` upgraded with `TaizErrorMetadata`, `ReloadOutcomeLabel` metrics, and `runtime.publish` tracing spans/events. |
| WP-004 Proxy Engine Abstraction | Accepted | `taiz::engine` upgraded with `TaizErrorMetadata`. |
| WP-005 Pingora Integration | Accepted | `taiz::engine::pingora` isolated from domain/LB/resilience; `.expect(...)` replaced with `NonZeroUsize::MIN`. |
| WP-006 HTTP Proxy Pipeline | Accepted | `taiz::pipeline` upgraded with `CorrelationContext` in `RequestContext`, `TaizErrorMetadata`, and `SharedErrorSource` chain preservation. |
| WP-007 Routing & Upstream Registry | Accepted | Reuses `taiz_domain::{BackendCandidate, UpstreamCandidates}`, adds `routing.resolve` tracing span, `TaizErrorMetadata`, and source-preserving conversion to `PipelineError`. |
| WP-008 Load Balancing Refactoring & Hardening | Review Required | Extracted into independent crate `crates/taiz-lb` (zero `taiz-resilience` / Pingora / Tokio coupling), isolated `algorithms/{round_robin,weighted_round_robin,random}.rs`, RAII `SelectionLease`, `SelectionFeedback`, `ActiveRequestTracker`, and hardening tests. |
| WP-009 Resilience Refactoring & Hardening | Review Required | Extracted into independent crate `crates/taiz-resilience` (zero `taiz-lb` / Pingora / Tokio coupling) with `health`, `breaker` (`AdmissionLease`), `retry`, `bulkhead`, `load_shedding` (fixed to use configured bulkhead limit), `outlier`, `fallback`, `rate_limit`, and `hedge` safety contracts; bridged in `crates/taiz/src/resilience_bridge.rs`. |
| WP-009-O Observability & Error Handling Foundation | Review Required | Added `crates/taiz-observability` (`TaizErrorMetadata`, `SharedErrorSource`, `CorrelationContext`, bounded `MetricsRecorder`/`AtomicMetricsRegistry`, `BoundedTelemetryDispatcher` failure isolation, `OtelBoundaryConfig`, `OBSERVABILITY.md`), `anyhow` composition root in `main.rs`, and end-to-end integration tests. |
| WP-010 Connection & Network Management | Not Started | Intentionally held until WP-008, WP-009, and WP-009-O review is completed. |
| WP-011 Runtime Configuration & Hot Reload | Not Started | Depends on WP-003 and WP-006–010. |
| WP-012 Full Observability | Not Started | Depends on WP-009-O (OTLP SDK/exporters deferred here). |
| WP-013 Integration & Production Validation | Not Started | Depends on predecessor MVP packages. |
