# WP-017 — HTTP/3 Performance & Baseline Notes

**Date:** 2027-01-02  
**Environment:** Linux x86_64, Rust `1.100` (edition `2024`), `quinn = 0.11.12`, `h3 = 0.0.8`, `h3-quinn = 0.0.10`, `rustls = 0.23.49` (`ring`).

## Observations

- No fabricated throughput/latency claims are recorded here; formal release-mode comparative benchmarks (`HTTP/1.1` vs `HTTP/2` vs `HTTP/3` with `wrk`/`h2load`/dedicated QUIC load generator) should be captured on target production hardware.
- Functional latency/overhead baseline verified in debug test mode (`http3_data_plane.rs`): full TLS 1.3 + QUIC handshake, HTTP/3 routing, L1 cache MISS/HIT, `404`, `413`, and graceful shutdown all execute within sub-second loopback budgets.
- `taiz-cache` L1 hit avoids upstream TCP connect + HTTP/1.1 round-trip entirely for both Pingora HTTP/1.1 and HTTP/3 inbound requests.
