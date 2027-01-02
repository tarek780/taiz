# ADR-014-B: Runtime Ownership & Tokio Execution Architecture

**Status:** Accepted (baseline for WP-014+)  
**Date:** 2027-01-02  
**Applies to:** `taiz` workspace (`WP-014` through `WP-033`)

## 1. Context

`latest_phrases.md §0.5` requires an explicit Runtime Architecture ADR before starting `WP-014`, ensuring clear ownership of Tokio, avoiding ad-hoc `tokio::spawn` calls, separating Tokio runtime ownership from Taiz `RuntimeGeneration` snapshots, and keeping domain/engine-neutral crates free of Tokio types.

## 2. Decision

1. **Single default async runtime:** Tokio is the sole default async runtime in Taiz. Core domain crates (`taiz-domain`, `taiz-lb`, `taiz-resilience`, `taiz-config`, `taiz-cache`) MUST remain free of `tokio::JoinHandle` and `tokio::runtime::Handle`.
2. **Ownership boundary:** The composition root (`crates/taiz/src/main.rs`) and `PingoraEngine` own runtime creation, startup, and shutdown. Pingora (`pingora 0.9.1`) manages its own worker runtime threads internally via `Server::run_forever()` on a dedicated owner thread.
3. **Separation of concepts:**
   - **Tokio runtime:** OS executor threads and I/O driver.
   - **Taiz `RuntimeGeneration` (`taiz::runtime`):** Immutable configuration/routing/policy snapshot swapped atomically via `ArcSwap` and pinned per request via `RuntimeHandle`.
   - **Future Wasmtime runtime (`WP-018`):** Sandboxed guest VM isolated per extension invocation.
4. **Task supervision & shutdown:**
   - Background tasks (health probes, config watcher, OTLP exporter, Prometheus scrape server, cache revalidation) must have an explicit owner handle implementing graceful stop + join/timeout.
   - Dropping an engine/server handle must initiate bounded shutdown rather than leaking detached tasks.
5. **Cancellation propagation:**
   - Cancelling a single client request or cache waiter must NOT cancel shared work required by other clients (e.g., `SingleFlight` leader fetch in `taiz-cache`).
   - Timeouts are explicit (`connect_timeout`, `per_try_timeout`, `overall_deadline`, cache operation timeout).
6. **Backpressure:**
   - All internal queues and caches are bounded (`BoundedTelemetryDispatcher`, `Bulkhead`, `ConnectionTracker`, `MemoryCacheStore`, `DiskCacheStore`, `SingleFlight` waiter cap).
7. **Testing:**
   - Pure logic crates (`taiz-domain`, `taiz-lb`, `taiz-resilience`, `taiz-cache` core) are tested synchronously using deterministic clocks without requiring a Tokio runtime.
   - Async integration tests run inside `#[tokio::test]` or `PingoraEngine`'s owned runtime thread.

## 3. Consequences

- Zero accidental runtime-per-crate creation.
- Clear shutdown ordering and zero orphaned background loops.
- `taiz-cache` stays directly testable with `ManualCacheClock` and zero Tokio dependency.
