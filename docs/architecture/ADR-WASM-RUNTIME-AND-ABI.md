# ADR-WASM-RUNTIME-AND-ABI — Wasmtime Extension Runtime & Versioned ABI (`WP-018`)

**Status:** Accepted (`Review Required` for final owner sign-off)  
**Date:** 2027-01-02  
**Related:** `WP-014-ADR-RUNTIME-OWNERSHIP.md`, `WP-018-BASELINE-AUDIT.md`

## 1. Context

Taiz needs a real, sandboxed WebAssembly extension runtime so operators can attach bounded request policy/header logic without modifying Taiz core, loading unsafe native `.so` libraries, or leaking Wasmtime types into domain or Pingora contracts.

## 2. Decision

1. **Crate boundary:** Add independent crate `crates/taiz-extensions-wasmtime`:
   - `contracts.rs` — engine-neutral `ExtensionId`, `ExtensionVersion`, `AbiVersion`, `Capability`, `HookPoint`, `ResourceLimits`, `FailurePolicy`, `ExtensionManifest`, `HookInput`, `HookDecision`, `LifecycleState`. **Zero Wasmtime types.**
   - `errors.rs` — typed `ExtensionError` with stable error codes (`EXT_*`) and `TaizErrorMetadata`.
   - `manifest.rs` — strict TOML manifest parser/validator + SHA-256 digest verification (never accepts secrets or unsupported ABI versions).
   - `host_api.rs` — default-deny capability checks enforced on **every** host call (`LogEmit`, `ReadRequestHeaders`, `SetResponseHeader`, `SetRequestHeader`). Zero filesystem, network, env, process, or socket capabilities.
   - `runtime.rs` — private Wasmtime adapter (`Engine`, `Module`, `Store`, `Linker`, `StoreLimits`, fuel metering, epoch interruption watchdog, bounded concurrency semaphore, atomic swap, drain/unload).
   - `metrics.rs` — bounded atomic counters (`loads`, `invocations`, `traps`, `fuel_exhausted`, `deadlines`, `capability_denials`, `concurrency_rejected`).
2. **Wasmtime version:** `wasmtime = "=52.0.1"` (MSRV `1.98.0`, compatible with `rustc 1.100.0`, `Apache-2.0 WITH LLVM-exception`).
3. **Core Wasm modules + Versioned ABI v1 (MVP):**
   - For MVP, Taiz executes **core Wasm modules** exporting a minimal, deterministic, zero-FFI ABI v1 (`taiz_abi_version() -> i32`, `taiz_on_request_headers(method_code: i32, path_len: i32) -> i32`, optional memory export for host-checked API calls) rather than enabling WASI.
   - **WASI is disabled completely** (zero filesystem, zero network, zero env vars, zero subprocesses, zero guest threads).
   - **Component Model / WIT** is deferred as a future v2 ABI upgrade once host-guest complex DTO requirements justify the extra dependency/build footprint.
4. **Resource governance enforced by runtime:**
   - **Memory cap:** `wasmtime::StoreLimitsBuilder::memory_size(limits.max_memory_bytes)`.
   - **Fuel budget:** `Config::consume_fuel(true)` + `store.set_fuel(limits.max_fuel)`.
   - **Deadline interruption:** `Config::epoch_interruption(true)` + `store.set_epoch_deadline(1)` driven by a bounded epoch-tick timer thread on `Engine::increment_epoch()`. Wall-clock timeouts never rely on cooperative guest code alone.
   - **Concurrency bound:** Per-extension atomic active invocation counter checked against `limits.max_concurrent_invocations`.
   - **Payload / header bounds:** All header mutations validated (rejects CRLF injection, forbidden hop-by-hop headers like `connection`, `transfer-encoding`, `host`, `keep-alive`, `upgrade`, `proxy-*`, and enforces max header count/byte size).
5. **Lifecycle & atomic reload:**
   - `Discovered -> Validated -> Compiled -> Ready -> Active -> Draining -> Unloaded` (plus `Rejected`, `Failed`, `Disabled`).
   - Replacing an extension validates/compiles the candidate first and swaps atomically via `ArcSwap`. If replacement fails, the previous active version stays untouched (LKG).
   - Disable/unload rejects new invocations and waits for in-flight calls within `drain_timeout`.
6. **Failure policy:** Explicit per-hook `FailurePolicy::FailOpen` (default for non-auth policies) or `FailurePolicy::FailClosed` (returns `503` / `403` depending on decision). Guest traps never panic the host process.

## 3. Consequences

- Real Wasm guest execution with strict default-deny sandbox and zero WASI surface.
- Zero Wasmtime types leak into `taiz-domain`, `taiz-lb`, `taiz-resilience`, `taiz-cache`, `taiz-network`, `taiz-config`, or `taiz::engine::pingora`.
- Fast cold-compile/warm-call separation (compiled `wasmtime::Module` cached in memory per extension version; lightweight `Store` created per call).
