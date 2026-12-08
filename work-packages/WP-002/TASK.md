# Execution task — WP-002

Implement WP-002 exactly as described in `SPEC.md`.

Before editing, read root `AGENTS.md`, `ARCHITECTURE.md`, `DECISIONS.md`,
`DEPENDENCY_REGISTRY.md`, `WORK_PACKAGE_INDEX.md`, and this package's `SPEC.md`,
`TESTS.md`, and `STATUS.md`.

Verify WP-001 is Accepted and inspect the actual workspace. If that prerequisite is
not met, do not begin implementation; report the blocker.

Build only the minimal engine-independent domain API: typed identifiers, generation
identity, validated host/port/endpoint values, route definitions, upstream groups,
aggregate validation, and structured errors.

Keep Pingora, Tokio, Hyper, network I/O, DNS resolution, configuration parsing, and
runtime concurrency out of the domain crate. Do not implement router execution,
load balancing, health checks, TLS management, or the Pingora adapter.

Do not add serde, UUID, URL, IDNA, or other dependencies by default. Any required
dependency needs exact package/version/license/transitive review and a registry entry.

Run all commands in `TESTS.md`. Record exact commands, environment, and outcomes in
`HANDOFF.md`. Set status to `Review Required` when ready; never mark it Accepted.
