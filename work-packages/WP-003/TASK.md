# WP-003 — Implementation Tasks

## Before coding
1. Read `AGENTS.md`, `ARCHITECTURE.md`, `DECISIONS.md`, `DEPENDENCY_REGISTRY.md`, `WORK_PACKAGE_INDEX.md`, and this package.
2. Inspect the actual `crates/taiz` and `crates/taiz-domain` source trees and public exports.
3. Verify WP-001 and WP-002 prerequisite status. Do not bypass the `Accepted` gate. If WP-002 remains `Review Required`, stop and report `Blocked` until the owner records acceptance.
4. Confirm exact `DomainSnapshot` ownership, Clone/Send/Sync properties, and `RuntimeGeneration` ordering APIs. Do not guess.
5. Record baseline test results before changes.

## Implementation
1. Add a bounded runtime module to the existing `taiz` crate.
2. Implement `RuntimeHandle` as an immutable, owned snapshot lease.
3. Implement shared `RuntimeStore`: lock-free/lock-free-to-call readers (no writer mutex), serialized writers, atomic publication, and shared state across clones.
4. Evaluate and, if approved, add `arc-swap` using the exact audited version. Record direct/transitive runtime dependencies in `DEPENDENCY_REGISTRY.md`.
5. Implement typed publication errors and stable error inspection.
6. Enforce strictly increasing generations; never wrap.
7. Keep `taiz-domain` unchanged unless a genuine contract defect is discovered. A domain contract change requires a decision proposal.
8. Export only the minimum intended public API from `taiz`.
9. Add unit, integration, concurrency, and compile-time boundary tests.
10. Update package status and handoff with actual commands/results.

## File ownership
May create/modify: runtime module under `crates/taiz/`; `crates/taiz/Cargo.toml` only if an approved dependency is required; root Cargo manifest/lock only as required; `DEPENDENCY_REGISTRY.md`; tests owned by `taiz`; this package's `STATUS.md` and `HANDOFF.md`.

Do not modify `crates/taiz-domain/**` unless an approved contract defect requires it. Do not modify future Pingora adapter/pipeline, unrelated packages, or project-wide decisions.

## Non-goals
No Pingora, Tokio, Hyper, listeners/server lifecycle, config parser/file watcher/admin API, route matching/LB execution, DNS, TLS/cache/security engines, background task framework, unbounded channels/event bus, IPC/multi-process, or speculative crate.

## Completion
Run all commands in `TESTS.md`, update `STATUS.md` and `HANDOFF.md`, and set status to `Review Required`, never `Accepted`.
