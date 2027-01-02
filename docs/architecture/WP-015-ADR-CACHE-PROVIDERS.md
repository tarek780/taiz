# ADR-015-A: Cache Providers, Tiering & Optional Distributed Cache

**Status:** Accepted  
**Date:** 2027-01-02  
**Context:** `WP-015` (Advanced Cache Providers, Distributed Cache & Operations)

## Decision

1. **Custom Rust Provider SDK (`taiz-cache::provider`):** Expose `CacheProvider`, `CacheProviderDescriptor`, `ConsistencyModel`, `FailurePolicy`, and reusable `run_provider_conformance_suite` so developers can implement custom Rust cache providers without knowing Pingora internals. (Distinct from Wasmtime plugins in `WP-018`.)
2. **Modular directory layout:** Mirror `taiz-lb::algorithms`:
   - `src/eviction/` — each eviction algorithm in its own file (`lru.rs`), implementing `EvictionStrategy`.
   - `src/providers/` — each storage backend in its own file (`memory.rs`, `disk.rs`), implementing `CacheStore`.
3. **L3 Disk Provider (`DiskCacheStore`):** Implement directly with safe SHA-256 hex filenames, `0o700` Unix permissions, versioned `TZCH` envelope with SHA-256 checksum, atomic write/sync/rename, bounded byte quota, and startup recovery that discards corrupt/stale `.tmp` files without crashing the proxy.
4. **L2 Distributed Redis Provider:** **Explicitly deferred** until `redis` client crate + live integration environment are approved and available. Redis must never be required to run Taiz.
5. **Tiered orchestration (`TieredCache`):** Read-through order `L1 -> L2 -> L3`, best-effort promotion to L1, write-through best-effort, fail-open on tier outages.
6. **RFC 5861 Revalidation (`revalidation.rs`):** Bounded `RevalidationGuard` prevents background refresh stampedes; `can_serve_stale_if_error` serves stale content strictly on transient/5xx failures when directives permit.
