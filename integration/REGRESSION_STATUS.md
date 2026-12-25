# Regression status

Last updated: 2026-12-25

## WP-009 — Health & Resilience Engine integration

- **Revision**: Working tree on top of `bd8c75f` (`main`, crate version `0.1.3`)
- **Packages included**: `WP-001`..`WP-008`, `WP-009` (`taiz::resilience`, `ADR-008`)
- **Commands executed**:
  - `cargo fmt --all -- --check` — exit `0`
  - `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
  - `cargo test --workspace --all-features --offline` — exit `0` (`4` `taiz` unit tests + `4` `engine_abstraction` tests + `6` `health_resilience` tests + `6` `http_pipeline` tests + `5` `joint_integration` tests + `7` `load_balancing` tests + `6` `pingora_adapter` tests + `6` `routing_upstream` tests + `6` `runtime_lifecycle` tests + `2` `smoke` tests + `7` `taiz-domain` contract tests + `1` `compile_fail` doctest = `60` passed, `0` failed, `0` ignored)
  - `cargo test -p taiz --test health_resilience --offline` — exit `0` (`6` passed, `0` failed, `0` ignored)
  - `cargo check --workspace --all-targets --all-features --offline` — exit `0`
  - `cargo doc --workspace --all-features --no-deps --offline` — exit `0`
- **Known failures and owners**: None
- **Environment**: Pop!_OS 24.04 LTS (`x86_64`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`

## WP-008 — Load Balancing Engine integration

- **Revision**: Working tree on top of `8602390` (`main`, crate version `0.1.2`)
- **Packages included**: `WP-001`..`WP-007`, `WP-008` (`taiz::lb`, `ADR-007`)
- **Commands executed**:
  - `cargo fmt --all -- --check` — exit `0`
  - `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
  - `cargo test --workspace --all-features --offline` — exit `0` (`4` `taiz` unit tests + `4` `engine_abstraction` tests + `6` `http_pipeline` tests + `5` `joint_integration` tests + `7` `load_balancing` tests + `6` `pingora_adapter` tests + `6` `routing_upstream` tests + `6` `runtime_lifecycle` tests + `2` `smoke` tests + `7` `taiz-domain` contract tests + `1` `compile_fail` doctest = `54` passed, `0` failed, `0` ignored)
  - `cargo test -p taiz --test load_balancing --offline` — exit `0` (`7` passed, `0` failed, `0` ignored)
  - `cargo check --workspace --all-targets --all-features --offline` — exit `0`
  - `cargo doc --workspace --all-features --no-deps --offline` — exit `0`
- **Known failures and owners**: None
- **Environment**: Pop!_OS 24.04 LTS (`x86_64`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`

## WP-007 — Routing & Upstream Registry integration

- **Revision**: Working tree on top of `5675562` (`main`, crate version `0.1.1`)
- **Packages included**: `WP-001`..`WP-006`, `WP-007` (`taiz::routing`, `PathPrefix::matches_path` via `ADR-006`). Accepted 2026-12-20 (`47` tests passing).
- **Commands executed**:
  - `cargo fmt --all -- --check` — exit `0`
  - `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
  - `cargo test --workspace --all-features --offline` — exit `0` (`4` `taiz` unit tests + `4` `engine_abstraction` tests + `6` `http_pipeline` tests + `5` `joint_integration` tests + `6` `pingora_adapter` tests + `6` `routing_upstream` tests + `6` `runtime_lifecycle` tests + `2` `smoke` tests + `7` `taiz-domain` contract tests + `1` `compile_fail` doctest = `47` passed, `0` failed, `0` ignored)
  - `cargo test -p taiz --test routing_upstream --offline -- --nocapture` — exit `0` (`6` passed, `0` failed, `0` ignored; release benchmark: `93 ns` / `560 ns` / `5063 ns` / `28468 ns` per match for `10`/`100`/`1000`/`5000` routes)
  - `cargo check --workspace --all-targets --all-features --offline` — exit `0`
  - `cargo doc --workspace --all-features --no-deps --offline` — exit `0`
- **Known failures and owners**: None
- **Environment**: Pop!_OS 24.04 LTS (`x86_64`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`

## WP-006 — HTTP Proxy Pipeline integration

- **Revision**: Working tree on top of `5675562` (`main`, crate version `0.1.1`)
- **Packages included**: `WP-001`..`WP-005`, `WP-006` (`taiz::pipeline` + `PingoraEngine::with_pipeline`). Accepted 2026-12-18 (`41` tests passing).
- **Commands executed**:
  - `cargo fmt --all -- --check` — exit `0`
  - `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
  - `cargo test --workspace --all-features --offline` — exit `0` (`4` `taiz` unit tests + `4` `engine_abstraction` tests + `6` `http_pipeline` tests + `5` `joint_integration` tests + `6` `pingora_adapter` tests + `6` `runtime_lifecycle` tests + `2` `smoke` tests + `7` `taiz-domain` contract tests + `1` `compile_fail` doctest = `41` passed, `0` failed, `0` ignored)
  - `cargo test -p taiz --test http_pipeline --offline` — exit `0` (`6` passed, `0` failed, `0` ignored)
  - `cargo check --workspace --all-targets --all-features --offline` — exit `0`
  - `cargo doc --workspace --no-deps --offline` — exit `0`
- **Known failures and owners**: None
- **Environment**: Pop!_OS 24.04 LTS (`x86_64`, Linux `7.1.5-76070105-generic`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`

## WP-005 — Pingora Integration Adapter

- **Packages included**: `WP-001`..`WP-005` (`taiz::engine::pingora`, `pingora =0.9.1`)
- **Result**: Passed all workspace checks (`35` tests). Accepted 2026-12-18.

## WP-002 + WP-003 + WP-004 — Joint Integration & Verification Batch

- **Packages included**: `WP-001`, `WP-002`, `WP-003`, `WP-004`
- **Result**: Passed all workspace checks and joint integration tests (`28` tests). Accepted 2026-12-18.

## WP-003 — Runtime Lifecycle integration

- **Packages included**: `WP-001`, `WP-002`, `WP-003` (`taiz::runtime`)
- **Result**: Passed all 4 workspace checks (`18` tests). Accepted 2026-12-17.

## WP-002 — Domain Models & Contracts integration

- **Packages included**: `WP-001`, `WP-002` (`crates/taiz-domain` v0.1.1)
- **Result**: Passed all 4 workspace checks (`11` tests). Accepted 2026-12-08.

## WP-001 — Project Foundation baseline

- **Packages included**: `WP-001` (`crates/taiz`)
- **Result**: Passed all 4 workspace checks and clean-checkout validation (exit `0`). Accepted 2026-12-08.
