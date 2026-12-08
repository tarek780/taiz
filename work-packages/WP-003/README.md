# WP-003 — Runtime Lifecycle

**Purpose:** Implement the first product-owned runtime snapshot lifecycle for Taiz.

This package is self-contained and executable by any developer or coding agent. The repository is the source of truth; do not rely on chat history.

## Repository context
- Workspace packages currently include `taiz` and `taiz-domain`.
- `taiz-domain` owns `DomainSnapshot` and `RuntimeGeneration`.
- Runtime lifecycle belongs in the existing `taiz` crate as a bounded `runtime` module. Do not create a new crate without evidence and an approved decision.
- The architecture requires a single-process MVP, logical Control Plane / Data Plane separation, atomic runtime publication, last-known-good preservation, and stable per-request generations.

## Prerequisite gate
The published repository status currently records WP-002 as `Review Required`, while repository rules require prerequisites to be `Accepted`. The user has directed the project to proceed to WP-003, so this specification can be prepared now. Implementation must not silently bypass the gate: record WP-002 as `Accepted` only after project-owner acceptance and evidence are present in the repository. Otherwise WP-003 remains `Blocked`.

## Contents
- `SPEC.md` — objective, scope, boundaries and acceptance.
- `TASK.md` — implementation instructions.
- `TESTS.md` — automated test matrix.
- `STATUS.md` — current package state.
- `HANDOFF.md` — required completion report.
- `contracts/runtime-lifecycle-v1.md` — runtime lifecycle contract.
- `DEPENDENCY_REVIEW.md` — dependency candidate review.
- `decisions/README.md` — decision-change policy.

## Non-goals
No Pingora integration, listener management, HTTP request processing, configuration parsing, DNS resolution, TLS resources, cache, routing execution, load balancing, health checks, hot-reload source watcher, IPC, multi-process workers, or observability exporter.
