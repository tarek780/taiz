# WP-010 — Implementation Report (Network, TLS/mTLS & HTTP/3)

**Date:** 2026-12-28  
**Crate:** `crates/taiz-network` (`taiz::network`)  
**Status:** **`Review Required`**

| Capability | Classification | Notes |
| --- | --- | --- |
| DNS TTL/negative cache + single-flight + cancel | Implemented and production-tested | `CachingDnsResolver`, `StaticDnsResolver`, non-blocking `SystemDnsResolver` (`network_management.rs`) |
| TCP / UDP / Unix socket configs & limits | Implemented and tested | `TcpUpstreamConfig`, `TcpListenerConfig`, `UdpSocketConfig`, `SocketBufferConfig` |
| Pool identity compatibility (reuses Pingora pool) | Implemented and tested | `PoolIdentityKey` + private `engine::pingora::network_map` |
| Active health probe transport (`ProbeTransport`) | Implemented and production-tested | Real TCP & HTTP/1.1 probes (`NetworkProbeTransport`) |
| Graceful connection draining (`ConnectionTracker`) | Implemented and tested | RAII `ConnectionGuard`, admission limits, drain deadline |
| TLS 1.2/1.3, custom CA, invalid cert rejection, mTLS, cert rotation | Implemented and production-tested (`feature = "tls-rustls"`) | `rustls 0.23.49`, `tokio-rustls 0.26.6`, `ring 0.17.14` (`live_tls_and_http3.rs`) |
| Inbound HTTP/3 (`quinn` + `h3` + `h3-quinn`) -> HTTP/1.1 upstream | Implemented and production-tested (`feature = "http3-quinn"`) | `QuinnH3Server`, `QuinnH3Provider`, independent client interop test (`live_tls_and_http3.rs`) |
| Outbound HTTP/3 | Deferred / Not implemented | Separated via `Http3Capabilities::outbound_supported = false` (belongs to WP-022) |
| Direct `pingora-rustls` wiring inside `PingoraEngine` | Deferred | Standalone `tls-rustls` is live-tested; `PingoraEngine` remains HTTP/1.1 without TLS feature |
