# WP-018 — Wasmtime Extension Runtime Implementation Report

**Date:** 2027-01-02  
**Status:** **`ACCEPTED WITH EXPLICIT LIMITATIONS`** (Review Required by owner before `WP-019`)

## 1. Delivered Crate (`crates/taiz-extensions-wasmtime`)

Zero `wasmtime` types leak outside `crates/taiz-extensions-wasmtime/src/runtime.rs`. Workspace lint `unsafe_code = "forbid"` is preserved.

| Module | Responsibility |
|---|---|
| `contracts.rs` | Engine-neutral `ExtensionId`, `ExtensionVersion`, `AbiVersion::V1`, `ExtensionCapability`, `HookPoint`, `FailurePolicy`, `ResourceLimits`, `ExtensionManifest`, `ExtensionLifecycleState`, `HookInput`, `HookAction`, `HookDecision` |
| `errors.rs` | Typed `ExtensionError` / `ExtensionErrorCode` (`EXT_*`) implementing `TaizErrorMetadata` |
| `manifest.rs` | Strict TOML manifest parser, ABI version negotiation, SHA-256 artifact digest verification (`verify_artifact_digest`) |
| `host_api.rs` | Default-deny per-call capability checks (`check_capability`) + HTTP header injection/hop-by-hop guard (`validate_header_mutation`) |
| `metrics.rs` | Low-cardinality atomic counters (`ExtensionMetrics` / `ExtensionMetricsSnapshot`) |
| `runtime.rs` | Private `WasmtimeRuntime` (`wasmtime = "=52.0.1"`, `cranelift` + `runtime` + `std` + `wat` ONLY; WASI/`threads`/`async`/`component-model` disabled) with fuel metering, memory cap (`StoreLimits`), epoch deadline watchdog, concurrency cap, atomic `ArcSwap` LKG reload, and `unload_with_drain` |

Re-exported optionally in `crates/taiz` as `taiz::extensions` behind `feature = "wasmtime"`.

## 2. Implemented vs. Deferred

- **Implemented & tested:** Real `wasmtime 52.0.1` guest execution (ABI v1), manifest/digest/ABI validation, default-deny host calls (`log_emit`, `set_response_header`, `set_request_header`), header CRLF/hop-by-hop guard, fuel exhaustion, memory cap, epoch interruption watchdog, guest trap isolation, malformed output rejection, atomic LKG reload, parallel calls without shared mutable state, graceful drain/unload, and bounded atomic metrics.
- **Deferred (explicitly documented):**
  - Direct `PipelineProxy` hook wiring inside `crates/taiz/src/engine/pingora` (crate is exposed via `taiz::extensions` behind `feature = "wasmtime"`).
  - Component Model / WIT ABI v2.
  - WASI filesystem/network/env capabilities (intentionally disabled).
  - Cryptographic artifact signature verification (SHA-256 digest pinning implemented).
