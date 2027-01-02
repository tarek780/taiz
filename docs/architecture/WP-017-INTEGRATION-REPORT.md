# WP-017 — HTTP/3 Data-Plane Integration Report

**Date:** 2027-01-02  
**Status:** `Review Required` (inbound HTTP/3 implemented & integrated; outbound HTTP/3 deferred)

## 1. Architecture Summary

- **Provider boundary (`crates/taiz-network/src/http3_quinn.rs`):** `quinn = "=0.11.12"`, `h3 = "=0.0.8"`, `h3-quinn = "=0.0.10"`, `rustls = "=0.23.49"` (`ring` provider). Zero provider/Tokio types escape into public Taiz contracts.
- **Shared data-plane bridge (`crates/taiz/src/http3_bridge.rs`, behind `feature = "http3"`):** Reuses Taiz's exact `RuntimeStore`, `SnapshotRouter`, `taiz-lb::LoadBalancer` (`SelectionLease`), `taiz-cache` (`CacheStore` + RFC 9111/5861 policy), and `taiz-observability` (`CorrelationContext` + `CacheMetrics`). Zero duplicated routing, LB, cache, or telemetry logic.
- **Inbound vs. Outbound:**
  - **Inbound HTTP/3 (client → Taiz → HTTP/1.1 upstream):** Implemented and tested end-to-end.
  - **Outbound HTTP/3 (Taiz → HTTP/3 upstream):** **Deferred** (`outbound_supported = false`).

## 2. Hardening Added in WP-017

1. `max_active_connections` admission cap with `connecting.refuse()` and `rejected_connections` counter.
2. `max_header_count` / `max_header_bytes` enforcement returning **`431 Request Header Fields Too Large`**.
3. `max_request_body_bytes` enforcement returning **`413 Payload Too Large`**.
4. Full header preservation (duplicates retained), `authority`, `scheme`, and `peer_addr` propagation.
5. `format_alt_svc_header(port, max_age_secs, enabled_and_healthy)` ensuring `Alt-Svc` is never advertised when disabled or unhealthy.
6. `Http3RuntimeStats` / `Http3RuntimeStatsSnapshot` atomic low-cardinality counters.
7. Graceful shutdown via `endpoint.close(0, b"shutdown")` + `endpoint.wait_idle()`.

## 3. Known Limitations

- System `curl 8.5.0` lacks compiled-in HTTP/3; interoperability verified with independent `quinn`/`h3`/`h3-quinn` client.
- Request/response bodies in `SharedHttp3Bridge` are bounded-buffered up to `max_request_body_bytes` (no incremental upstream HTTP/1.1 chunked upload streaming yet).
- Outbound HTTP/3 and 0-RTT early data remain intentionally disabled/deferred.
