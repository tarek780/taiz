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
| Version | `=1.9.5` (Cargo.lock checksum `84a22b5d51209f6de83d37a0b33d320acb8da88823e42a94c075140708f032a5`) |
| License | `MIT OR Apache-2.0` (verified in `Cargo.toml` manifest metadata via `cargo metadata --offline`) |
| Transitives | `rustversion` `1.0.23` (proc-macro build-time helper; `MIT OR Apache-2.0`; checksum `cf54715a573b99ac80df0bc206da022bcd442c974952c7b9720069370852e21f`); zero other normal dependencies (`cargo tree -p taiz -e normal`). Optional `serde` feature disabled. |
| Purpose | Lock-free / wait-free-to-call atomic `Arc<DomainSnapshot>` reads and atomic snapshot pointer swaps in `taiz::runtime::RuntimeStore`. |
| Scope | Private internal field inside `crates/taiz/src/runtime.rs`; never exposed in public API signatures. `crates/taiz-domain` does not depend on it. |
| Performance | Hot-path reader acquisition (`ArcSwap::load_full`) avoids reader mutex contention; publications are rare and serialized behind a private writer mutex. |
| Maintenance | Widely used, mature Rust crate (`1.9.5`) maintained by `vorner` with minimal dependency footprint (`rustversion` only). |
| Security | No network/I/O/serialization surface; isolated to atomic `Arc` swapping in-process. Audit note: `crates/taiz` itself remains `#![forbid(unsafe_code)]`; `arc-swap` encapsulates atomic pointer operations internally. |
| Replacement | `ArcSwap` is kept private behind `taiz::runtime::RuntimeStore`. Replacing it requires editing only `RuntimeStore` internals in `crates/taiz/src/runtime.rs`; `RuntimeHandle` and public contracts stay unchanged. |
| Decision | **Wrap** (approved for WP-003 on 2026-12-08) |

### 2. `rustversion` (transitive of `arc-swap`)

| Field | Required information |
|---|---|
| Name | `rustversion` |
| Upstream | `https://github.com/dtolnay/rustversion` |
| Version | `1.0.23` (Cargo.lock checksum `cf54715a573b99ac80df0bc206da022bcd442c974952c7b9720069370852e21f`) |
| License | `MIT OR Apache-2.0` (verified in `Cargo.toml` manifest metadata via `cargo metadata --offline`) |
| Transitives | None |
| Purpose | Compile-time `rustc` version conditional compilation macro required by `arc-swap`. |
| Scope | Transitive proc-macro dependency of `arc-swap` in `crates/taiz` only (`taiz-domain` remains dependency-free). |
| Performance | Compile-time proc-macro only; zero runtime hot-path cost. |
| Maintenance | Widely used, actively maintained by `dtolnay`. |
| Security | Proc-macro evaluated at build time; zero network or runtime attack surface. |
| Replacement | Removed automatically if `arc-swap` is ever replaced. |
| Decision | **Adopt (transitive)** |

## Deferred dependencies

- Pingora, Tokio, Hyper, serde, uuid, url, idna, and all other runtime dependencies remain deferred until their designated work packages and individual reviews.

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
