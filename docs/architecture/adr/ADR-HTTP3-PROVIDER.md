# ADR-HTTP3-PROVIDER — HTTP/3 & QUIC Provider Selection (`WP-010` / `WP-013`)

- **Status:** Accepted for Inbound HTTP/3 (`Review Required` for workspace finalization)
- **Date:** 2026-12-28
- **Related:** `ADR-010` (`decisions/proposals/ADR-010-proposal-network-and-http3-providers.md`)

## Selected Versions (Verified in `Cargo.lock`)

- `quinn = "=0.11.12"` (`runtime-tokio`, `rustls-ring`, `MIT OR Apache-2.0`)
- `h3 = "=0.0.8"` (`MIT`)
- `h3-quinn = "=0.0.10"` (`MIT`)
- `rustls = "=0.23.49"` (`ring = "0.17.14"`, `std`, `tls12`)

*(Kept intentionally on `ring` rather than `aws-lc-rs` to avoid native CMake/`aws-lc-sys` build requirements on Linux.)*

## Candidates Evaluated

| Criterion | Option A: `quinn` + `h3` + `h3-quinn` (Selected) | Option B: `cloudflare/quiche` | Option C: `s2n-quic` + `h3` |
| --- | --- | --- | --- |
| Language & build | Pure Rust; no native C/C++ build dependency on Linux | Rust wrapper + BoringSSL (CMake/Perl/C++ build) | Rust + `aws-lc-rs`/`s2n-tls` (native crypto build) |
| Async / Tokio integration | Native Tokio UDP sockets, async streams, cancellation on drop | Sans-I/O state machine; caller drives event loop & pacing timers | Tokio async runtime support |
| TLS 1.3 & cert rotation | Native `rustls 0.23` (`RotatingCertResolver`) | BoringSSL | `s2n-tls` / `rustls` |
| License | `MIT OR Apache-2.0` / `MIT` (matches Taiz) | `BSD-2-Clause` | `Apache-2.0` |
| Outbound HTTP/3 | Separate capability (`outbound_supported = false` initially) | Separate | Separate |
| 0-RTT default | Disabled (`enable_0rtt = false`) | Disabled | Disabled |
| Real interop verified | **Yes** (`crates/taiz-network/tests/live_tls_and_http3.rs`) | Not tested | Not tested |

## Verification

`crates/taiz-network/tests/live_tls_and_http3.rs::real_http3_inbound_to_http11_upstream_interop_and_shutdown` starts a real UDP `QuinnH3Server` (TLS 1.3, ALPN `h3`, `enable_0rtt = false`), forwards inbound HTTP/3 to a real loopback HTTP/1.1 upstream, verifies the response via an independent `quinn`/`h3`/`h3-quinn` client, and shuts down cleanly.
