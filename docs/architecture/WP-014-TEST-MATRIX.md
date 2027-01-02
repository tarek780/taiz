# WP-014 & WP-015 — Cache Test Matrix

| Suite / File | Coverage | Status |
|---|---|---|
| `crates/taiz-cache/tests/cache_foundation.rs` | `no-store`, `private`, `s-maxage > max-age`, `Vary` isolation, `Vary: *`, `Set-Cookie`, `Authorization`, `Cookie`, `no-cache`, unsafe methods, `ETag` `If-None-Match` (`304`), `Last-Modified` `If-Modified-Since` (`304`), redacted key `Debug`/`Display`, deterministic LRU eviction (`ManualCacheClock`), TTL expiry, tag purge, `NamespaceGeneration`, `SingleFlight` coalescing & drop safety | **Executed (5/5 pass, `0.05s`)** |
| `crates/taiz-cache/tests/cache_providers.rs` | Shared `run_provider_conformance_suite` on `MemoryCacheStore` + `DiskCacheStore`, L3 disk persistence across reopen, stale `.tmp` cleanup, checksum corruption self-healing, `TieredCache` L1+L3 promotion & L2 outage fail-open, `RevalidationGuard` stampede bound, RFC 5861 `can_serve_stale_if_error` | **Executed (3/3 pass, `1.10s`)** |
| `crates/taiz/tests/cache_integration.rs` | **Live** `PingoraEngine` HTTP/1.1: cache miss -> upstream called once, cache hit -> `X-Taiz-Cache: HIT` (upstream count unchanged), `If-None-Match` -> `304`, `no-store`/`private`/`Set-Cookie` never cached, `taiz-config` `[cache]` validation & reload rejection | **Executed (2/2 pass, `0.04s`)** |
| L2 Redis live integration | Real Redis online/disconnect/TLS/auth | **Deferred** (no `redis` crate cached locally; optional) |
