# WP-004 Handoff

## Implementer checklist
- [x] Confirm all prerequisites are Accepted.
- [x] Inspect existing source and avoid duplicate abstractions.
- [x] Record baseline checks.
- [x] Implement descriptor and capability model.
- [x] Implement deterministic capability negotiation.
- [x] Implement lifecycle contract and typed errors.
- [x] Implement test-only fake engine.
- [x] Verify WP-003 remains sole runtime snapshot publisher.
- [x] Verify no Pingora/Tokio/Hyper leakage.
- [x] Run workspace quality gates.
- [x] Update docs and status.
- [x] Complete this handoff.

## Final report

### Summary
Implemented the product-owned, engine-neutral proxy engine abstraction in `crates/taiz/src/engine/` (exported as `taiz::engine`), satisfying `contracts/proxy-engine-v1.md` and `contracts/capabilities-v1.md`. It defines stable engine descriptors, the 10-area baseline capability matrix with typed conditional constraints, deterministic order-independent capability negotiation, an explicit lifecycle state machine (`Created`, `Prepared`, `Running`, `ShutdownRequested`, `Stopped`, `Failed`), typed machine-readable errors, and the `ProxyEngine` contract verified against a test-only `FakeEngine`.

### Files changed
Created:
- `crates/taiz/src/engine/mod.rs`
- `crates/taiz/src/engine/descriptor.rs`
- `crates/taiz/src/engine/capability.rs`
- `crates/taiz/src/engine/lifecycle.rs`
- `crates/taiz/src/engine/error.rs`
- `crates/taiz/tests/engine_abstraction.rs`
- `crates/taiz/tests/joint_integration.rs` (WP-002 + WP-003 + WP-004 cross-package integration tests)
- `work-packages/WP-004/{README.md,SPEC.md,TASK.md,TESTS.md,STATUS.md,HANDOFF.md,DEPENDENCY_REVIEW.md,contracts/capabilities-v1.md,contracts/proxy-engine-v1.md,decisions/README.md}`

Updated:
- `crates/taiz/src/lib.rs` (added `pub mod engine;`)
- `IMPLEMENTATION_STATUS.md`
- `integration/REGRESSION_STATUS.md`
- `work-packages/WP-003/STATUS.md` (recorded `Accepted` per project owner approval)
- `work-packages/WP-004/STATUS.md`
- `work-packages/WP-004/HANDOFF.md`

Unchanged:
- `crates/taiz-domain/**` was not modified.
- `crates/taiz/src/runtime.rs` was not modified.
- `Cargo.toml`, `crates/taiz/Cargo.toml`, `crates/taiz-domain/Cargo.toml`, `Cargo.lock`, and `DEPENDENCY_REGISTRY.md` required no dependency changes.

### Public API
Exported from `taiz::engine`:
- `ProxyEngine` trait: `descriptor(&self) -> &EngineDescriptor`, `capabilities(&self) -> &CapabilitySet`, `state(&self) -> EngineState`, `validate_capabilities(&self, &[CapabilityRequirement], &CapabilityContext) -> Result<NegotiatedCapabilities, EngineError>`, `prepare(&mut self, RuntimeHandle) -> Result<(), EngineError>`, `start(&mut self) -> Result<(), EngineError>`, `request_shutdown(&mut self) -> Result<ShutdownReceipt, EngineError>`.
- `EngineId`, `EngineDescriptor`: validated stable engine identifier (disallowing `:` / Rust type paths, max 64 bytes), non-empty display name, optional engine/adapter versions.
- `Capability`, `CapabilitySupport`, `CapabilityCondition`, `CapabilityContext`, `CapabilitySet`, `RequirementLevel`, `CapabilityRequirement`, `CapabilityNegotiationStatus`, `NegotiatedCapabilities`, `negotiate_capabilities`.
- `EngineState`, `EngineAction`, `ShutdownReceipt`.
- `EngineError`, `EngineErrorCode`, `CapabilityMismatch`, `CapabilityFailureReason`, `DescriptorErrorKind`.

### Capability matrix
Covers all 10 initial `capabilities-v1` areas (`Http11`, `Http2`, `Http3`, `TlsTermination`, `TlsPassthrough`, `TcpProxy`, `UdpProxy`, `GracefulShutdown`, `RuntimeSnapshotReplacement`, `ListenerReconfiguration`) with `Supported`, `Unsupported`, and `Conditional { condition: CapabilityCondition, note: Option<Arc<str>> }`.
Negotiation merges duplicate requirements (`Required` > `Optional`), evaluates deterministically in `Capability` order, allows unavailable `Optional` capabilities (`OptionalUnavailable`), and returns all unmet `Required` capabilities in deterministic `Capability` order inside `EngineError::IncompatibleCapabilities`.

