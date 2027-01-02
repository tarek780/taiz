# WP-016 / WP-017 — Defect Register

**Date:** 2027-01-02

| ID | Severity | Affected WP / File | Evidence | Impact | Action / Status |
|---|---|---|---|---|---|
| `D-001` | **Low** | `taiz-cache/tests/extended_cache.rs` | `cargo check --workspace --all-targets --offline` warned unused import `TcpStream` under default features | Compiler warning without `redis` feature | **FIXED** (gated `use std::net::TcpStream;` under `#[cfg(feature = "redis")]`) |
| `D-002` | **Medium** | `WP-017` / `crates/taiz/src/http3_bridge.rs` | `SharedHttp3Bridge::forward_http11` buffers bodies up to `max_request_body_bytes` | No incremental upload/download streaming across QUIC↔HTTP/1.1 hop | **Open — Accepted Limitation** (bounded to `10 MiB` default; `413` on overflow) |
| `D-003` | **Medium** | `WP-017` / `crates/taiz/src/http3_bridge.rs` | Uses `RuntimeStore`, `SnapshotRouter`, `LoadBalancer`, `taiz-cache`, `taiz-observability`; does not invoke `ResilienceCoordinator` retry/breaker hooks | HTTP/3 upstream hop lacks breaker/retry integration | **Open — Accepted Limitation** (tracked for follow-up hardening) |
| `D-004` | **Low** | `WP-016`/`WP-017` / `taiz-network/src/http3_quinn.rs` | `outbound_supported = false` | Outbound HTTP/3 (Taiz → HTTP/3 upstream) unavailable | **Deferred** (documented explicitly; never claimed supported) |
| `D-005` | **Low** | `WP-017` / local env | `curl 8.5.0` built without `HTTP3` | Single independent client library tested (`quinn`/`h3`/`h3-quinn`) | **Deferred** (requires HTTP/3-enabled `curl`/browser in CI) |
| `D-006` | **Low** | `WP-017` / `WP-017-PERFORMANCE-REPORT.md` | No release-mode comparative HTTP/1.1 vs HTTP/2 vs HTTP/3 load benchmark recorded | Comparative perf claims withheld | **Deferred** (run on target production hardware) |
| `D-007` | **Low** | `WP-017` / `taiz-network/src/http3_quinn.rs` | `QuinnH3Server` spawns dedicated `taiz-http3-quinn` single-thread Tokio runtime | Extra runtime thread per H3 listener | **Accepted** (preserves zero Pingora/Tokio coupling in `taiz-network`) |
| `D-008` | **Medium** | `taiz/tests/load_balancing.rs:347,377` | Regression caught by `cargo test --workspace --offline`: test asserted old 3-algorithm default registry and used `"consistent-hash"` as an unknown algorithm after LB expanded to 7 built-ins | Failing LB conformance integration test | **FIXED** (updated assertion to 7 canonical built-ins and replaced unknown name with `"nonexistent-algo"`; verified green in full `--all-features` run) |

## Summary Counts

- **Critical:** `0`
- **High:** `0`
- **Medium:** `3` (`1` fixed — `D-008`; `2` open accepted limitations — `D-002`, `D-003`)
- **Low:** `5` (`1` fixed — `D-001`; `4` deferred/accepted — `D-004`..`D-007`)
