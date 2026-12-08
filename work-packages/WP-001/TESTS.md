# Test plan — WP-001

## Environment record

Record:
- OS and version;
- architecture;
- `rustc --version`;
- `cargo --version`;
- installed Rust components;
- CI runner image.

## Required checks

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check --workspace --all-targets --all-features
```

## Clean-checkout validation

On a clean checkout:
1. Follow README setup instructions.
2. Run all required checks.
3. Confirm no undocumented local files or environment variables are needed.

## CI validation

Confirm CI invokes equivalent checks and fails when a check fails.

## Evidence

Record exact commands, exit status, and concise output summaries in `HANDOFF.md`.
