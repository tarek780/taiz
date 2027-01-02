# WP-013 — Integration & Production-Readiness Report

**Date:** 2027-01-01  
**Verdict:** **`Review Required`** (full core + live HTTP/3 inbound, live TLS/mTLS + cert rotation, live Prometheus HTTP scraping, and live OTLP trace/metric export implemented and verified locally; awaiting independent review and owner acceptance before `WP-014`. Outbound HTTP/3, OTLP logs, `pingora-rustls`, and `WP-021`/`WP-022` cache remain deferred).

## Verified Request Lifecycle

Real executed path in `crates/taiz/tests/wp013_end_to_end.rs`:

```text
TOML Source (taiz-config)
  -> ConfigManager::bootstrap / reload_from_source (v1 -> v2, LKG preserved)
  -> RuntimeStore (ArcSwap, pinned RuntimeHandle per request)
  -> PingoraEngine (live HTTP/1.1 loopback listener)
  -> ResilientDispatcher
  -> SnapshotRouter (taiz::routing)
  -> LoadBalancer (taiz-lb, SelectionLease RAII)
  -> ResilienceCoordinator (taiz-resilience, Health/Breaker/Outlier/Retry)
  -> NetworkProbeTransport (taiz-network, real TCP/HTTP active probes)
  -> Loopback HTTP/1.1 Upstreams (v1 -> v2 reload verified live)
  -> AtomicMetricsRegistry + render_prometheus_text + OperationalDiagnostics
```

## Deviations & Deferred Items

1. **Pingora hook order:** `upstream_peer` selects the upstream backend and maps `PeerOptions` before connecting; `fail_to_connect` drives pre-commit retry/failover via `ResilientDispatcher::plan_retry`; `logging` finalizes attempt feedback and `RequestOutcome`.
2. **HTTP/3 Gate:** Live **inbound** HTTP/3 is implemented in `taiz-network::http3_quinn` (`quinn` `0.11.12` + `h3` `0.0.8` + `h3-quinn` `0.0.10`, `enable_0rtt = false` default) and verified via `crates/taiz-network/tests/live_tls_and_http3.rs`. **Outbound** HTTP/3 upstream support is a separate capability deferred to `WP-022`.
3. **TLS/mTLS Gate:** Live TLS 1.2/1.3 termination, upstream HTTPS, CA verification, invalid cert rejection, mTLS, and zero-downtime cert rotation are implemented in `taiz-network::tls_rustls` (`rustls` `0.23.49` + `tokio-rustls` `0.26.6`, `ring` provider). Direct TLS inside `PingoraEngine` via `pingora-rustls` remains deferred.
4. **OTLP & Prometheus Gate:** Live Prometheus HTTP/1.1 scraping (`taiz-observability::prometheus_http::PrometheusHttpServer`, reusing `AtomicMetricsRegistry`) and live OTLP/HTTP trace/metric export (`taiz-observability::otlp_exporter::OtlpTelemetryHandle`, `opentelemetry` `0.27.1` / `opentelemetry-otlp` `0.27.0` / `tracing-opentelemetry` `0.28.0`) are implemented and verified locally. OTLP **logs** export remains deferred.
5. **Cache Gate:** Only `CacheTelemetrySink` contracts exist (mock-tested). Production cache belongs to `WP-021`/`WP-022`.

## Operational Troubleshooting Notes

- `CONFIG_VALIDATION_FAILED`: inspect `ValidationReport::diagnostics()` (`field_path`, `code`, `related_fields`); active LKG generation stays intact.
- `NETWORK_RESOURCE_EXHAUSTED` / `RESILIENCE_BULKHEAD_REJECTED`: inspect `taiz_bulkhead_inflight`, `taiz_rejections_total`, and `ConnectionTracker`.
- `ExporterHealthStatus::Degraded`: collector unreachable or queue saturated; `OperationalDiagnostics::accepts_traffic()` remains `true` so traffic is unaffected.
