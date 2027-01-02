# WP-018B — Taiz Extension Developer Guide

**Date:** 2027-01-02  
**Active Runtime:** `crates/taiz-extensions-wasmtime` (`wasmtime = "=52.0.1"`, **Core Wasm ABI v1**)

## 1. Mental Model

- **Host:** Taiz Rust process owns Pingora, sockets, routing, cache, TLS, and resource limits.
- **Guest:** Sandboxed `.wasm` / `.wat` extension executing inside an isolated `wasmtime::Store` per invocation. It sees **only** the `taiz_host_v1` imports explicitly granted by its manifest.

## 2. ABI v1 Contract (Implemented & Tested)

Required guest exports:
- `taiz_abi_version() -> i32` — must return `1`.
- `taiz_on_request_headers(method_code: i32, path_len: i32) -> i32`:
  - Returns `0` (`Continue`) or `400..=599` (`Reject { status }`).
  - Any other return value is rejected as `EXT_MALFORMED_OUTPUT`.
  - Method codes: `GET=1, HEAD=2, POST=3, PUT=4, DELETE=5, PATCH=6, OPTIONS=7`.

Optional host imports (`"taiz_host_v1"` — default-deny, checked on every call):
- `log_emit(ptr: i32, len: i32) -> i32` (requires `log_emit` capability)
- `set_response_header(np: i32, nl: i32, vp: i32, vl: i32) -> i32` (requires `set_response_header`)
- `set_request_header(np: i32, nl: i32, vp: i32, vl: i32) -> i32` (requires `set_request_header`)

Host validation enforces: no CRLF/NUL injection, max header value size, max mutation count, and blocks forbidden hop-by-hop headers (`connection`, `transfer-encoding`, `host`, `content-length`, `keep-alive`, `upgrade`, `proxy-*`).

## 3. Minimal Working Guest (WAT) & Manifest

```wat
(module
  (import "taiz_host_v1" "set_response_header"
    (func $set_resp (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "x-taiz-ext")
  (data (i32.const 16) "active")
  (func (export "taiz_abi_version") (result i32) (i32.const 1))
  (func (export "taiz_on_request_headers") (param $method i32) (param $path_len i32) (result i32)
    (drop (call $set_resp (i32.const 0) (i32.const 10) (i32.const 16) (i32.const 6)))
    (i32.const 0)))
```

Compute the artifact digest:
```bash
sha256sum extension.wat
```

Create `manifest.toml` (never place secrets in manifests):
```toml
id = "hello-ext"
version = "1.0.0"
abi_version = 1
sha256 = "<64-hex-sha256-digest>"
capabilities = ["set_response_header"]
hooks = ["on_request_headers"]
failure_policy = "fail_open"

[limits]
max_memory_bytes = 1048576
max_fuel = 500000
deadline_ms = 50
max_concurrent_invocations = 8
```

## 4. Run the Real Local Harness (Copy/Paste Tested)

```bash
cargo test -p taiz-extensions-wasmtime
```

This compiles and executes real Wasm guests and verifies: manifest validation, ABI negotiation, SHA-256 digest rejection, allowed capability, denied capability, forbidden hop-by-hop header rejection, fuel exhaustion, memory cap, guest trap isolation, malformed return code rejection, atomic LKG reload, parallel invocations, and graceful drain.

## 5. What Extensions Cannot Do Automatically

- Cannot call arbitrary Rust crates or host functions.
- Cannot access filesystem, network sockets, environment variables, subprocesses, or guest threads.
- Cannot access TLS private keys, secrets, or Pingora internals (`Session`, `ProxyHttp`).
- Cannot exceed `max_memory_bytes`, `max_fuel`, `deadline_ms`, or `max_concurrent_invocations`.

To add a new domain (e.g., routing hints or cache policy), follow `WP-018-TAIZ-EXTENSION-SURFACE-INVENTORY.md` and `WP-018-WIT-API-DESIGN.md`: define domain-neutral DTOs, versioned host/WIT contracts, strict capability checks, resource bounds, and regression tests.
