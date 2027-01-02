# WP-014 — Cache Repository & Pingora Audit

**Date:** 2027-01-02  
**Status:** Complete (pre-implementation gate for `WP-014`)

## 1. Existing Workspace State

Audited directly from source files in `/home/tarek/Desktop/proxy/taiz`:

| Area | Current Reality | Reuse / Gap |
|---|---|---|
| Workspace crates | `taiz`, `taiz-domain`, `taiz-observability`, `taiz-lb`, `taiz-resilience`, `taiz-network`, `taiz-config` (edition `2024`, MSRV `1.100`, `unsafe_code = "forbid"`) | No `taiz-cache` crate exists yet. |
| `taiz-observability/src/cache_contracts.rs` | Contains `CacheTier`, `CacheOperation`, `CacheProviderCapabilities`, `CacheTelemetrySink` | **Reuse directly** in `taiz-cache::metrics` (no duplicate telemetry types). |
| `taiz/src/engine/pingora/mod.rs` | `PipelineProxy` implements `ProxyHttp` hooks: `new_ctx`, `early_request_filter`, `request_filter`, `upstream_peer`, `upstream_request_filter`, `upstream_response_filter`, `fail_to_connect`, `error_while_proxy`, `fail_to_proxy`, `request_summary`, `logging` | Cache hook points fit cleanly into `request_filter` (lookup/hit/304), `upstream_response_filter` (response eligibility/headers), and `upstream_response_body_filter` (bounded streaming capture on EOF). |
| `taiz-config/src/schema.rs` | Strongly-typed TOML schema v1 (`runtime`, `defaults`, `listeners`, `upstreams`, `routes`, `dns`, `pool`, `resilience`, `observability`) | No `cache` section yet; must be added as optional for backward compatibility. |
| `taiz-resilience` | Provides health, circuit breaker, retry, bulkhead, load shedding, outlier, fallback | Cache remains decoupled; cache failures fail open by default. |
| `taiz/src/runtime.rs` | Atomic `ArcSwap` `RuntimeStore` + pinned `RuntimeHandle` per request | Cache policy stays compatible with generation pinning. |

## 2. Pingora `0.9.1` Cache Inspection

Inspected `/home/tarek/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/pingora-cache-0.9.1`:

- `pingora` `0.9.1` declares feature `cache = ["pingora-cache"]`, and `pingora-cache` `0.9.1` is already in `Cargo.lock`.
- `pingora-cache::memory::MemCache` is explicitly documented as: **`"For testing only, not for production use"`** — unbounded `HashMap<String, CacheObject>` with no byte/entry limits, no LRU eviction, and no TTL enforcement.
- `pingora-cache::storage::Storage` couples directly to `pingora_error::Result`, `CompactCacheKey`, `HandleHit`/`HandleMiss`, `std::any::Any`, `async_trait`, and `tokio::sync::watch`.
- `pingora-cache::cache_control` depends on `pingora_error` and `indexmap` / `regex`.

## 3. Risks Identified

1. **Cross-user / variant leakage:** Caching `Authorization`, `Cookie`, `Set-Cookie`, or `Vary: *` responses without strict checks risks leaking user data.
2. **Cache poisoning:** Ambiguous host/path/query normalization or missing `Vary` request header values in the key.
3. **Unbounded memory:** Storing streaming bodies without a hard `max_object_bytes` and `max_bytes` bound risks OOM.
4. **Stampede / waiter deadlock:** Concurrent misses on a hot key must fail/cancel gracefully without stalling waiters.
5. **Partial / corrupt bodies:** Responses must only be committed to cache once `eof == true` and no upstream error occurred.
6. **High-cardinality telemetry:** Raw URLs, cache keys, headers, and cookies must NEVER appear in logs, traces, or metric labels.

## 4. Reuse vs. Independent Implementation Decision

- **Reuse:**
  - `taiz-observability::cache_contracts` (`CacheTier`, `CacheOperation`, `CacheTelemetrySink`).
  - Mature cached crates: `bytes = "=1.12.2"`, `http = "=1.6.0"`, `httpdate = "=1.0.4"`, `lru = "=0.18.5"`, `parking_lot = "=0.12.5"`, `sha2 = "=0.10.9"`, `thiserror = "=2.0.24"`, `tracing = "=0.1.45"`.
  - Pingora's `ProxyHttp` lifecycle (`request_filter`, `upstream_response_filter`, `upstream_response_body_filter`) as the integration adapter.
- **Implement in `taiz-cache` (engine-neutral):**
  - Cache key normalization/hashing, RFC 9111/5861 metadata & decision engine, bounded L1 LRU `MemoryCacheStore`, bounded `SingleFlight`, invalidation/purge contracts, custom provider SDK contract, tiered orchestration, and L3 safe `DiskCacheStore`.
- **Do NOT use:**
  - `pingora-cache::memory::MemCache` (test-only, unbounded).
  - Do NOT expose `pingora-cache` types anywhere in `taiz-cache` or `taiz-domain`.
