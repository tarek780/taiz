# WP-013 — Integration & Production-Readiness Report

**Date:** 2026-12-28  
**Verdict:** **`Blocked` / `Review Required`** (offline core verified; live HTTP/3, live TLS/mTLS, and live OTLP export blocked on external crates not present in local offline cache).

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

## Deviations & Blockers

1. **Pingora hook order:** `upstream_peer` selects the upstream backend and maps `PeerOptions` before connecting; `fail_to_connect` drives pre-commit retry/failover via `ResilientDispatcher::plan_retry`; `logging` finalizes attempt feedback and `RequestOutcome`.
2. **HTTP/3 Gate:** `taiz-network::http3::DeferredQuinnH3Adapter` enforces TLS 1.3 / ALPN `h3` / `enable_0rtt = false` invariants but does not bind a live QUIC UDP listener until `quinn`, `h3`, and `h3-quinn` are fetched.
3. **TLS/mTLS Gate:** Policy validation, key redaction, and expiry monitoring are verified; live TLS termination/upstream sockets await `pingora-rustls` / `x509-parser`.
4. **OTLP Gate:** Local tracing, bounded async dispatch, W3C propagation, sampling, redaction, and Prometheus text rendering are verified; live OTLP export awaits `opentelemetry*` / `tracing-opentelemetry`.
5. **Cache Gate:** Only `CacheTelemetrySink` contracts exist (mock-tested). Production cache belongs to `WP-021`/`WP-022`.

## Operational Troubleshooting Notes

- `CONFIG_VALIDATION_FAILED`: inspect `ValidationReport::diagnostics()` (`field_path`, `code`, `related_fields`); active LKG generation stays intact.
- `NETWORK_RESOURCE_EXHAUSTED` / `RESILIENCE_BULKHEAD_REJECTED`: inspect `taiz_bulkhead_inflight`, `taiz_rejections_total`, and `ConnectionTracker`.
- `ExporterHealthStatus::Degraded`: collector unreachable or queue saturated; `OperationalDiagnostics::accepts_traffic()` remains `true` so traffic is unaffected.
