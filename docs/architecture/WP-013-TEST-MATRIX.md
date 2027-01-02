# WP-013 — Test Matrix

| Layer | Suite / File | Scope | Offline Execution Status |
| --- | --- | --- | --- |
| Unit / Domain | `crates/taiz-domain/tests/domain_contracts.rs` + doc-test | IDs, hosts, ports, routes, snapshot validation | Executed (pass) |
| Unit / Runtime | `crates/taiz/tests/runtime_lifecycle.rs` + unit tests | Lock-free reads, LKG, writer poison, generation leases | Executed (pass) |
| Contract / Engine | `crates/taiz/tests/engine_abstraction.rs` + `joint_integration.rs` | Descriptor, capabilities, lifecycle, WP-002/003/004 | Executed (pass) |
| Integration / Pingora | `crates/taiz/tests/pingora_adapter.rs` | Live HTTP/1.1 smoke, 502 upstream failure, shutdown | Executed (pass) |
| Integration / Pipeline | `crates/taiz/tests/http_pipeline.rs` | Streaming, concurrency, error redaction, pinned generation | Executed (pass) |
| Integration / Routing | `crates/taiz/tests/routing_upstream.rs` | Route precedence, canonical order, live Pingora + benchmark | Executed (pass) |
| Unit + Integration / LB | `crates/taiz-lb` (`lb_hardening.rs`) + `crates/taiz/tests/load_balancing.rs` | RR/SWRR/Random, `SelectionLease`, concurrency, telemetry outage, live Pingora + benchmark | Executed (pass) |
| Unit + Integration / Resilience | `crates/taiz-resilience` (`resilience_hardening.rs`) + `crates/taiz/tests/health_resilience.rs` | Health, breaker (`AdmissionLease`), retry, bulkhead, load shedding, outlier, fallback, rate-limit hook, hedge validator, live failover | Executed (pass) |
| Unit + Contract / Observability | `crates/taiz-observability` (`observability_foundation.rs`, `wp012_observability.rs`) + `crates/taiz/tests/observability_integration.rs` | Error chains, correlation, bounded metrics, W3C propagation, sampling, redaction, Prometheus text, diagnostics, cache/HTTP/3 mock contracts | Executed (pass) |
| Unit + Integration / Network | `crates/taiz-network/tests/network_management.rs` | DNS TTL/negative/single-flight, pool compatibility, TLS redaction/expiry/mTLS validation, HTTP/3 config validation, real TCP/HTTP `NetworkProbeTransport`, graceful drain | Executed (pass) |
| Unit + Integration / Config | `crates/taiz-config/tests/config_lifecycle.rs` | TOML parse/validation, inheritance, multi-error diagnostics, LKG, optimistic concurrency, diff, rollback, secrets redaction, debounced file watcher | Executed (pass) |
| Cross-crate E2E | `crates/taiz/tests/wp013_end_to_end.rs` | `taiz-config` -> `RuntimeStore` -> `SnapshotRouter` -> `taiz-lb` -> `taiz-resilience` -> `NetworkProbeTransport` -> `PingoraEngine` (live HTTP/1.1) -> hot reload v1->v2 -> `SelectionLease` -> `ConnectionTracker` drain -> Prometheus text | Executed (pass) |
| Live HTTP/3 / QUIC E2E | `crates/taiz-network/tests/live_tls_and_http3.rs` (`--features http3-quinn`) | Real UDP QUIC handshake, TLS 1.3 + ALPN `h3`, HTTP/3 inbound to HTTP/1.1 upstream forwarding, independent `h3-quinn` client interop, graceful shutdown, `0-RTT` disabled | Executed (pass) |
| Live HTTPS / mTLS E2E | `crates/taiz-network/tests/live_tls_and_http3.rs` (`--features tls-rustls`) | Real TLS 1.2/1.3 termination, upstream HTTPS, CA verification, invalid cert rejection, mTLS client cert verify, zero-downtime cert rotation | Executed (pass) |
| Live Prometheus HTTP E2E | `crates/taiz-observability/tests/prometheus_http.rs` | Real loopback HTTP/1.1 `/metrics` scrape (`200`), `404`/`405` handling, graceful shutdown | Executed (pass) |
| Live OTLP Export E2E | `crates/taiz-observability/tests/otlp_integration.rs` (`--features otlp`) | Real OTLP/HTTP `POST /v1/traces` against loopback collector, bounded queue, dead-collector failure isolation | Executed (pass) |
| Outbound HTTP/3 E2E | — | Proxy-to-upstream HTTP/3 | **Deferred** (`WP-022`) |
| OTLP Logs Export E2E | — | OTLP/HTTP log record export | **Deferred** |
| Pingora-native TLS (`pingora-rustls`) | — | Direct TLS termination inside `PingoraEngine` | **Deferred** (live TLS/mTLS covered by `taiz-network::tls_rustls`) |
| Production Cache E2E | — | Hit/miss/TTL/ETag/invalidation | **Deferred** (`WP-021`/`WP-022`) |