### Lifecycle semantics
- `Created -> Prepared` (`prepare(handle)`), or `Created -> Failed` on preparation error (never reports `Prepared`).
- `Prepared -> Running` (`start()`), or `Prepared -> Failed` on startup error (never reports `Running`).
- `Running -> ShutdownRequested | Stopped` (`request_shutdown()`), returning `ShutdownReceipt` with `connections_drained = false` unless draining is actually verified.
- Repeated `prepare` outside `Created`, repeated `start` outside `Prepared`, `start` before `prepare`, and `request_shutdown` in unstarted/failed states (`Created`, `Prepared`, `Failed`) return `EngineError::InvalidLifecycleTransition`.
- Repeated `request_shutdown` in `ShutdownRequested` or `Stopped` is idempotent (`already_requested = true`).

### Runtime boundary
`ProxyEngine::prepare` consumes one immutable `taiz::runtime::RuntimeHandle` from WP-003. Neither `ProxyEngine` nor `taiz::engine` owns snapshot publication, mutates `DomainSnapshot`, or introduces a second store; `WP-003` (`RuntimeStore`) remains the sole snapshot publisher.

### Tests and exact command results
Base commit: `5675562` (`main`, uncommitted working tree containing WP-004 and joint-batch integration updates).
Toolchain & OS: `Pop!_OS 24.04 LTS` (`x86_64`, Linux `7.1.5-76070105-generic`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

Baseline before WP-004 changes:
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-features`, `cargo check --workspace --all-targets --all-features`, `cargo doc --workspace --no-deps`: all exited `0` (`18` passed, `0` failed, `0` ignored).

After WP-004 implementation and joint-batch integration tests:
- `cargo fmt --all -- --check` — exit `0`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
- `cargo test --workspace --all-features` — exit `0` (`28` passed, `0` failed, `0` ignored):
  - `taiz` unit tests (`3` passed)
  - `taiz` integration tests (`tests/engine_abstraction.rs`, `4` passed: `descriptor_validates_id_and_metadata_without_rust_type_names`, `capability_representation_is_complete_and_deterministic`, `capability_negotiation_handles_supported_unsupported_conditional_and_duplicates`, `fake_engine_satisfies_contract_and_failure_semantics`)
  - `taiz` cross-package integration tests (`tests/joint_integration.rs`, `5` passed: `scenario_1_domain_to_runtime_to_engine`, `scenario_2_snapshot_replacement_does_not_mutate_retained_engine_input`, `scenario_3_rejected_publication_preserves_runtime_observed_by_engine`, `scenario_4_capability_negotiation_independent_of_domain_and_runtime`, `scenario_5_lifecycle_failure_semantics`)
  - `taiz` integration tests (`tests/runtime_lifecycle.rs`, `6` passed, including `stale_writer_rejected_after_higher_generation_publishes`)
  - `taiz` smoke tests (`tests/smoke.rs`, `2` passed)
  - `taiz-domain` contract tests (`tests/domain_contracts.rs`, `7` passed) + `1` `compile_fail` doctest
- `cargo check --workspace --all-targets --all-features` — exit `0`
- `cargo doc --workspace --no-deps --offline` — exit `0`
- `cargo test -p taiz-domain --offline` — exit `0` (`7` contract tests + `1` doctest passed)
- `cargo test -p taiz --offline` — exit `0` (`20` passed, `0` failed, `0` ignored)

### Dependency review
Zero new dependencies added. `cargo tree -p taiz -e normal --offline` shows only `arc-swap v1.9.5` (with `rustversion v1.0.23` proc-macro) and `taiz-domain v0.1.1`; `cargo tree -p taiz-domain -e normal --offline` shows zero external dependencies.

### Architecture boundary
Confirmed: no Pingora, Tokio, Hyper, concrete engine types, locks, channels, or async runtime traits leak into `taiz::engine` public signatures, and `taiz-domain` remains completely independent of `taiz` and `taiz::engine`.

### Limitations and decision proposals
- Concrete Pingora adapter implementation belongs to `WP-005`; HTTP pipeline hooks belong to `WP-006`; listener/draining/hot-reload execution belong to later packages.
- Decision proposals: None.

### Status
`Accepted` (approved by project owner on 2026-12-18 before starting WP-005).
