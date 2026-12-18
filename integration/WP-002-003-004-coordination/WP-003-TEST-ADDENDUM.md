# WP-003 — Additional requirements and test addendum

The original WP-003 specification, runtime contract, and test plan remain authoritative. This addendum makes the observable guarantees and concurrency cases more precise.

## Additional requirements to verify

1. **One publication point:** RuntimeStore is the sole owner of the currently active DomainSnapshot. WP-004 and future adapters may retain RuntimeHandle values but cannot publish snapshots.
2. **Atomic visibility:** a reader sees a complete snapshot and its matching RuntimeGeneration from one immutable publication object. Do not store generation and snapshot in independently updated atomics.
3. **Writer linearization:** competing publishers are serialized. Under the writer coordination mechanism, compare candidate generation against the latest active generation immediately before replacement; checking only before acquiring the writer lock is insufficient.
4. **Reader path:** acquiring a RuntimeHandle must not acquire the writer mutex. Review the actual code path; do not rely only on timing benchmarks.
5. **Lease lifetime:** RuntimeHandle owns a strong reference to its immutable snapshot. Publishing N+1 cannot mutate or invalidate a handle for N.
6. **Failure atomicity:** stale/equal candidates and any pre-publication failure leave the active generation and payload unchanged.
7. **Generation consistency:** the generation exposed by RuntimeHandle must be the generation embedded in the exact DomainSnapshot it owns. Do not duplicate a mutable generation field outside the immutable publication object.
8. **No hidden side effects:** no DNS, filesystem, socket, listener, Pingora, Tokio, or network work in RuntimeStore.
9. **Dependency decision:** `arc-swap` is a candidate only. Inspect the exact version resolved by Cargo.lock and the full relevant dependency/license evidence. If the crate is not needed or audit raises concerns, stop and submit a decision proposal; do not silently switch to another synchronization crate.

## Required additional tests

### Atomic snapshot pairing
Create snapshots with distinct generation/payload markers. Concurrent readers must assert that every acquired handle's generation matches its payload marker. The test must fail if generation and payload can be observed from different publications.

### Writer race / stale-after-lock test
Arrange two writers with deterministic barriers so the higher generation publishes first. Then release the lower-generation writer. The lower writer must be rejected after it rechecks the current generation under writer serialization. Use bounded waits; do not use sleeps as correctness conditions.

### Old lease retention
Acquire handle N, publish N+1 and N+2, then verify the retained handle still exposes N and its original immutable contents. A fresh acquire must expose the latest generation.

### Shared store clones
Clone RuntimeStore before concurrent publication. Every clone must observe the same active publication point.

### Failed publication preserves LKG
For equal/lower generation and any explicit publication failure path, compare both generation and representative snapshot contents before and after the attempt.

### Panic/poison behavior
If a standard mutex is used, document and test the chosen poisoned-lock behavior. If the chosen implementation has no poison concept, do not invent a poison error; test its actual failure contract. Never panic in ordinary stale-generation handling.

### Bounded concurrency
Use barriers/channels and bounded timeouts. Avoid flaky sleep-based assertions. Run stress loops as supplementary tests, not as the sole proof of correctness.

## Acceptance note

Code review must verify that readers do not take the writer lock and that one immutable publication object contains both generation and snapshot. Tests alone cannot establish these structural properties. WP-003 is Accepted only after WP-002 is Accepted and all runtime contract tests pass.
