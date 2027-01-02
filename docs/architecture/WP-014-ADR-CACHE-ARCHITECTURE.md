# ADR-014-A: Cache Architecture & Pingora Reuse Strategy

**Status:** Accepted  
**Date:** 2027-01-02  
**Context:** `WP-014` (Cache Foundation) & `WP-015` (Advanced Cache Providers)

## 1. Problem

Taiz needs a production-oriented, engine-neutral HTTP caching subsystem supporting bounded L1 memory caching, RFC 9111/5861 HTTP caching semantics, cache stampede protection, safe invalidation, and future multi-tier/distributed providers without leaking Pingora types into Taiz's core contracts.

## 2. Options Considered

1. **Directly expose and rely on `pingora-cache` `0.9.1`:**
   - *Pros:* Built into Pingora's proxy pipeline.
   - *Cons:* Leaks `pingora_error`, `CompactCacheKey`, `Storage`, and `tokio` into domain/cache contracts; built-in `MemCache` is explicitly marked *test-only, not for production use*; does not provide Taiz-owned bounded L1 LRU, deterministic clock testing, or engine-neutral provider SDK.
2. **Independent `taiz-cache` crate + thin adapter inside `taiz::engine::pingora`:**
   - *Pros:* Zero Pingora/Tokio coupling in `taiz-cache`; deterministic unit/contract testing with `ManualCacheClock`; real bounded L1 LRU (`lru` + `parking_lot`); clean custom provider SDK & multi-tier orchestration; `cache` disabled by default with zero overhead when off.
   - *Cons:* Requires a small adapter (`crates/taiz/src/engine/pingora/cache_adapter.rs`) translating between Pingora HTTP headers/body chunks and `taiz-cache` request/response inputs.

## 3. Decision

Adopt **Option 2**:

- Create `crates/taiz-cache` with focused single-responsibility modules:
  - `errors`, `clock`, `key`, `metadata`, `entry`, `policy`, `lookup`, `store`, `memory`, `singleflight`, `invalidation`, `metrics` (`WP-014`).
  - `provider`, `tier`, `disk`, `revalidation`, `conformance` (`WP-015`).
- Reuse `taiz-observability::cache_contracts` for all telemetry (zero duplicate metrics system, zero cache-key labels).
- Reuse `http`, `httpdate`, `bytes`, `lru`, `parking_lot`, and `sha2` (all Apache-2.0/MIT, already cached locally in Cargo).
- Keep `taiz-cache` completely free of `pingora` and `tokio` dependencies.
- Wire `taiz-cache` into `PipelineProxy` via `crates/taiz/src/engine/pingora/cache_adapter.rs` as an optional `Arc<TaizCacheRuntime>`. When disabled (`None`), proxy behavior is 100% unchanged.
- Fail open by default on cache backend errors (bypass to upstream + record `CacheOperation::ProviderError`).
- Streaming boundary for v1: responses are buffered into a bounded per-request accumulator only up to `max_object_bytes`. If a response exceeds `max_object_bytes`, encounters an error, or terminates without `eof`, the accumulator is dropped and the response is streamed through without caching.

## 4. Consequences

- Clean separation between cache policy, storage providers, and Pingora transport.
- Easy to swap or layer L1/L2/L3 providers without changing routing, LB, resilience, or domain contracts.
- Safe handling of secrets, `Vary`, `Authorization`, `Cookie`, `Set-Cookie`, `no-store`, and `private`.
