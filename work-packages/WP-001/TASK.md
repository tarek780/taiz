# Execution task — WP-001

You are implementing WP-001 Project Foundation.

Read the repository `AGENTS.md`, `ARCHITECTURE.md`, `DECISIONS.md`,
`DEPENDENCY_REGISTRY.md`, `WORK_PACKAGE_INDEX.md`, and this package's `SPEC.md`,
`TESTS.md`, and `STATUS.md` before editing.

Treat the repository as the only source of truth. Preserve existing work. Do not
implement proxy features or create speculative crates.

Your task is to establish the smallest valid Rust workspace, development checks,
Linux CI, and smoke test described in `SPEC.md`.

Do not add Pingora or other runtime dependencies merely because they are planned for
later packages. Do not silently choose dependency versions or change architecture
decisions. Record all dependencies and exact license evidence.

Run the commands in `TESTS.md`. Record actual command output summaries and environment
in `HANDOFF.md`. Do not claim success for commands not run.

When implementation is complete, set status to `Review Required`, not `Accepted`.
List changed files, test evidence, known limitations, and any decision proposals.
