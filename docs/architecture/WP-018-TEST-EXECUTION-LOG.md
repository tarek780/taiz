# WP-018 — Test Execution Log & Performance Notes

**Date:** 2027-01-02  
**Environment:** `Linux 7.1.5-76070105-generic x86_64`, `rustc 1.100.0`, `wasmtime = 52.0.1`

## 1. Executed Test Suite

- Command: `cargo test -p taiz-extensions-wasmtime`
- Exit code: **`0`** (`4m 35s` cold compile including Cranelift + Wasmtime)
- Tests executed: **`4 passed; 0 failed; 0 ignored`** (`0.11s` runtime):
  - `t01_t05_manifest_validation_abi_and_digest` — **ok**
  - `t06_t09_real_guest_headers_capability_denial_and_injection_guard` — **ok**
  - `t11_t12_t15_t16_fuel_memory_trap_and_malformed_output_isolation` — **ok**
  - `t17_t20_atomic_reload_lkg_parallel_calls_and_graceful_drain` — **ok**

## 2. Performance Notes

- Compiled `wasmtime::Module` is cached per extension version inside `ArcSwap<Option<Arc<ActiveExtension>>>`; per-request calls create only a lightweight `Store` with bounded limits.
- When `feature = "wasmtime"` is disabled (default), zero Wasmtime compilation or runtime overhead is added to `taiz`.
- Release-mode microbenchmarks comparing baseline vs. no-op guest vs. header-mutating guest remain deferred for target production hardware.
