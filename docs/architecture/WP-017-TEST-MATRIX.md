# WP-017 — HTTP/3 Test Matrix

| Suite / Test | Scope | Status |
|---|---|---|
| `taiz-network/tests/live_tls_and_http3.rs` | Live UDP QUIC + TLS 1.3 + ALPN `h3`, HTTP/3 -> HTTP/1.1 forwarding, independent `h3-quinn` client, graceful shutdown | Verified (pass) |
| `taiz/tests/http3_data_plane.rs` (`--features http3`) | Live HTTP/3 -> `SharedHttp3Bridge` -> `RuntimeStore` -> `SnapshotRouter` -> `taiz-lb` -> `taiz-cache` (MISS/HIT) -> HTTP/1.1 upstream, `Alt-Svc`, `404`, `413`, stats, graceful shutdown | **Executed (1/1 pass, `1.43s`)** |
| System `curl` HTTP/3 interop | External CLI HTTP/3 client | **Not available** (`curl 8.5.0` built without `HTTP3`) |
| Outbound HTTP/3 | Proxy -> HTTP/3 upstream | **Deferred** (`outbound_supported = false`) |
