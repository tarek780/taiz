# Regression status

Last updated: 2026-12-08

## WP-003 — Runtime Lifecycle integration

- **Revision**: Working tree on top of `8e08ec9` (`main`)
- **Packages included**: `WP-001`, `WP-002` (`crates/taiz-domain` v0.1.0), `WP-003` (`crates/taiz` v0.1.0 with `taiz::runtime`)
- **Commands executed**:
  - `cargo fmt --all -- --check` — exit `0`
  - `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
  - `cargo test --workspace --all-features` — exit `0` (`3` `taiz` unit tests + `5` `runtime_lifecycle` integration/concurrency tests + `2` `smoke` tests + `7` `taiz-domain` contract tests + `1` `compile_fail` doctest = `18` passed, `0` failed, `0` ignored)
  - `cargo check --workspace --all-targets --all-features` — exit `0`
  - `cargo tree -p taiz -e normal --offline` — verified `arc-swap v1.9.5` -> `rustversion v1.0.23 (proc-macro)` and `taiz-domain v0.1.0`
- **Known failures and owners**: None
- **Environment**: Pop!_OS 24.04 LTS (`x86_64`, Linux `7.1.5-76070105-generic`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`

## WP-002 — Domain Models & Contracts integration

- **Packages included**: `WP-001`, `WP-002` (`crates/taiz-domain` v0.1.0)
- **Result**: Passed all 4 workspace checks (`11` tests). Accepted 2026-12-08.

## WP-001 — Project Foundation baseline

- **Packages included**: `WP-001` (`crates/taiz` v0.1.0)
- **Result**: Passed all 4 workspace checks and clean-checkout validation (exit `0`). Accepted 2026-12-08.
