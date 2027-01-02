# WP-016 / WP-017 — Security and Dependency Review

**Date:** 2027-01-02  
**Toolchain:** `rustc 1.100.0`, `cargo 1.100.0`, `Linux 7.1.5-76070105-generic x86_64`

## 1. Exact Resolved Dependency Versions & Licenses (`Cargo.lock`)

| Crate | Resolved Version | License | Scope | Notes |
|---|---|---|---|---|
| `quinn` | `0.11.12` | `MIT OR Apache-2.0` | `taiz-network` (`http3-quinn`) | Pure Rust QUIC transport |
| `quinn-proto` | `0.11.19` | `MIT OR Apache-2.0` | Transitive (`quinn`) | Sans-I/O QUIC protocol |
| `quinn-udp` | `0.5.16` | `MIT OR Apache-2.0` | Transitive (`quinn`) | UDP socket I/O |
| `h3` | `0.0.8` | `MIT` | `taiz-network` (`http3-quinn`) | RFC 9114 HTTP/3 + QPACK |
| `h3-quinn` | `0.0.10` | `MIT` | `taiz-network` (`http3-quinn`) | `h3` ↔ `quinn` bridge |
| `rustls` | `0.23.49` | `Apache-2.0 OR ISC OR MIT` | `taiz-network` (`tls-rustls`) | TLS 1.2/1.3 |
| `tokio-rustls` | `0.26.6` | `MIT OR Apache-2.0` | `taiz-network` (`tls-rustls`) | Async TLS adapter |
| `ring` | `0.17.14` | `ISC` / permissive | Transitive (`rustls`) | Avoids CMake/`aws-lc-sys` build dep |
| `pingora` | `0.9.1` | `Apache-2.0` | `taiz` (`engine::pingora`) | HTTP/1.1 & HTTP/2 proxy engine |
| `redis` | `1.8.6` | `BSD-3-Clause` | `taiz-cache` (`redis`) | Optional L2 distributed cache |

## 2. Unsafe & Secrets Audit

- **`unsafe` code in Taiz crates:** **0 occurrences** (`[workspace.lints.rust] unsafe_code = "forbid"` enforced across all 8 workspace crates). The single grep match for `unsafe` in `taiz-cache/src/policy.rs` is the string literal `"unsafe_method"` (HTTP method classification).
- **Hardcoded private keys / secrets:** **0 occurrences** in source or test fixtures. TLS tests generate ephemeral P-256 certificates at runtime via `openssl` in temp dirs and delete them on `Drop`.
- **Log & metric redaction:** `RedactedPrivateKey`, `RedisCacheConfig::fmt`, and `CacheKey::fmt` redact sensitive values. Zero raw URLs, query strings, cookies, or auth headers appear in metric labels.

## 3. Security & Resource Limit Enforcement

| Threat | Enforcement | Status |
|---|---|---|
| UDP connection flood | `max_active_connections` (default `1024`) -> `connecting.refuse()` + `rejected_connections` counter | **PASS** (edge firewall still recommended) |
| Stream exhaustion | `max_concurrent_bidi_streams` (`100`), `max_concurrent_uni_streams` (`16`) | **PASS** |
| QPACK / header bomb | `qpack_max_table_capacity` (`4096`), `max_header_count` (`128`), `max_header_bytes` (`64 KiB`) -> `431` | **PASS** |
| Body DoS | `max_request_body_bytes` (`10 MiB` default) -> `413` | **PASS** (tested live in `http3_data_plane.rs`) |
| 0-RTT replay | `enable_0rtt = false` default; enabling returns `UnsupportedCapability` | **PASS** |
| TLS downgrade / invalid certs | TLS 1.3 exclusive, ALPN `h3` required, `verify_cert = true` default | **PASS** (tested live in `live_tls_and_http3.rs`) |
| `Alt-Svc` blackhole | `format_alt_svc_header` returns `None` when disabled/unhealthy | **PASS** |
| Offline vulnerability scan | `cargo-audit` not installed in local environment | **NOT VERIFIED** |
