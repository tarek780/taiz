# WP-018 — Security Review

**Date:** 2027-01-02  
**Wasmtime version:** `52.0.1` (`Apache-2.0 WITH LLVM-exception`, MSRV `1.98.0`)

| Control | Implementation | Verification |
|---|---|---|
| No WASI / FS / net / env / threads | `default-features = false`, `features = ["cranelift", "runtime", "std", "wat"]` | Verified in `Cargo.toml` |
| No `unsafe` in Taiz crate | `[workspace.lints.rust] unsafe_code = "forbid"` | Enforced by compiler |
| Artifact integrity | Mandatory 64-hex SHA-256 check (`verify_artifact_digest`) before compile | `t01_t05_manifest_validation_abi_and_digest` |
| Default-deny capabilities | Checked on **every** host call (`check_capability`) | `t06_t09_real_guest_headers_capability_denial_and_injection_guard` |
| Header injection / smuggling | Rejects CRLF, NUL, oversized values, and hop-by-hop headers (`connection`, `transfer-encoding`, `host`, `content-length`, ...) | `t06_t09_real_guest_headers_capability_denial_and_injection_guard` |
| Fuel exhaustion | `Config::consume_fuel(true)` + `store.set_fuel(limits.max_fuel)` | `t11_t12_t15_t16_fuel_memory_trap_and_malformed_output_isolation` |
| Linear memory cap | `StoreLimitsBuilder::memory_size(max_memory_bytes)` | `t11_t12_t15_t16_fuel_memory_trap_and_malformed_output_isolation` |
| Non-cooperative deadline | `Config::epoch_interruption(true)` + `taiz-wasm-epoch` watchdog thread | Implemented in `runtime.rs` |
| Guest trap isolation | `classify_wasmtime_err` traps never panic host; `FailOpen`/`FailClosed` explicit | `t11_t12_t15_t16_fuel_memory_trap_and_malformed_output_isolation` |
| Open Critical / High findings | **0 Critical / 0 High** | `cargo-audit` not installed locally (`NOT VERIFIED`) |
