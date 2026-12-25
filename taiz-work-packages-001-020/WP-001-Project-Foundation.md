# WP-001 — Project Foundation

**Status:** Reported completed by project owner; verify against repository before treating as Accepted.  
**Type:** Workspace foundation and engineering governance  
**Blocks:** All subsequent work packages

## Objective

Establish a reproducible Rust workspace and engineering baseline for Taiz. The repository must be buildable, testable, understandable, and usable by multiple independent contributors or coding agents without relying on conversation history.

## Scope

- Rust workspace layout and crate conventions.
- Minimum supported Rust version and toolchain policy.
- Formatting, linting, testing, documentation, and CI.
- Repository structure and ownership rules.
- Dependency and license governance.
- Decision records and work-package tracking.
- Local, offline-friendly verification instructions where practical.

## Non-goals

- Implementing proxy functionality.
- Selecting or implementing the final runtime architecture.
- Building UI, Marketplace, or AI features.
- Prematurely creating a crate for every conceptual subsystem.

## Required decisions and artifacts

1. Workspace manifest and crate naming conventions.
2. `rust-toolchain.toml` or documented toolchain policy.
3. `.cargo/config.toml` only where justified.
4. Formatting and lint configuration.
5. GitHub Actions or equivalent CI workflows.
6. `DEPENDENCY_REGISTRY.md`.
7. Architecture Decision Records (ADRs) convention.
8. `WORK_PACKAGES.md` index and status convention.
9. Contributor/agent instructions describing build, test, review, and handoff.
10. Reproducible commands for offline or restricted-network verification where dependencies are already cached.

## Engineering rules

- Prefer mature, maintained Rust libraries over reimplementation.
- Check license and transitive dependency licenses before adoption.
- Performance-sensitive data-plane code should remain Rust-first.
- Do not add dependencies without an owner, reason, and verification.
- Avoid broad `allow` lint attributes and unexplained warnings.
- Never claim tests passed without running them.
- Generated code must be reviewed and tested like handwritten code.
- Keep secrets and local environment files out of version control.

## Verification

At minimum, document and run the repository's supported equivalents of:

```bash
cargo fmt --check
cargo check --workspace
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps
```

CI must run on the supported Linux target. Add additional targets only when they are genuinely supported.

## Acceptance criteria

- A clean checkout can follow documented setup and verification steps.
- Workspace membership and crate conventions are documented.
- CI runs the required checks.
- Dependency and license review process exists.
- Agent handoffs and WP status are reproducible.
- No proxy feature is claimed as implemented merely because the workspace builds.

## Deliverables

Workspace baseline, CI, engineering guide, dependency registry, ADR convention, WP index, and a verification report.
