# WP-003 Handoff

## Implementer checklist
- [x] Confirm prerequisite gate.
- [x] Record baseline checks.
- [x] Implement RuntimeStore and RuntimeHandle.
- [x] Record dependency review.
- [x] Add all required tests.
- [x] Run workspace quality gates.
- [x] Update dependency registry.
- [x] Update STATUS.md.
- [x] Complete this handoff.

## Final report

### Summary
Implemented the product-owned runtime snapshot lifecycle in `crates/taiz/src/runtime.rs` (exported as `taiz::runtime`), satisfying `contracts/runtime-lifecycle-v1.md`. `RuntimeStore` publishes validated immutable `DomainSnapshot` generations atomically via a private `arc_swap::ArcSwap<DomainSnapshot>` while serializing competing writers behind a private `Mutex<()>`. Readers acquire owned `RuntimeHandle` leases via `ArcSwap::load_full` without touching the writer mutex.

### Files changed
Created:
- `crates/taiz/src/runtime.rs`
- `crates/taiz/tests/runtime_lifecycle.rs`
- `work-packages/WP-003/{README.md,SPEC.md,TASK.md,TESTS.md,STATUS.md,HANDOFF.md,DEPENDENCY_REVIEW.md,contracts/runtime-lifecycle-v1.md,decisions/README.md}` (copied from foundation spec and updated status/handoff)

Updated:
- `Cargo.lock` (added `arc-swap 1.9.5` and `rustversion 1.0.23`)
- `crates/taiz/Cargo.toml` (added `arc-swap = "=1.9.5"`)
- `crates/taiz/src/lib.rs` (added `pub mod runtime;`)
- `DEPENDENCY_REGISTRY.md`
- `IMPLEMENTATION_STATUS.md`
- `integration/REGRESSION_STATUS.md`
- `work-packages/WP-002/STATUS.md` (recorded `Accepted` per project owner approval)
- `work-packages/WP-003/STATUS.md`
- `work-packages/WP-003/HANDOFF.md`

Unchanged:
- `crates/taiz-domain/**` was not modified.

### Public API
Exported from `taiz::runtime`:
- `RuntimeHandle` (`Clone`, `Debug`, `PartialEq`, `Eq`):
  - `snapshot(&self) -> &DomainSnapshot`: read-only access to the leased domain snapshot.
  - `generation(&self) -> RuntimeGeneration`: generation bound to this lease.
- `RuntimeStore` (`Clone`, `Debug`):
  - `new(initial: DomainSnapshot) -> Self`: initializes active snapshot.
  - `acquire(&self) -> RuntimeHandle`: lock-free/wait-free-to-call reader acquisition without locking writer mutex.
  - `active_generation(&self) -> RuntimeGeneration`: reads active generation without writer mutex.
  - `publish(&self, candidate: DomainSnapshot) -> Result<RuntimeHandle, RuntimePublishError>`: writer-serialized atomic replacement enforcing strictly increasing generation and returning the published handle.
- `RuntimePublishError` (`Debug`, `Clone`, `Copy`, `PartialEq`, `Eq`, `Display`, `Error`):
  - `GenerationNotNewer { active, candidate }`
  - `GenerationExhausted { active }`
  - `WriterLockPoisoned`
  - `code(&self) -> RuntimePublishErrorCode`
- `RuntimePublishErrorCode` (`GenerationNotNewer`, `GenerationExhausted`, `WriterLockPoisoned`, `as_str(&self) -> &'static str`, `Display`).

### Runtime semantics
- **Acquisition**: `RuntimeStore::acquire` calls `ArcSwap::load_full`, returning an owned `RuntimeHandle(Arc<DomainSnapshot>)` immediately without locking the writer mutex and without holding an `arc-swap` guard slot across request lifetimes.
- **Publication**: `RuntimeStore::publish` locks the private writer `Mutex<()>`, reads the active `RuntimeGeneration`, rejects `active.next().is_none()` (`GenerationExhausted`), rejects `candidate.generation() <= active` (`GenerationNotNewer`), constructs the `RuntimeHandle` from the new `Arc`, and swaps it atomically via `ArcSwap::store`.
- **Last-known-good**: Any domain validation error before `publish`, or any error during `publish` (including `GenerationNotNewer`, `GenerationExhausted`, or `WriterLockPoisoned`), leaves the active snapshot untouched and readable.
- **Old-handle lifetime**: Existing `RuntimeHandle` values keep their `Arc<DomainSnapshot>` alive until dropped; cloning or dropping one handle does not affect others.

