# taiz — Proxy Runtime Foundation

This repository is the implementation source of truth for **taiz**, a Rust-based,
Linux-first programmable reverse proxy and API gateway.

## Current implementation target

The first milestone is a minimal, production-minded HTTP reverse proxy using Pingora
behind a product-owned adapter. The product's domain models, contracts, configuration,
and policies must not depend on Pingora types.

Current status: **WP-001 (Project Foundation)** establishes the minimal Rust Cargo
workspace, toolchain configuration, formatting/linting gates, Linux CI workflow, and
smoke tests. No proxy listener or Pingora integration exists yet.

## Workspace layout

- `Cargo.toml` — Cargo workspace root (`resolver = "3"`, `edition = "2024"`,
  `rust-version = "1.100"`, `unsafe_code = "forbid"`).
- `rust-toolchain.toml` — Pins the `stable` channel with `rustfmt` and `clippy`.
- `crates/taiz/` — Initial foundation crate (`lib.rs`, `main.rs`, `tests/smoke.rs`).
- `crates/taiz-domain/` — Engine-independent domain models and validation contracts (`domain-v1`).
- `.github/workflows/ci.yml` — Linux CI running formatting, clippy, tests, and check on
  `ubuntu-24.04`.

### Toolchain and edition rationale

- **Edition 2024 / MSRV 1.100**: Uses the Rust 2024 edition targeting `rust-version = "1.100"`
  (verified on `rustc 1.100.0`).
- **Channel `stable` in `rust-toolchain.toml`**: Ensures offline local environments and
  GitHub Actions CI (`dtolnay/rust-toolchain@stable`) agree on `rustfmt` and `clippy`
  components without pinning a patch-specific toolchain name.

## Verification commands

Run all workspace quality gates from the repository root:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check --workspace --all-targets --all-features
```

## How to start

1. Read `AGENTS.md`.
2. Read `ARCHITECTURE.md` and `DECISIONS.md`.
3. Find the assigned work package in `work-packages/`.
4. Check its prerequisites and status in `WORK_PACKAGE_INDEX.md` and
   `IMPLEMENTATION_STATUS.md`.
5. Follow its `SPEC.md`, `TASK.md`, and `TESTS.md`.
6. Record evidence and handoff notes in `STATUS.md` and `HANDOFF.md` before requesting
   review.

Do not infer requirements from chat history. The repository is authoritative.
