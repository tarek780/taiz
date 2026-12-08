# WP-003 — Runtime Lifecycle Specification

**Status:** Ready for implementation only after prerequisite gate is satisfied  
**Domain:** Domain 01 — Proxy & Traffic Runtime  
**Prerequisites:** WP-001 Accepted; WP-002 Accepted  
**Primary package:** existing `taiz` crate  
**Domain dependency:** `taiz-domain`

## 1. Objective
Implement a small, product-owned runtime lifecycle component that safely publishes immutable `DomainSnapshot` generations and lets request-processing code acquire a stable snapshot handle.

Guarantees:
1. A reader observes one complete generation, never a mixture.
2. A request can retain its acquired snapshot for its entire lifetime.
3. Publishing a valid newer snapshot is atomic.
4. Failed, stale, or conflicting publication leaves the active snapshot unchanged.
5. Runtime generation numbers never move backwards.
6. Readers do not take a blocking mutex on snapshot acquisition.
7. Runtime lifecycle has no Pingora, Tokio, Hyper, or network-I/O dependency.

## 2. Architectural placement
Implement this in the existing `taiz` crate as a bounded `runtime` module; adapt the precise source path to the actual layout. `taiz-domain` remains the owner of domain types and validation. Runtime lifecycle may consume `DomainSnapshot` and `RuntimeGeneration`, but must not redefine them. Do not create a new crate for this package.

## 3. Core concepts

### RuntimeStore
A cloneable handle to shared runtime state. Clones refer to the same active generation.
- initialize from one valid `DomainSnapshot`;
- acquire the currently published snapshot;
- publish a newer candidate;
- reject stale/equal generations;
- serialize competing writers without putting a mutex on the reader path.

### RuntimeHandle
An owned immutable lease to one snapshot generation.
- read-only access to the domain snapshot and generation;
- remains valid after a newer snapshot is published;
- cheaply cloneable for request-scoped use.

### Publication errors
Expose typed, inspectable errors distinguishing at least: candidate generation not newer than active; writer coordination lock poisoned (if a standard mutex is used); and other publication failures. Callers must not parse display strings.

## 4. Atomic publication strategy
Preferred candidate: `arc-swap` for read-mostly atomic `Arc` snapshot access. Before adding it, inspect exact version and manifest/license, inspect normal/transitive runtime dependencies, record purpose/version/license/maintenance/security/replacement strategy in `DEPENDENCY_REGISTRY.md`, and update `Cargo.lock`. This package reviewed `arc-swap` 1.9.5 as a candidate, not a blanket approval. If audit finds a blocker, stop and submit a decision proposal rather than silently substituting an unreviewed mechanism.

A writer-only mutex is acceptable to serialize rare publications. Snapshot readers must not acquire that mutex. Do not use `RwLock<Arc<_>>` on every request unless a documented benchmark and approved decision justify it.

## 5. Generation policy
- Initial snapshot may use `RuntimeGeneration::INITIAL` (generation zero).
- Every candidate must have a generation strictly greater than the active generation.
- Equal or lower generations are rejected.
- Generation overflow must never wrap; `RuntimeGeneration::next() == None` is exhaustion.
- The lifecycle component does not invent or silently rewrite candidate generations.

## 6. Last-known-good
The store accepts only a fully constructed `DomainSnapshot`; domain validation belongs to `taiz-domain`. Candidate construction/validation happens before publication. Any validation/publication failure leaves the active snapshot untouched. No partially published state is permitted.

## 7. Concurrency and request consistency
- Snapshot acquisition is read-only and safe across threads.
- Publishing is serialized.
- A `RuntimeHandle` retains its snapshot until all handles are dropped.
- New acquisitions after completed publication observe the new snapshot.
- During a publication race, readers may observe the complete old or complete new generation, never partial state.
- Existing requests retain their acquired handle; do not promise all in-flight requests switch generations at once.

## 8. Shutdown and draining boundary
This package does not own server/listener shutdown because no listener or engine exists yet. Do not implement resource draining prematurely. Handle lifetime establishes snapshot retention only. When snapshots later own external resources, define a separate resource-retirement/draining contract.

## 9. Public API boundary
- Keep implementation details private.
- Expose only the minimum stable API required by later packages.
- Do not expose `ArcSwap`, mutex types, Pingora, Tokio, or Hyper types in public signatures.
- Do not add serde/serialization requirements to runtime snapshots.

## 10. Acceptance criteria
- Required tests in `TESTS.md` pass.
- Concurrent publication/read tests prove generation consistency.
- Old handles remain valid after replacement.
- Stale/equal publication preserves the active generation.
- Readers do not lock the writer mutex.
- No Pingora/Tokio/Hyper dependency is introduced.
- Dependency review and registry are complete.
- Workspace quality gates pass.
- Handoff and status evidence are complete and review accepts implementation.
