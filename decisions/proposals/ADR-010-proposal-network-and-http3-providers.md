# ADR-010 — Network & Connection Management Architecture and HTTP/3 Provider Selection (`WP-010`)

- **Status:** Proposed (`Review Required`)
- **Date:** 2026-12-28
- **Scope:** WP-010 (`taiz-network` crate + Pingora adapter integration + HTTP/3 provider evaluation)

## 1. Context

WP-010 introduces connection and network management for Taiz: DNS resolution, TCP/UDP/Unix sockets, connection pool policy boundaries, TLS/mTLS configuration and rotation contracts, active health probe transport (`ProbeTransport`), graceful connection draining, bounded network observability, and an independent HTTP/3 adapter architecture that does **not** wait for native Pingora HTTP/3 support.

### Repository & Pingora `0.9.1` Audit Findings

Inspected directly from `Cargo.lock` and local registry sources:

| Capability | Pingora `0.9.1` Status | Taiz Strategy |
| --- | --- | --- |
| HTTP/1.1 & HTTP/2 upstream/downstream | Available (`pingora-core`, `pingora-proxy`, `h2 0.4.21`) | **Reuse** inside `crates/taiz/src/engine/pingora` |
| Upstream connection pooling | Available (`pingora-pool 0.9.1`, `PeerOptions::idle_timeout`, `max_h2_streams`) | **Reuse**; Taiz owns only `PoolIdentityKey` & compatibility policy |
| TCP keepalive & timeouts | Available (`TcpKeepalive`, `PeerOptions::{connection_timeout, read_timeout, write_timeout}`) | **Reuse** via `PeerOptions` mapping in Pingora adapter |
| TLS termination & upstream TLS | Feature-gated (`rustls` / `openssl` / `boringssl` / `s2n`; disabled in current offline lockfile) | **Policy & contracts** in `taiz-network`; provider wiring behind adapter |
| Native HTTP/3 / QUIC | **Not available** in `pingora-core 0.9.1` | **Independent adapter** behind `Http3Provider` trait |
| DNS TTL cache + negative cache + single-flight | Not exposed as a standalone product-owned contract | **Thin policy & cache** in `taiz-network::dns` over pluggable `DnsResolver` |
| Active probe transport (`ProbeTransport`) | Not provided for `taiz-resilience` | **Implemented** in `taiz-network::probe` (TCP + HTTP/1.1 + HTTPS hook) |

### Offline Build Environment Note

Available in the local offline Cargo registry cache: `pingora 0.9.1`, `tokio 1.54.2`, `socket2 0.6.7`, `rustls 0.23.49`, `rustls-webpki 0.103.17`, `rustls-pki-types 1.16.0`, `tokio-rustls 0.26.6`, `ring 0.17.14`, `webpki-roots 1.0.12`, `hyper 1.13.1`.  
**Not present** in the local offline registry cache (requires network fetch to enable live binaries): `quinn`, `h3`, `quiche`, `hickory-resolver`, `x509-parser`, `pingora-rustls`.

## 2. HTTP/3 Provider Evaluation: `cloudflare/quiche` vs `quinn-rs/quinn` + `hyperium/h3`

| Criterion | Candidate A: `cloudflare/quiche` | Candidate B: `quinn` + `h3` |
| --- | --- | --- |
| Architecture / I/O model | Sans-I/O C/Rust FFI state machine; caller must manually drive UDP recv/send loop, timers, and congestion pacing | Pure-Rust async transport (`quinn`) on Tokio UDP sockets + pure-Rust HTTP/3 framing (`h3`) |
| TLS integration | Bundles/requires BoringSSL (`boring`/C build toolchain, CMake, Perl) | Native `rustls 0.23` (`ring` or `aws-lc-rs`), already aligned with `Cargo.lock` cache (`rustls 0.23.49`, `ring 0.17.14`) |
| Streaming & backpressure | Manual buffer/event polling loop; higher integration complexity | Idiomatic async streams, Tokio cancellation on drop, built-in QUIC flow control |
| QPACK & HTTP/3 compliance | Mature (battle-tested at Cloudflare edge) | Mature (`h3` + `quinn` used widely across Rust ecosystem) |
| Safety & `unsafe_code = "forbid"` | Heavy C/FFI surface (`BoringSSL`) | Pure Rust public path; `taiz-network` itself stays `unsafe_code = "forbid"` |
| License | `BSD-2-Clause` | `MIT OR Apache-2.0` (matches Taiz license directly) |
| Maintenance & Linux support | Actively maintained; complex native build | Actively maintained; zero native C++ build dependency on Linux |
| Outbound HTTP/3 | Supported | Supported (independent from inbound capability via `h3::client`) |

## 3. Decision

1. **Create `crates/taiz-network`** as the engine-neutral connection & network management crate depending only on `taiz-domain`, `taiz-observability`, `thiserror`, and `tracing` (zero Pingora, Quinn, h3, quiche, or Tokio leakage).
2. **Select `quinn` + `h3` (Candidate B)** as the **target HTTP/3 provider** behind `taiz_network::http3::Http3Provider`, because it is pure Rust, `MIT OR Apache-2.0`, aligns with `rustls 0.23` / `ring`, integrates cleanly with Tokio async streaming and cancellation, and avoids BoringSSL build complexity.
3. **Keep Inbound and Outbound HTTP/3 strictly separate** in `Http3Capabilities` (`inbound_enabled` vs `outbound_enabled`). Initial target is **inbound HTTP/3 -> HTTP/1.1 or HTTP/2 upstream**. Outbound HTTP/3 remains independently gated.
4. **Reuse Pingora `0.9.1`** for HTTP/1.1 & HTTP/2 listeners, upstream sockets, TCP keepalive, timeouts, and connection pooling inside `crates/taiz/src/engine/pingora`. Do **not** implement a duplicate connection pool or custom QUIC/QPACK/TLS cryptography.
5. **Security defaults:** `verify_cert = true`, `verify_hostname = true`, `allow_insecure_skip_verify = false`, `min_tls_version = Tls12` (`Tls13` required for HTTP/3), `enable_0rtt = false`, private keys redacted from `Debug`/logs/errors/telemetry.
6. **Future Pingora native HTTP/3 path:** If Pingora later adds native HTTP/3 support, evaluate it against `quinn` + `h3` behind `Http3Provider` without changing `taiz-domain`, `routing`, `taiz-lb`, or `taiz-resilience`.
7. **Offline-first implementation status:** All engine-neutral contracts, bounded TTL/negative/single-flight DNS cache + non-blocking system resolver, TCP/UDP/Unix socket management, pool compatibility enforcement, TLS/mTLS policy & expiry monitor, HTTP/3 adapter contract & safety validator, real TCP/HTTP/1.1 `ProbeTransport`, graceful draining lifecycle, bounded network metrics, and Pingora `PeerOptions` mapping are implemented and tested offline. Live `quinn`/`h3` UDP wire crate linking is deferred to a feature-gated adapter once crates are available in the Cargo cache.
