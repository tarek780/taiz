# Runtime Lifecycle Contract v1

## Purpose
Define the runtime snapshot publication contract consumed by future request-processing and configuration components.

## Terms
- **DomainSnapshot:** immutable, validated domain configuration aggregate from `taiz-domain`.
- **RuntimeGeneration:** monotonically ordered generation identifier owned by `taiz-domain`.
- **RuntimeStore:** shared publication point for the currently active snapshot.
- **RuntimeHandle:** owned immutable lease to one specific snapshot generation.
- **Candidate:** fully constructed `DomainSnapshot` proposed for publication.

## Invariants
1. Exactly one snapshot is active in a RuntimeStore at a time.
2. A reader obtains a handle to one complete snapshot.
3. A handle never changes the generation it refers to.
4. Publishing a candidate is atomic from readers' perspective.
5. Candidate generation must be strictly greater than active generation.
6. Failed publication leaves active snapshot unchanged.
7. A previously acquired handle remains usable after a newer snapshot is published.
8. Cloned RuntimeStore handles share the same active snapshot.
9. Reader acquisition does not wait for the writer coordination mutex.
10. Runtime lifecycle performs no I/O or engine-specific operations.

## Publication semantics
Given active generation `g` and candidate generation `c`:
- `c > g`: publication may succeed.
- `c == g`: reject as `GenerationNotNewer`.
- `c < g`: reject as `GenerationNotNewer`.

Concurrent writers must be serialized. If generation 12 is published before competing generation 11, generation 11 must be rejected.

## Failure semantics
No error path may replace or corrupt the active snapshot. Candidate construction/validation happens before publication. A failed candidate is never partially visible.

## Request consistency
A request acquires one RuntimeHandle at its entry boundary and retains it for the request lifetime. All route/config/policy lookups for that request must use the same handle. This package provides the lease primitive; wiring it into the HTTP pipeline belongs to later work.

## Deferred
External resource retirement/draining; listener lifecycle; engine/service start/stop; config parsing/watching; IPC and multi-process publication; lifecycle event delivery.