### Dependency audit
- Direct normal dependency added to `crates/taiz`: `arc-swap = "=1.9.5"` (`MIT OR Apache-2.0`, `https://github.com/vorner/arc-swap`, checksum `84a22b5d51209f6de83d37a0b33d320acb8da88823e42a94c075140708f032a5`).
- Transitive normal dependency: `rustversion = 1.0.23` (proc-macro only, `MIT OR Apache-2.0`, `https://github.com/dtolnay/rustversion`, checksum `cf54715a573b99ac80df0bc206da022bcd442c974952c7b9720069370852e21f`).
- Verified via `cargo tree -p taiz -e normal --offline` and `cargo metadata --format-version 1 --offline`.
- `taiz-domain` remains free of external dependencies (`cargo tree -p taiz-domain -e normal --offline`).
- Replacement strategy: `ArcSwap` is private inside `RuntimeStore`; replacing it requires changing only `RuntimeStore` internals.

### Tests and commands
Toolchain & OS: `Pop!_OS 24.04 LTS` (`x86_64`, Linux `7.1.5-76070105-generic`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

Baseline before WP-003 edits:
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-features`, `cargo check --workspace --all-targets --all-features`: all exited `0` (`11` passed, `0` failed, `0` ignored).

After WP-003 implementation:
- `cargo fmt --all -- --check` — exit `0`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
- `cargo test --workspace --all-features` — exit `0` (`18` passed, `0` failed, `0` ignored):
  - `taiz` unit tests (`3` passed): `tests::foundation_metadata_is_populated`, `runtime::tests::readers_never_acquire_writer_lock`, `runtime::tests::poisoned_writer_lock_reports_error_and_preserves_lkg_reads`
  - `taiz` integration tests (`runtime_lifecycle.rs`, `5` passed): `construction_initial_state_and_shared_clones`, `publication_lkg_rejection_and_exhaustion`, `snapshot_lease_retains_old_generation_across_replacements`, `concurrent_readers_observe_consistent_snapshots`, `competing_writers_never_regress_active_generation`
  - `taiz` smoke tests (`smoke.rs`, `2` passed): `library_smoke_check`, `binary_smoke_check`
  - `taiz-domain` contract tests (`domain_contracts.rs`, `7` passed) + `1` `compile_fail` doctest
- `cargo check --workspace --all-targets --all-features` — exit `0`
- `cargo test -p taiz --offline` — exit `0` (`10` passed, `0` failed, `0` ignored)
- `cargo tree -p taiz -e normal --offline` — confirmed `arc-swap v1.9.5` -> `rustversion v1.0.23 (proc-macro)` and `taiz-domain v0.1.0`

### Architecture boundary
Confirmed: no Pingora, Tokio, Hyper, `ArcSwap`, or `Mutex` types appear in `taiz::runtime` public signatures, and `taiz-domain` has zero third-party dependencies.

### Limitations
- External resource retirement/draining, listener lifecycle, config parsing/watching, hot-reload source watchers, IPC, and lifecycle event delivery are deferred to later packages (`WP-011` and engine packages).
- `RuntimePublishError` does not freeze a wire/IPC serialization format.

### Decision proposals
None. No accepted architecture decision was modified.

### Joint-batch addendum re-verification (2026-12-17)

- **Base commit**: `5675562` (`main`, dirty working tree with addendum updates)
- **Additional test**: `stale_writer_rejected_after_higher_generation_publishes` in `crates/taiz/tests/runtime_lifecycle.rs` (deterministic `mpsc` barrier proving lower-generation writer is rejected after higher generation publishes).
- **Commands**: `cargo test -p taiz --offline` (`20` tests passed across `taiz`: `3` unit + `4` engine + `5` joint integration + `6` runtime lifecycle + `2` smoke, `0` failed, `0` ignored) and `cargo tree -p taiz -e normal --offline` (`arc-swap v1.9.5` -> `rustversion v1.0.23`, `taiz-domain v0.1.1`).
- **Reviewer acceptance**: Project owner (`Accepted` on `2026-12-17`).

### Status
`Accepted`
