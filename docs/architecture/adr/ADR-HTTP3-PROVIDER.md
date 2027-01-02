# ADR-HTTP3-PROVIDER — HTTP/3 & QUIC Provider Selection (`WP-010` / `WP-016` / `WP-017`)

- **Status:** Accepted for **Inbound HTTP/3** (`Review Required` for final owner sign-off)
- **Date:** 2027-01-02
- **Related:** `ADR-010`, `WP-014-ADR-RUNTIME-OWNERSHIP.md`, `WP-016-REPOSITORY-AUDIT.md`

## 1. Selected Versions (Verified in `Cargo.lock`)

- `quinn = "=0.11.12"` (`runtime-tokio`, `rustls-ring`, `MIT OR Apache-2.0`)
- `h3 = "=0.0.8"` (`MIT`)
- `h3-quinn = "=0.0.10"` (`MIT`)
- `rustls = "=0.23.49"` (`ring = "0.17.14"`, `std`, `tls12`, `Apache-2.0 OR ISC OR MIT`)

*(Retains `ring` over `aws-lc-rs` to avoid native CMake/`aws-lc-sys` build dependencies on Linux-first offline environments.)*

## 2. Architecture Diagram

```mermaid
flowchart LR
    C["HTTP/3 Client (UDP/QUIC/TLS 1.3)"] --> Q["QuinnH3Server (taiz-network::http3_quinn)"]
    Q -->|"Limits: conns/headers/body"| B["SharedHttp3Bridge (taiz::http3_bridge)"]
    B --> R["RuntimeStore (pinned RuntimeHandle)"]
    B --> RT["SnapshotRouter (taiz::routing)"]
    B --> LB["LoadBalancer + SelectionLease (taiz-lb)"]
    B --> CA["Memory/Tiered Cache (taiz-cache)"]
    B --> OB["Metrics + Correlation (taiz-observability)"]
    B --> UP["HTTP/1.1 Upstream"]
```

## 3. Candidates Evaluated

| Criterion | Option A: `quinn` + `h3` + `h3-quinn` (Selected) | Option B: `cloudflare/quiche` | Option C: `s2n-quic` + `h3` |
| --- | --- | --- | --- |
| Build & language | Pure Rust; zero C/C++ build dependency | Rust wrapper + BoringSSL (CMake/Perl/C++) | Native crypto build (`aws-lc-rs`/`s2n-tls`) |
| Tokio integration | Native Tokio UDP sockets & cancellation | Sans-I/O state machine; custom pacing loop | Tokio runtime support |
| TLS 1.3 & rotation | Native `rustls 0.23` (`RotatingCertResolver`) | BoringSSL | `s2n-tls` / `rustls` |
| License | `MIT OR Apache-2.0` / `MIT` | `BSD-2-Clause` | `Apache-2.0` |
| Outbound HTTP/3 | Separate / deferred (`outbound_supported = false`) | Separate | Separate |
| 0-RTT default | Disabled (`enable_0rtt = false`) | Disabled | Disabled |
| Real interop verified | **Yes** (`live_tls_and_http3.rs`, `http3_data_plane.rs`) | Not tested | Not tested |

## 4. Scope, Alt-Svc & Security Policy

- **Inbound scope (WP-017):** Dedicated UDP listener accepting HTTP/3 (TLS 1.3 + ALPN `h3`), translating headers/body/metadata into protocol-neutral types, and forwarding through Taiz's shared `RuntimeStore`, `SnapshotRouter`, `taiz-lb`, `taiz-cache`, and `taiz-observability` pipeline to HTTP/1.1 upstreams.
- **Outbound scope:** Explicitly **deferred** (`outbound_supported = false`).
- **0-RTT:** Disabled by default (`enable_0rtt = false`); attempting to start `QuinnH3Server` with `enable_0rtt = true` returns `UnsupportedCapability`.
- **Alt-Svc policy:** Emitted ONLY when HTTP/3 listener is enabled **and** healthy (`format_alt_svc_header(port, max_age_secs, true)` -> `h3=":443"; ma=3600`).
- **Bounded resource limits:**
  - `max_active_connections` (default `1024`) — excess connections closed immediately with `ERROR`.
  - `max_concurrent_bidi_streams` (default `100`), `max_concurrent_uni_streams` (default `16`).
  - `max_header_count` (default `128`), `max_header_bytes` (default `64 KiB`) — returns `431`.
  - `max_request_body_bytes` (default `10 MiB`) — returns `413`.
  - `max_idle_timeout` (default `30s`).
- **Sensitive data:** Private keys use `RotatingCertResolver` / `RedactedPrivateKey`; raw headers, cookies, auth tokens, and query strings are never logged or used as metric labels.
- **Graceful shutdown:** Stops accepting new connections, closes endpoint cleanly, and calls `endpoint.wait_idle()`.

## 5. Replacement Strategy

All `quinn`, `h3`, `h3-quinn`, and `tokio` types remain private to `crates/taiz-network/src/http3_quinn.rs`. Replacing the provider later (e.g., if Pingora adds native HTTP/3) requires zero changes to `taiz-domain`, `taiz-lb`, `taiz-resilience`, `taiz-cache`, or `taiz::routing`.
