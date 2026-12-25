# WP-012 — Full Observability

**Status:** Planned  
**Depends on:** WP-009-O, WP-003, WP-005, WP-006, WP-010, WP-011  
**Blocks:** WP-013 and production operations

## Objective

Complete production-grade observability for Taiz using OpenTelemetry standards and Rust tracing, building on the foundation established by WP-009-O.

## Scope

- Traces, metrics, and structured logs.
- OTLP exporters and configuration.
- Sampling and propagation policy.
- Resource/service identity.
- Collector/backend integration guidance.
- Operational health and self-observability.
- SLO-oriented signals and alerting guidance.
- Telemetry security, retention, and backpressure behavior.

## Non-goals

- Building a proprietary telemetry storage platform.
- Making a remote collector mandatory for proxy operation.
- Putting telemetry export logic inside LB or Resilience algorithms.
- Shipping a full UI/dashboard product in Taiz core.

## Requirements

- Use OpenTelemetry-compatible interfaces and OTLP where suitable.
- Reuse WP-009-O instrumentation and naming; do not duplicate instruments.
- Configure SDK/providers/exporters at application composition boundaries.
- Support configurable exporters and local development without a collector.
- Define trace context propagation across inbound requests, upstream attempts, background tasks, and internal services.
- Define sampling defaults and controls; ensure error and important lifecycle traces are not unintentionally lost without a documented policy.
- Define service/resource attributes and stable instance identity.
- Define metric names, units, dimensions, cardinality budgets, and ownership.
- Expose operational metrics for Data Plane, Control Plane, runtime generations, connection pools, health, LB, Resilience, cache/security when available.
- Define exporter queues, backpressure, shutdown flush, and telemetry-loss behavior.
- Ensure exporter/collector outages never block or fail proxy traffic.
- Redact secrets and sensitive data.
- Document integration with common OpenTelemetry-compatible backends without coupling core logic to one vendor.

## Security and privacy

- Do not export credentials, tokens, raw authorization headers, or sensitive payloads.
- Define tenant/resource isolation for telemetry if multi-tenancy is introduced.
- Secure OTLP transport and credentials.
- Define retention and access-control responsibilities for the deployment environment.

## Tests

- End-to-end trace propagation.
- OTLP export with test collector or test exporter.
- Sampling behavior.
- Metric correctness and cardinality.
- Collector outage and queue saturation.
- Shutdown flush.
- Redaction.
- No impact on request path under telemetry failure.
- Resource attributes and instance identity.

## Acceptance

- Production telemetry configuration is documented and testable.
- Traces, metrics, and logs have consistent semantics.
- Exporter failure isolation is proven.
- Sampling, cardinality, security, and shutdown policies are explicit.
- WP-009-O foundation is reused.

## Deliverables

Telemetry runtime configuration, exporters, integration tests, operational guide, metric/trace catalog, and example deployment configuration.
