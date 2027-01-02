# WP-015 — Cache Provider Audit

**Date:** 2027-01-02  
**Status:** Complete (pre-implementation audit for `WP-015`)

## 1. WP-014 Baseline Verified in Repository

- `crates/taiz-cache` provides engine-neutral contracts (`CacheKey`, `CacheMetadata`, `CacheEntry`, `CachePolicy`, `CacheDecision`, `CacheLookup`, `CacheStore`, `CacheError`, `CacheMetrics`, `SingleFlight`, `invalidation`).
- Modular eviction algorithms in `crates/taiz-cache/src/eviction/` (`EvictionStrategy` trait + `lru.rs`), mirroring `taiz-lb::algorithms`.
- Modular storage providers in `crates/taiz-cache/src/providers/` (`memory.rs` L1 bounded LRU, `disk.rs` L3 persistent atomic-file store).
- Live Pingora integration in `crates/taiz/src/engine/pingora/cache_adapter.rs` wired into `PipelineProxy` (optional, disabled by default).

## 2. Candidate Backend Evaluation

| Tier | Candidate | Decision | Rationale |
|---|---|---|---|
| L1 (Process-local memory) | `MemoryCacheStore` (`lru` + `parking_lot` + `bytes`) | **Implemented** | Zero network hop, hard entry/byte/object bounds, deterministic clock testing, pluggable `EvictionStrategy`. |
| L2 (Distributed) | Redis (`redis` / `fred`) | **Deferred** | No `redis` crate in local Cargo cache and no local Redis server for real integration tests. Never claim Redis support without a real tested client. Taiz runs fully without Redis. |
| L3 (Local persistent) | `DiskCacheStore` (atomic temp-file + `sync_all` + `rename` + `TZCH` SHA-256 envelope) | **Implemented** | Pure Rust (`std::fs` + `sha2`), zero C/C++ build deps, `0o700` Unix dir perms, SHA-256 filenames (no path traversal), corruption self-healing, bounded byte quota + pluggable eviction. |

## 3. Consistency & Failure Model

- **L1/L3 local:** Linearizable per-store (`LocalStrong`), zero cross-process sharing assumed.
- **Multi-instance L1/L2 (future):** Strictly **eventual** consistency.
- **Failure policy:** Default `FailOpen` — any provider error records `CacheOperation::ProviderError` and falls through cleanly to lower tiers or upstream.
