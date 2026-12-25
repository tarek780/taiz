# Repository Audit Report — Error Handling, Observability & Crate Architecture (WP-009-O + WP-008/009 Hardening)

**Date:** 2026-12-25  
**Base revision:** `bd8c75f` (`main`, crate version `0.1.3`, `rustc 1.100.0`, `cargo 1.100.0`)

## 1. Existing Workspace Crates Audited

1. `crates/taiz-domain` (`taiz-domain` v0.1.3):
   - Zero third-party dependencies (`std` only).
   - Owns strongly-typed IDs (`RouteId`, `UpstreamGroupId`, `BackendId`, `ListenerId`), `Host`, `Port`, `UpstreamEndpoint`, `Backend`, `UpstreamGroup`, `PathPrefix`, `HttpMethod`, `Route`, `DomainSnapshot`, `RuntimeGeneration`, `DomainError`, and `DomainErrorCode`.
2. `crates/taiz` (`taiz` v0.1.3):
   - Owns `main.rs` (minimal println stub), `runtime.rs` (`RuntimeStore`, `RuntimeHandle`, `RuntimePublishError`), `engine/` (`ProxyEngine`, `EngineError`, `pingora/`), `pipeline/` (`RequestContext`, `RequestDescription`, `DispatchPlan`, `RequestDispatcher`, `PipelineError`), `routing/` (`SnapshotRouter`, `UpstreamCandidates`, `BackendCandidate`, `RoutingError`), `lb/` (`AlgorithmRegistry`, `LoadBalancer`, `LoadBalancerError`), and `resilience/` (`HealthRegistry`, `CircuitBreakerRegistry`, `RetryDecisionEngine`, `ResilienceCoordinator`, `ResilientDispatcher`, `ResilienceError`).

## 2. Cargo.toml & Cargo.lock Audit

- Direct dependencies in `Cargo.lock` used by workspace:
  - `arc-swap = "=1.9.5"` (`MIT OR Apache-2.0`)
  - `pingora = "=0.9.1"` (`Apache-2.0`, `features = ["proxy"]`)
- Present transitively in `Cargo.lock` (via `pingora-core`) and cached locally:
  - `tracing = "=0.1.45"` (`MIT`), `tracing-core = "=0.1.37"` (`MIT`)
- Cached locally in `~/.cargo/registry/` and available offline:
  - `thiserror = "=2.0.24"` (`MIT OR Apache-2.0`)
  - `anyhow = "=1.0.105"` (`MIT OR Apache-2.0`)
  - `tracing-subscriber = "=0.3.24"` (`MIT`)
- `opentelemetry*` / `tracing-opentelemetry` crates: **absent** from `Cargo.lock` and local registry cache; OpenTelemetry collector integration belongs to WP-012 composition root behind a bounded abstraction (`ADR-009`).

## 3. Error Types & Propagation Defects Found

- **WP-002 baseline (`DomainError` / `DomainErrorCode`)**: Well-structured enum with 11 `DomainErrorCode` variants, no source wrapping needed (leaf value validation). Reusable without changes to WP-002 semantics.
- **Stringification / source-chain loss defects**:
  1. `crates/taiz/src/routing/error.rs`: `From<RoutingError> for PipelineError` converts non-`InvalidInput` errors into `PipelineError::InternalAdapterFailure { reason: Arc::from(other.to_string()) }`, discarding the original typed `RoutingError` and breaking `std::error::Error::source()`.
  2. `crates/taiz/src/lb/error.rs`: `From<LoadBalancerError> for RoutingError` flattens errors into `Arc::from(other.to_string())`, losing `LoadBalancerError` source and retryability metadata.
  3. `crates/taiz/src/resilience/engine.rs`: `ResilienceGenerationConfig::validate`, `publish_generation`, `ResilientDispatcher::plan`, `map_lb_err_to_resilience`, and `map_resilience_err_to_lb` convert typed `LoadBalancerError` and `ResilienceError` values into opaque `Arc<str>` strings.
  4. `crates/taiz/src/engine/pingora/mod.rs`: Adapter errors wrap strings without preserving underlying context classification.
- **Lack of `thiserror`**: Error enums implement `Display` + `std::error::Error` manually without `#[source]` / `#[from]` chains; `main.rs` has no `anyhow` composition-root error handling.

## 4. Audit of `unwrap()`, `expect()`, `panic!`, and Discarded `Result`s (`let _ =`)

