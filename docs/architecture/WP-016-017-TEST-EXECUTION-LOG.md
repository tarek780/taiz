# WP-016 / WP-017 — Test Execution Log

**Date:** 2027-01-02  
**Environment:** `Linux 7.1.5-76070105-generic x86_64`  
**Toolchain:** `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`

## Commands Executed & Exact Exit Codes

| Command | Exit Code | Result |
|---|---|---|
| `cargo fmt --all -- --check` | `0` | Clean, zero diffs |
| `cargo check --workspace --all-targets --offline` | `0` | Passed (`24.48s`); caught `D-001` unused import (fixed) |
| `cargo clippy --workspace --all-targets --offline -- -D warnings` | `0` | Zero warnings (`8.46s`) |
| `cargo test --workspace --offline` (initial run) | `101` | Caught `D-008` in `crates/taiz/tests/load_balancing.rs` (fixed) |
| `cargo test --workspace --all-features --offline` (post-fix) | `0` | **118 passed, 0 failed, 0 ignored** (full run includes live `http3_data_plane`, `live_tls_and_http3`, `cache_integration`, `redis`, `otlp`, `prometheus_http`, `wp013_end_to_end`, `load_balancing`, `health_resilience`, `http_pipeline`, `pingora_adapter`, `routing_upstream`, `runtime_lifecycle`) |
| `cargo doc --workspace --no-deps --offline` | `0` | Documented all 8 workspace crates (`1m 10s`) |

## Key Live Tests Verified

- `taiz::tests::http3_data_plane::http3_shared_pipeline_routes_caches_enforces_limits_and_shuts_down` — **ok** (`1.27s`)
- `taiz_network::tests::live_tls_and_http3::real_http3_inbound_to_http11_upstream_interop_and_shutdown` — **ok**
- `taiz_network::tests::live_tls_and_http3::real_https_mtls_validation_rejection_and_cert_rotation` — **ok**
- `taiz::tests::cache_integration::live_pingora_http11_cache_hit_miss_304_and_safety_rules` — **ok** (`0.05s`)
- `taiz::tests::load_balancing::shared_conformance_registry_and_config_validation` — **ok** (after `D-008` fix)
- `taiz::tests::health_resilience::live_pingora_failover_no_post_commit_retry_and_no_nonidempotent_retry` — **ok**
- `taiz::tests::http_pipeline::*` (6 tests, incl. streaming & pinned generation) — **ok** (`0.47s`)
- `taiz_cache::tests::extended_cache::redis_cache_store_live_integration_and_outage_isolation` — **ok**
