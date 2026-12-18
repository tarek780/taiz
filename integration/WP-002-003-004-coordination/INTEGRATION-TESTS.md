# Cross-package integration tests: WP-002 + WP-003 + WP-004

These tests validate the contracts together without Pingora, network access, or external services.

## Fixture

Construct two valid domain snapshots through the public WP-002 API:
- Snapshot A: generation N and a unique marker in a route/backend identifier or other stable domain field.
- Snapshot B: generation N+1 and a different marker.

Use only real constructors and validation paths. Do not bypass invariants with private-field access or test-only unsafe construction.

## Scenario 1 — Domain to runtime to engine

1. Build valid Snapshot A.
2. Initialize RuntimeStore with A.
3. Acquire handle A.
4. Create test FakeEngine with a capability set satisfying a small requirement set.
5. Call prepare using handle A.
6. Assert the fake engine records generation N and can read the expected domain marker.
7. Assert engine descriptor/capabilities remain independent of concrete Pingora types.

Expected: prepare succeeds and records exactly the supplied generation.

## Scenario 2 — Snapshot replacement does not mutate retained engine input

1. Keep handle A retained by the test/fake engine as allowed by the WP-004 contract.
2. Publish Snapshot B through RuntimeStore only.
3. Acquire handle B from RuntimeStore.
4. Assert handle A still reads generation N and marker A.
5. Assert handle B reads generation N+1 and marker B.
6. Assert the fake engine's retained handle still reads A unless it is explicitly prepared/reconfigured again with B.

Expected: old leases remain stable; new acquisitions see the new generation. WP-004 does not silently refresh a retained handle.

## Scenario 3 — Rejected publication preserves runtime observed by engine

1. Prepare fake engine with handle for generation N+1.
2. Attempt to publish an equal or lower generation.
3. Assert publication returns the documented typed error.
4. Acquire a fresh handle and assert it still contains generation N+1 and its marker.
5. Assert fake engine state was not modified by the rejected publication.

Expected: failed publication has no visible side effect.

## Scenario 4 — Capability negotiation is independent of domain/runtime

1. Provide a fake engine that supports HTTP/1.1 and graceful shutdown, but not HTTP/3.
2. Required HTTP/1.1 plus optional HTTP/3 succeeds.
3. Required HTTP/3 fails with the typed missing-capability error.
4. A conditional capability succeeds only when its typed condition context is satisfied.

Expected: deterministic negotiation; no domain model or runtime publication changes.

## Scenario 5 — Lifecycle failure semantics

Use separate fake-engine instances to simulate prepare, start, and shutdown failures.
- Prepare failure must not leave engine Prepared or Running.
- Start failure must not leave engine Running.
- Shutdown failure must follow the documented state/error contract and must not claim that connections drained.
- Invalid call order must return typed transition errors.

Expected: no false-success lifecycle state.

## Scenario 6 — Ownership boundaries

Review and, where possible, enforce by compile/dependency checks:
- `taiz-domain` does not depend on `taiz`.
- WP-002 domain API has no Pingora/Tokio/Hyper types.
- WP-003 runtime API has no Pingora/Tokio/Hyper types.
- WP-004 public engine abstraction has no concrete engine/runtime synchronization types.
- Only WP-003 owns RuntimeStore publication.
- Only WP-005 may introduce Pingora adapter dependencies.

## Test execution

Run these as integration tests in the existing workspace's most appropriate test target. Avoid creating a new crate solely for these tests unless the workspace's crate visibility makes it necessary. Do not expose private implementation internals just to make tests possible; prefer public contracts and narrowly scoped internal unit tests.
