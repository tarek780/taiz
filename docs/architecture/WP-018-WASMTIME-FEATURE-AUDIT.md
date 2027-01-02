# WP-018 — Wasmtime `52.0.1` Feature Audit

**Date:** 2027-01-02  
**Pinned Version:** `wasmtime = "=52.0.1"` (`Apache-2.0 WITH LLVM-exception`, MSRV `1.98.0`)  
**Workspace Toolchain:** `rustc 1.100.0`, `Linux 7.1.5-76070105-generic x86_64`

## Active Cargo Feature Profile (`taiz-extensions-wasmtime`)

```toml
wasmtime = { version = "=52.0.1", default-features = false, features = ["cranelift", "runtime", "std", "wat"] }
```

## Feature Classification Matrix

| Wasmtime Area | Available in `52.0.1` | Status in Taiz MVP | Rationale |
|---|---|---|---|
| `Engine` / `Config` | Yes | **ENABLED** | Core sandbox configuration (`consume_fuel`, `epoch_interruption`, `cranelift_nan_canonicalization`). |
| `Cranelift` JIT | Yes (`cranelift`) | **ENABLED** | Primary Linux x86_64 compiler with deterministic NaN canonicalization. |
| `Winch` baseline | Not enabled | **DEFERRED** | Lower cold-compile time; deferred until profiling shows JIT compile bottleneck. |
| Core `Module` | Yes (`runtime`) | **ENABLED** | Active MVP execution path for ABI v1 guests. |
| `Component` Model / `wit-parser` | Yes (optional feature) | **PLANNED (v2)** | Intentionally disabled in MVP to keep compile time, binary size, and attack surface minimal; WIT draft prepared in `crates/taiz-extensions-wasmtime/wit/taiz-extension-v1.wit`. |
| `Linker` & `Store` | Yes (`runtime`) | **ENABLED** | Per-invocation isolated `Store` with default-deny host functions. |
| Host functions | Yes (`runtime`) | **ENABLED** | `taiz_host_v1::{log_emit, set_response_header, set_request_header}` checked on every call. |
| Async embedding (`async`) | Yes (optional feature) | **DEFERRED** | Sync bounded invocations prevent holding locks across `.await` in MVP. |
| Fuel metering | Yes (`Config::consume_fuel`) | **ENABLED** | Deterministic instruction budget (`max_fuel`). Tested (`t11_t12_*`). |
| Epoch interruption | Yes (`Config::epoch_interruption`) | **ENABLED** | Non-cooperative deadline watchdog (`taiz-wasm-epoch` thread). |
| Memory limits | Yes (`StoreLimitsBuilder`) | **ENABLED** | Hard linear memory cap per invocation (`max_memory_bytes`). Tested (`t11_t12_*`). |
| Pooling allocator | Yes (optional feature) | **DEFERRED** | Benchmark before enabling; default allocator suffices for MVP. |
| Compilation cache | Yes (`cache` feature) | **DEFERRED** | Disabled until secure cache path ownership/quota policy is finalized. |
| Serialization / AOT | Yes | **DEFERRED** | Untrusted precompiled artifacts are explicitly forbidden. |
| Profiling / debug info | Yes (`profiling`, `debug`) | **DEFERRED** | Off in production builds to minimize overhead. |
| Threads / atomics | Yes (`threads` feature) | **DISABLED** | Explicitly forbidden for untrusted guests. |
| WASI Preview 2/3 | External `wasmtime-wasi` | **DISABLED** | Zero OS, filesystem, network, env, or subprocess access in MVP. |
| GC / ref types | Yes (optional features) | **DISABLED** | Not needed for ABI v1 core modules. |
| C API | Separate crate | **NOT APPLICABLE** | Rust host embeds `wasmtime` directly. |