### `unwrap()` / `expect()` / `panic!`
| Location | Call | Assessment |
|---|---|---|
| `crates/taiz-domain/src/network.rs:201,203` | `NonZeroU16::new(80/443).expect(...)` | **Justified invariant** (`const` non-zero literals). |
| `crates/taiz/src/engine/pingora/config.rs:25,37` | `NonZeroUsize::new(1).expect(...)` | **Justified invariant** (can use `NonZeroUsize::MIN` cleanly). |
| `crates/taiz-domain/src/id.rs:119` | `RouteId::new("r1").unwrap()` | **Doc test (`compile_fail`) only**. |
| `crates/taiz/src/runtime.rs:244`, `pingora/mod.rs:1274` | `panic!(...)` | **Unit test fault injection only** (`#[cfg(test)]`). |
| All other production files | — | Zero `.unwrap()` calls in production code. |

### Discarded `Result`s (`let _ =`)
| Location | Expression | Assessment & Fix |
|---|---|---|
| `crates/taiz/src/lb/registry.rs:56-58` | `let _ = reg.register(...)` in `with_defaults()` | Justified static registration of 3 distinct built-in factories, but should log/handle registration error explicitly without silent discard. |
| `crates/taiz/src/resilience/engine.rs:297` | `let _ = self.lb.retire_generation(generation);` | **Defect**: silently discards non-`NotFound` error (e.g. poisoned lock / active mismatch); propagate/log warning cleanly. |
| `crates/taiz/src/resilience/engine.rs:420,644` | `let _ = health.record_passive_outcome(...)`, `let _ = coordinator.record_attempt_outcome(...)` | **Silent failure**: poisoned lock or stale epoch discarded with zero trace/metric feedback. Must log bounded `tracing::warn!` + metric counter while keeping failure isolated from request flow. |
| `crates/taiz/src/resilience/health.rs:840` | `let _ = registry.record_probe_outcome(&job.token, outcome);` | Same: stale epoch or failure during background probe should emit structured `tracing::debug!`/`warn!` + metric instead of silent `let _ =`. |
| `crates/taiz/src/resilience/breaker.rs:487`, `health.rs:431,504`, `engine.rs:404` | `let _ = self.telemetry.record_event(...)` | **Partial isolation**: telemetry failure should be caught without breaking data plane AND increment bounded `telemetry_dropped_events_total` counter instead of silent ignore. |
| `crates/taiz/src/engine/pingora/mod.rs:391,781,962,985,1166,1205,1221,1222` | Channel send / shutdown join / respond_error | Mostly teardown/best-effort cleanup; document explicitly and trace errors on unexpected shutdown/respond failure. |

## 5. Logging & Structural Boundaries Found

- Zero `tracing` spans/events, zero `RequestId`/`TraceId`/`SpanId` correlation propagation, and zero bounded metrics currently exist in `crates/taiz`.
- `taiz::lb` and `taiz::resilience` currently reside inside `crates/taiz/src/` with `ResilienceCoordinator` coupling `taiz::resilience` directly to `taiz::lb::LoadBalancer` (`Resilience -> LB` coupling), preventing independent workspace crates without circular dependency unless separated cleanly over domain `UpstreamCandidates` + composition wiring in `taiz`.

## 6. Audit Conclusions & Planned Action

1. Move immutable `BackendCandidate` & `UpstreamCandidates` into `crates/taiz-domain` (`std` only) and re-export in `taiz::routing` so `taiz-lb` and `taiz-resilience` can be extracted as **mutually independent** workspace crates (`taiz-lb`, `taiz-resilience`).
2. Add `crates/taiz-observability` (`taiz-domain`, `thiserror`, `tracing`) providing correlation context, structured error metadata/source-chain conventions, bounded-cardinality metrics, bounded async telemetry pipeline (`DropNewest` / `DropOldest` backpressure), and OTel composition-root boundaries.
3. Upgrade error enums with `thiserror` and real `#[source]` chains; add `anyhow` at `taiz` binary composition root (`main.rs`).
4. Refactor `taiz-lb` (per-algorithm source files, `SelectionFeedback`, RAII `SelectionLease` reservation tracking) and `taiz-resilience` (bulkhead, concurrency limits, load shedding, statistical outlier detection, fallback contracts, rate-limit integration contract, hedged-request contract/safety gates) with `tracing` + metrics throughout.
