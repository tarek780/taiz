# WP-018 — Compatibility Matrix

**Date:** 2027-01-02

| Dimension | Supported Value | Policy |
|---|---|---|
| Taiz workspace version | `0.1.5` (edition `2024`, MSRV `1.100`) | Independent of extension release version |
| Wasmtime runtime | `=52.0.1` (`MSRV 1.98.0`) | Pinned in `Cargo.toml` / `Cargo.lock` |
| Active guest ABI | **Core Wasm ABI v1** (`abi_version = 1`) | Any other `abi_version` rejected with `EXT_UNSUPPORTED_ABI` |
| Required guest exports | `taiz_abi_version() -> i32`, `taiz_on_request_headers(i32, i32) -> i32` | Verified on probe instantiation before atomic swap |
| Optional guest imports | `taiz_host_v1::{log_emit, set_request_header, set_response_header}` | Default-deny checked on every call |
| Component Model / WIT | `taiz:extension@0.1.0` (draft `.wit` only) | Planned for ABI v2 |
| Guest WASI | Disabled | Zero OS/FS/network/env access |
| Artifact integrity | 64-hex SHA-256 digest (`verify_artifact_digest`) | Mandatory before compile |
| Extension release version | Arbitrary non-empty semver string | Tracked independently from ABI v1 & Taiz version |
