# Dependency registry

No third-party runtime dependency is approved by this initial foundation document.

## Current status (WP-001 & WP-002)

- Third-party dependencies added: **None** (`0` external crates in `Cargo.toml` / `Cargo.lock`).
- Only internal workspace linkage (`taiz` -> `taiz-domain`) and the Rust standard library (`std`) are used across WP-001 and WP-002.
- Pingora, serde, uuid, url, idna, and all other third-party runtime dependencies remain deferred until their designated work packages and full license/security review.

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

A dependency remains provisional until the required evidence is recorded.
