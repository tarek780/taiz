# WP-003 — Runtime Lifecycle

**Status:** Implementation status must be verified from repository evidence.  
**Depends on:** WP-002  
**Blocks:** WP-005, WP-006, WP-007, WP-011, WP-013

## Objective

Provide a safe runtime-generation lifecycle for immutable configuration snapshots. Requests must observe a consistent generation, while new generations can be prepared and published without corrupting in-flight work.

## Scope

- Runtime snapshot and generation ownership.
- Runtime store/handle abstractions.
- Atomic generation publication.
- Last Known Good (LKG) behavior.
- Generation validation and conflict handling.
- Rollback and stale update protection.
- In-flight generation lifetime and resource draining contracts.
- Concurrency tests.

## Non-goals

- Parsing all configuration formats.
- Implementing Management API.
- Assuming every resource can be hot-reloaded.
- Implementing multi-process IPC or distributed configuration.

## Lifecycle model

The intended conceptual lifecycle is:

`Source -> Parse -> Normalize -> Validate -> Resolve dependencies/inheritance -> Detect conflicts -> Build candidate generation -> Check resource compatibility -> Publish atomically -> Drain old resources`

WP-011 owns the complete configuration/reload workflow. WP-003 owns the runtime publication and snapshot lifecycle primitives.

## Requirements

- A published generation is immutable from the perspective of readers.
- A request obtains one generation and uses it consistently for its lifetime.
- New requests observe the newly published generation after successful publication.
- Failed candidate construction or validation must not replace the current LKG generation.
- Concurrent updates must have explicit conflict/version semantics.
- Rollback must not silently overwrite a newer valid generation.
- Old resources must remain alive while in-flight users still require them.
- Resource changes that cannot be safely hot-reloaded must be reported as requiring staged replacement or restart.
- Do not assume `ArcSwap` or any particular primitive is correct without evaluating the existing implementation and workload.

## Tests

- Initial generation publication.
- Atomic visibility under concurrent readers.
- Failed candidate leaves current generation unchanged.
- Concurrent update conflict handling.
- Rollback correctness.
- In-flight requests retain their generation.
- Old generation/resource cleanup.
- No use-after-free or inconsistent mixed-generation reads.
- Stress tests and benchmarks for hot read paths.

## Acceptance criteria

- Generation semantics are documented and tested.
- LKG behavior is guaranteed.
- Concurrent update and rollback semantics are explicit.
- In-flight request isolation is demonstrated.
- Runtime primitives remain independent of Pingora and Management API.

## Deliverables

Runtime lifecycle crate/module, concurrency tests, benchmarks, docs, and integration contracts.
