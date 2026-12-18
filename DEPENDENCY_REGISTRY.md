# Dependency registry

Third-party dependencies are reviewed individually (including transitive runtime
dependencies) before adoption. A dependency remains provisional until the required
evidence is recorded.

## Approved dependencies

### 1. `arc-swap`

| Field | Required information |
|---|---|
| Name | `arc-swap` |
| Upstream | `https://github.com/vorner/arc-swap` |
| Version | `=1.9.5` (`Cargo.lock` checksum `84a22b5d51209f6de83d37a0b33d320acb8da88823e42a94c075140708f032a5`) |
| License | `MIT OR Apache-2.0` (verified via `cargo metadata --offline`) |
| Transitives | `rustversion` `1.0.23` (proc-macro build-time helper; `MIT OR Apache-2.0`). Optional `serde` feature disabled. |
| Purpose | Lock-free / wait-free-to-call atomic `Arc<DomainSnapshot>` reads and atomic snapshot pointer swaps in `taiz::runtime::RuntimeStore`. |
| Scope | Private internal field inside `crates/taiz/src/runtime.rs`; never exposed in public API signatures. `crates/taiz-domain` does not depend on it. |
| Performance | Hot-path reader acquisition (`ArcSwap::load_full`) avoids reader mutex contention; publications are rare and serialized behind a private writer mutex. |
| Maintenance | Widely used, mature Rust crate (`1.9.5`) maintained by `vorner` with minimal dependency footprint (`rustversion` only). |
| Security | No network/I/O/serialization surface; isolated to atomic `Arc` swapping in-process. `crates/taiz` maintains `unsafe_code = "forbid"`. |
| Replacement | `ArcSwap` is kept private behind `taiz::runtime::RuntimeStore`. Replacing it requires editing only `RuntimeStore` internals; `RuntimeHandle` and public contracts stay unchanged. |
| Decision | **Wrap** (approved for WP-003 on 2026-12-08) |

### 2. `rustversion` (transitive of `arc-swap`)

| Field | Required information |
|---|---|
| Name | `rustversion` |
| Upstream | `https://github.com/dtolnay/rustversion` |
| Version | `1.0.23` (`Cargo.lock` checksum `cf54715a573b99ac80df0bc206da022bcd442c974952c7b9720069370852e21f`) |
| License | `MIT OR Apache-2.0` (verified via `cargo metadata --offline`) |
| Transitives | None |
| Purpose | Compile-time `rustc` version conditional compilation macro required by `arc-swap`. |
| Scope | Transitive proc-macro dependency of `arc-swap` in `crates/taiz` only (`taiz-domain` remains dependency-free). |
| Performance | Compile-time proc-macro only; zero runtime hot-path cost. |
| Maintenance | Widely used, actively maintained by `dtolnay`. |
| Security | Proc-macro evaluated at build time; zero network or runtime attack surface. |
| Replacement | Removed automatically if `arc-swap` is ever replaced. |
| Decision | **Adopt (transitive)** |

### 3. `pingora` (`features = ["proxy"]`)

| Field | Required information |
|---|---|
| Name | `pingora` (umbrella crate) |
| Upstream | `https://github.com/cloudflare/pingora` |
| Version | `=0.9.1` (`Cargo.lock` checksum `f97ba6539118cd573350647f34c2cd1fc288bd7ac94cb4597b05b3d0272bb5db`) |
| License | `Apache-2.0` (verified via `cargo metadata --offline` across `pingora` and all `pingora-*` `0.9.1` sub-crates) |
| Transitives | `pingora-core 0.9.1`, `pingora-proxy 0.9.1`, `pingora-error 0.9.1`, `pingora-http 0.9.1`, `pingora-pool 0.9.1`, `pingora-runtime 0.9.1`, `pingora-timeout 0.9.1`, `pingora-cache 0.9.1`, `pingora-lru 0.9.1`, `pingora-header-serde 0.9.1` (all `Apache-2.0`); runtime ecosystem crates including `tokio 1.54.2` (`MIT`), `http 1.6.0` (`MIT OR Apache-2.0`), `h2 0.4.21` (`MIT`), `bytes 1.12.2` (`MIT`), `zstd-sys`/`libz-ng-sys` (`Apache-2.0`/`MIT`/`BSD-3-Clause`/`Zlib`). All resolved licenses are permissive OSI licenses (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `Zlib`, `BSL-1.0`, `Unicode-3.0`, `CC0-1.0`, `Unlicense`; Windows/UEFI-only `r-efi` is unused on Linux). No TLS provider feature (`rustls`/`openssl`/`boringssl`/`s2n`) is enabled in WP-005. |
| Purpose | Initial HTTP/1.1 data-plane engine adapter (`ADR-001`) hosting the proxy service behind `taiz::engine::ProxyEngine`. |
| Scope | Private to `crates/taiz/src/engine/pingora/mod.rs` only; never exposed in public `taiz` or `taiz-domain` signatures (`taiz-domain` has zero third-party dependencies). |
| Performance | Data-plane engine running Tokio worker runtimes internally per service; isolated behind `PingoraEngine`. |
| Maintenance | Actively maintained by Cloudflare (`0.9.1`); compiles cleanly on `rustc 1.100.0` (edition `2024`, MSRV `1.100`). |
| Security | Note: `pingora-core 0.9.1` pulls in `serde_yaml 0.9.34+deprecated` (and `unsafe-libyaml 0.2.11`) for its built-in YAML loader, which `taiz` bypasses by using `Server::new_with_opt_and_conf(None, server_conf)` without YAML parsing. Native `zstd-sys` and `libz-ng-sys` require a C compiler (`cc`/`cmake`) at build time. No TLS provider is linked in WP-005. |
| Replacement | `Pingora` types (`Server`, `ProxyHttp`, `Session`, `HttpPeer`, `ShutdownSignalWatch`, `ServiceWithDependents`) are strictly private to `crates/taiz/src/engine/pingora/mod.rs`. Swapping engines requires only a new `ProxyEngine` implementation. |
| Decision | **Wrap** (approved for WP-005 on 2026-12-18 with `features = ["proxy"]` and no TLS provider) |

## Deferred dependencies

- TLS providers (`rustls`, `openssl`, `boringssl`, `s2n`), configuration parsers, telemetry exporters, and other runtime dependencies remain deferred until their designated work packages and explicit review.

## Required record for every dependency

| Field | Required information |
|---|---|
| Name | Exact crate/package |
| Upstream | Canonical repository or package URL |
| Version | Exact pinned version |
| License | Exact package license and license-file evidence |
| Transitives | Relevant transitive license/security notes |
| Purpose | Why the dependency is needed |
| Scope | Crates/modules that use it |
| Performance | Hot-path or control-plane classification |
| Maintenance | Release and maintenance assessment |
| Security | Advisory/audit review and known limitations |
| Replacement | Adapter or migration strategy |
| Decision | Adopt / Wrap / Integrate / Extend / Build |
