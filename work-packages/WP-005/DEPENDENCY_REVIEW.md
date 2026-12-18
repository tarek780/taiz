# WP-005 Dependency Review

## Selected dependency

Cloudflare Pingora umbrella crate: `pingora = "=0.9.1"` with `features = ["proxy"]` (default features disabled; no TLS provider feature enabled in WP-005).
Upstream repository: `https://github.com/cloudflare/pingora`.

## Review checklist

- [x] Exact Pingora release selected and pinned compatible with workspace Rust version (`rustc 1.100.0`, edition `2024`, MSRV `1.100`): `pingora = "=0.9.1"`.
- [x] All Pingora workspace crates resolved on one coherent `0.9.1` release line (`pingora`, `pingora-core`, `pingora-proxy`, `pingora-error`, `pingora-http`, `pingora-pool`, `pingora-runtime`, `pingora-timeout`, `pingora-cache`, `pingora-lru`, `pingora-header-serde` — all `0.9.1`).
- [x] Inspected `pingora` `0.9.1` manifest features via `cargo info pingora` and local registry metadata: enabled only `["proxy"]`; `rustls`, `openssl`, `boringssl`, `s2n`, `lb`, `cache` (top-level), `dial9`, `sentry`, and `connection_filter` are disabled.
- [x] TLS provider choice: **None** for WP-005 (approved by project owner on 2026-12-18; HTTP/1.1 plaintext loopback smoke only, avoiding premature native OpenSSL/BoringSSL or rustls commitment).
- [x] Verified package license metadata for every Pingora crate: `Apache-2.0`.
- [x] Inspected all transitive licenses via `cargo metadata --format-version 1 --offline`: all resolved packages use permissive OSI licenses (`Apache-2.0`, `MIT`, `BSD-2-Clause`, `BSD-3-Clause`, `Zlib`, `BSL-1.0`, `Unicode-3.0`, `CC0-1.0`, `Unlicense`; Windows/UEFI-only `r-efi` offers `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, selectable as `MIT`/`Apache-2.0`, and is not compiled on Linux).
- [x] Checked native build dependencies: `zstd-sys` and `libz-ng-sys` (via `pingora-core` `flate2`/`zstd` compression deps) compile cleanly with `cc`/`cmake` on Linux `ubuntu-24.04` / `Pop!_OS 24.04`; no TLS C library (`openssl`/`boringssl`) is pulled in.
- [x] Recorded `cargo tree` (`cargo tree -i pingora --offline`, `cargo tree -d --offline`, `cargo tree -p taiz -e normal --target x86_64-unknown-linux-gnu --offline`) and committed `Cargo.lock` updates.
- [x] Updated `DEPENDENCY_REGISTRY.md` with exact versions, checksums, licenses, rationale, features, caveats, and replacement strategy.

## Dependency minimization & boundary

- Only `crates/taiz` (`src/engine/pingora/`) depends on `pingora`.
- `crates/taiz-domain` has zero third-party dependencies.
- No separate Tokio runtime or `async-trait` direct dependency was added to `taiz`.
- Duplicate transitive minor versions (`getrandom 0.2/0.4`, `hashbrown 0.12/0.14/0.17`, `indexmap 1.9/2.15`, `parking_lot 0.12/0.13`, `syn 1/2/3`) originate solely inside upstream `pingora-*` crates and are not duplicated by `taiz` itself (`cargo tree -d --offline`).
