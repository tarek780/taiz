# WP-016 — HTTP/3 Repository Audit

**Date:** 2027-01-02  
**Status:** Complete (pre-implementation audit for `WP-016` / `WP-017`)

## 1. Existing Workspace State

Audited directly from source files in `/home/tarek/Desktop/proxy/taiz`:

| Crate / File | Current Reality | HTTP/3 Coupling / Gap |
|---|---|---|
| `taiz-network/src/http3.rs` | Engine-neutral `SelectedHttp3Provider`, `Http3Capabilities`, `Http3Config`, `Http3Provider` trait, `DeferredQuinnH3Adapter` | Already enforces TLS 1.3 exclusively, `h3` ALPN, `enable_0rtt = false` default, and flow-control bounds. |
| `taiz-network/src/http3_quinn.rs` | Real `quinn = "=0.11.12"` + `h3 = "=0.0.8"` + `h3-quinn = "=0.0.10"` inbound server (`QuinnH3Server`) + `http3_client_get` interop helper | **Gaps identified:** lacked `max_active_connections` admission cap, `max_header_count`/`max_header_bytes` (`431`) and `max_request_body_bytes` (`413`) enforcement, full header forwarding (including duplicates), `peer_addr`/`authority`/`scheme` metadata, `Alt-Svc` policy helper, and `Http3RuntimeStats` counters. |
| `taiz-network/src/tls_rustls.rs` | Real `rustls = "=0.23.49"` + `ring = "0.17.14"` with `RotatingCertResolver` | Reused directly for QUIC TLS 1.3 + ALPN `h3`. |
| `taiz/src/engine/pingora/` | Pingora `0.9.1` (`features = ["proxy"]`) HTTP/1.1 data plane + `cache_adapter.rs` | No native Pingora HTTP/3 listener in `0.9.1`. |
| `taiz/src/routing/`, `taiz-lb/`, `taiz-cache/`, `taiz-observability/` | Protocol-neutral shared components | Previously NOT wired to `QuinnH3Server`; WP-017 adds `crates/taiz/src/http3_bridge.rs` so HTTP/3 reuses the exact same `RuntimeStore`, `SnapshotRouter`, `LoadBalancer`, `taiz-cache`, and `taiz-observability` pipeline. |
| `taiz-config/src/schema.rs` | Supports `ListenerProtocol::Http3` and `http3_enable_0rtt` | Validates `min_version = "tls1.3"` when `protocol = "http3"`. |

## 2. Inbound vs. Outbound Status

- **Inbound HTTP/3 (client → Taiz → HTTP/1.1 upstream):** Implemented via `taiz-network::http3_quinn` and wired to shared Taiz pipeline via `taiz::http3_bridge` in `WP-017`.
- **Outbound HTTP/3 (Taiz → HTTP/3 upstream):** **Deferred** (`outbound_supported = false`). Not implied by inbound support.

## 3. Environment Interop Constraint

- Local `curl 8.5.0` reports `HTTP2` only (no `HTTP3` feature compiled in). Interoperability tests therefore use an independent `quinn` + `h3` + `h3-quinn` client (`http3_client_get` / multi-stream client helper) over real loopback UDP sockets with real TLS 1.3 certificates.
