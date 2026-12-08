# WP-001 — Project Foundation

## Objective

Create a clean, reproducible Rust workspace foundation and repository governance
structure that allows any developer or coding agent to work from repository files
alone.

## Context

The product is a Linux-first, Rust-based reverse proxy and API gateway. Pingora is
the intended initial data-plane engine, but product architecture must remain
independent of Pingora. The MVP is a standalone HTTP reverse proxy. There is no UI,
marketplace, or AI functionality in the product.

This package establishes the development foundation only. It does not implement
proxy behavior.

## Prerequisites

None.

## Scope

1. Create the Rust workspace root and the minimum initial application/package
   structure justified by current implementation.
2. Add baseline formatting, linting, and test commands.
3. Add CI for supported Linux builds.
4. Add repository documentation and governance files.
5. Ensure dependency additions are explicit and recorded.
6. Add a minimal smoke test proving the workspace builds and tests.

## Non-goals

- Implementing an HTTP listener or reverse proxy.
- Integrating Pingora.
- Defining final domain contracts.
- Implementing configuration reload.
- Adding Docker/Kubernetes manifests.
- Adding UI, marketplace, plugins, or AI functionality.
- Creating speculative crates for future features.

## File ownership

May create or modify:
- Cargo workspace manifests.
- Minimal source and test files needed to prove the workspace.
- CI workflow files.
- `.gitignore`, rust-toolchain configuration if justified.
- Foundation documentation files.

Must not define or freeze:
- Domain model types.
- Proxy engine traits.
- Request pipeline hook contracts.
- Runtime configuration schemas.

## Dependency policy

Keep dependencies to the minimum required for the workspace smoke test. Do not add
Pingora in this package unless the implementation explicitly demonstrates that it is
required for the foundation; the expected decision is to add it in WP-005.

Every dependency must be recorded in `DEPENDENCY_REGISTRY.md` with exact version and
license evidence.

## Implementation steps

1. Inspect the repository state. Preserve existing valid work; do not overwrite files
   blindly.
2. Establish the workspace layout. Start with the smallest viable crate/application
   structure; do not create all future domain crates.
3. Configure Rust edition and minimum supported toolchain deliberately. Record the
   selected values and rationale.
4. Configure `cargo fmt` and `cargo clippy` as standard quality gates.
5. Add a minimal test target and smoke test.
6. Add Linux CI that checks formatting, linting, tests, and compilation.
7. Verify a clean checkout can execute the documented commands.
8. Update README and project status with actual results.
9. Record any unresolved toolchain or CI limitations.

## Tests

Required commands, adjusted only when the chosen workspace layout requires it:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check --workspace --all-targets --all-features
```

If there are no features or no multiple packages yet, commands must still be valid
for the chosen workspace.

## Acceptance criteria

- A clean checkout builds successfully on the declared Linux target.
- Formatting check passes.
- Clippy passes with warnings denied, or documented exceptions are explicitly
  reviewed and narrowly scoped.
- All workspace tests pass.
- CI runs the same quality gates.
- No speculative feature crates are introduced.
- No unreviewed dependency is added.
- Repository instructions explain how a new contributor/agent starts and hands off.
- No existing project files are destroyed or silently replaced.

## Deliverables

- Working Rust workspace.
- Minimal smoke test.
- Linux CI workflow.
- Updated README.
- Foundation governance files.
- Updated `IMPLEMENTATION_STATUS.md`.
- Test evidence in this package's handoff.

## Handoff requirements

`HANDOFF.md` must state:
- workspace layout and toolchain;
- exact commands run and results;
- CI workflow location;
- dependencies added and license evidence;
- files changed;
- known limitations;
- confirmation that WP-002 can begin without relying on chat history.

## Status

Ready
