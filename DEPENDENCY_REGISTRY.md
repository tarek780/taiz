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

### 4. `thiserror`

| Field | Required information |
|---|---|
| Name | `thiserror` |
| Upstream | `https://github.com/dtolnay/thiserror` |
| Version | `=2.0.24` |
| License | `MIT OR Apache-2.0` (verified in local registry manifest) |
| Transitives | `thiserror-impl 2.0.24` (`MIT OR Apache-2.0` proc-macro; `std`-only runtime) |
| Purpose | Declarative `#[derive(Error)]` with structured `#[source]` / `#[from]` error chains across `taiz-observability`, `taiz-lb`, `taiz-resilience`, and `taiz` without losing typed causes. |
| Scope | Library crates (`taiz-observability`, `taiz-lb`, `taiz-resilience`, `taiz`). `taiz-domain` remains `std`-only. |
| Performance | Compile-time macro expansion only; zero runtime overhead. |
| Maintenance | Standard Rust error-derive crate maintained by `dtolnay` (MSRV `1.77`). |
| Security | Proc-macro only; zero runtime network/I/O attack surface. |
| Replacement | Mechanical manual `Display` + `Error::source` impls if ever removed. |
| Decision | **Adopt** (WP-009-O, `ADR-009`, 2026-12-25) |

### 5. `tracing` & `tracing-subscriber`

| Field | Required information |
|---|---|
| Name | `tracing` + `tracing-subscriber` (`features = ["fmt", "registry", "env-filter", "std"]`, optional/composition-root only) |
| Upstream | `https://github.com/tokio-rs/tracing` |
| Version | `tracing = "=0.1.45"` (already in `Cargo.lock`, checksum `9261c4c33832b1ab2d4467efefbcb48b616461db0bc85dbbb398ef8058d71e77`), `tracing-subscriber = "=0.3.24"` |
| License | `MIT` (transitives `tracing-core 0.1.37`, `tracing-attributes`, `tracing-log 0.2.0`, `sharded-slab 0.1.7`, `matchers 0.2.0`, `thread_local 1.1.10`, `nu-ansi-term 0.50.3` — all permissive OSI `MIT` / `Apache-2.0` / `MIT OR Apache-2.0`) |
| Purpose | Structured spans, parent-child correlation, and non-blocking event emission in library crates (`tracing` only) plus subscriber initialization solely in `taiz` composition roots and test suites (`tracing-subscriber`). |
| Scope | `tracing` used across `taiz-observability`, `taiz-lb`, `taiz-resilience`, `taiz`; `tracing-subscriber` restricted behind `taiz-observability`'s optional `"subscriber"` feature and `taiz` binary/tests. |
| Performance | Fast zero-allocation span/event filtering when disabled or sampled. |
| Maintenance | Standard Rust instrumentation facade (`tokio-rs/tracing`). |
| Security | No network collectors; bounded contextual fields avoid high-cardinality/PII leakage. |
| Replacement | Wrapped via `taiz-observability` spans, `CorrelationContext`, and `MetricsRecorder`. |
| Decision | **Adopt** (WP-009-O, `ADR-009`, 2026-12-25) |

### 6. `anyhow`

| Field | Required information |
|---|---|
| Name | `anyhow` |
| Upstream | `https://github.com/dtolnay/anyhow` |
| Version | `=1.0.105` |
| License | `MIT OR Apache-2.0` (verified in local registry manifest) |
| Transitives | None (`std` only) |
| Purpose | Ergonomic error context and termination formatting strictly at application/binary composition roots (`crates/taiz/src/main.rs`). |
| Scope | Application composition root (`crates/taiz/src/main.rs`) ONLY; forbidden as a replacement for typed library/domain error contracts. |
| Performance | Control-plane startup/shutdown path only. |
| Maintenance | Standard Rust application-error crate maintained by `dtolnay`. |
| Security | Zero network or I/O surface; no secret injection. |
| Replacement | `Box<dyn std::error::Error + Send + Sync>` at `main()`. |
| Decision | **Adopt (composition root only)** (WP-009-O, `ADR-009`, 2026-12-25) |

## Deferred dependencies

- TLS providers (`rustls`, `openssl`, `boringssl`, `s2n`), configuration parsers, and OpenTelemetry SDK/OTLP exporters (`opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, `tracing-opentelemetry` — pending lock-step version alignment in WP-012) remain deferred until their designated work packages and explicit review.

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
