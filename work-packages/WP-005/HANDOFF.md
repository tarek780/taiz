# WP-005 Handoff

## Prerequisite evidence

- Repository commit: `5675562` (`main`, with local accepted WP-002/003/004 batch updates)
- WP-002 accepted commit / contract version: `5675562` (addendum re-verified 2026-12-17) / `domain-v1` & `error-model-v1`
- WP-003 accepted commit / contract version: `d25eddf` (`5675562` + addendum 2026-12-17) / `runtime-lifecycle-v1`
- WP-004 accepted commit / contract version: working tree accepted 2026-12-18 / `proxy-engine-v1` & `capabilities-v1`

## Dependency decision

- Exact Pingora version: `0.9.1` (`pingora = "=0.9.1"`)
- Direct Pingora crates: `pingora` (`0.9.1`) only in `crates/taiz/Cargo.toml`
- Enabled Cargo features: `["proxy"]` (default features empty)
- TLS provider (or none): **None** (approved by project owner on 2026-12-18; plaintext HTTP/1.1 smoke path only)
- MSRV compatibility evidence: Compiles and passes `cargo clippy` / `cargo test` on `rustc 1.100.0` (edition `2024`, `rust-version = "1.100"`).
- License/transitive review location: `work-packages/WP-005/DEPENDENCY_REVIEW.md` and `DEPENDENCY_REGISTRY.md`
- Cargo.lock updated: yes

## Implementation

- Adapter module/package: `crates/taiz/src/engine/pingora/` (`taiz::engine::pingora`, re-exporting `PingoraConfig` and `PingoraEngine` from `taiz::engine`)
- Files changed:
  - Created: `crates/taiz/src/engine/pingora/mod.rs`, `crates/taiz/src/engine/pingora/config.rs`, `crates/taiz/tests/pingora_adapter.rs`, `work-packages/WP-005/*` (spec/review/status/handoff)
  - Updated: `Cargo.lock`, `crates/taiz/Cargo.toml`, `crates/taiz/src/engine/mod.rs`, `DEPENDENCY_REGISTRY.md`, `IMPLEMENTATION_STATUS.md`, `integration/REGRESSION_STATUS.md`, `work-packages/WP-004/{STATUS,HANDOFF}.md`
  - Unchanged: `crates/taiz-domain/**`, `crates/taiz/src/runtime.rs`, and `crates/taiz/src/engine/{capability,descriptor,error,lifecycle}.rs`
- Lifecycle owner/thread model:
  - Because `pingora::server::Server::run` blocks the calling thread for the lifetime of the server, `PingoraEngine::start` pre-binds a `std::net::TcpListener` synchronously (catching bind/port errors before returning), transfers the bound socket into `Pingora` via `ListenFds::add` inside a `ServiceWithDependents` wrapper (`SmokeServiceHost`), and runs `Server::run` inside a dedicated `"taiz-pingora-owner"` OS thread wrapped in `std::panic::catch_unwind`.
- Lifecycle mapping table:
  - `Created` -> `PingoraEngine::new(config)`: builds `EngineDescriptor` and `CapabilitySet`, no OS listener or Pingora `Server` spawned.
  - `prepare(RuntimeHandle)` -> extracts and validates the single WP-005 smoke target (`Scheme::Http` + IPv4/IPv6 literal host + loopback listener rule); failures set `EngineState::Failed` and return `EngineError::PreparationFailed`.
  - `start()` -> binds `TcpListener`, creates `Server::new_with_opt_and_conf`, bootstraps, spawns `"taiz-pingora-owner"`, and waits (bounded by `startup_timeout`) for BOTH `SmokeServiceHost` `start_service` readiness AND `Server::watch_execution_phase` reaching `ExecutionPhase::Running` before returning `Ok(())` and entering `EngineState::Running`.
  - `request_shutdown()` -> triggers `AdapterShutdownWatch` (`ShutdownSignal::GracefulTerminate`), waits (bounded by `shutdown_timeout`) on termination channel, joins `"taiz-pingora-owner"`, and returns `ShutdownReceipt::new(EngineState::Stopped, false, false)` (or `already_requested = true` on repeat calls).
  - `Drop` -> if still running, triggers shutdown and joins the owner thread so no threads or listening sockets leak.
- Readiness mapping: `Running` is reported only after listener bind succeeds, `SmokeServiceHost` starts the Pingora listening service, and Pingora `ExecutionPhase::Running` is observed.
- Shutdown mapping and limitations: Uses `ShutdownSignal::GracefulTerminate` with `grace_period_seconds: Some(0)` and `graceful_shutdown_timeout_seconds: Some(1)` and joins the server owner thread. `ShutdownReceipt::connections_drained()` is honestly reported as `false` because Pingora `Server::run` termination does not expose a per-connection drain count guarantee at the adapter API boundary.
- Product error mapping: All validation, bind, startup, thread panic, and shutdown errors are mapped to `EngineError::{InvalidDescriptor, InvalidLifecycleTransition, PreparationFailed, StartFailed, ShutdownFailed}` with no Pingora types or errors exposed.

## Capability matrix

| Capability | Support | Condition / Evidence | Test |
|---|---|---|---|
| `Http11` | `Supported` | Plaintext HTTP/1.1 loopback smoke proxy verified | `live_http11_smoke_proxy_and_clean_shutdown`, `live_http11_upstream_connection_failure_returns_502` |
| `Http2` | `Unsupported` | Deferred to later HTTP/2 & TLS evaluation | `contract_descriptor_capabilities_and_public_api_boundary` |
| `Http3` | `Unsupported` | Out of scope for WP-005 | `contract_descriptor_capabilities_and_public_api_boundary` |
| `TlsTermination` | `Unsupported` | No TLS provider feature enabled in WP-005 | `contract_descriptor_capabilities_and_public_api_boundary` |
| `TlsPassthrough` | `Unsupported` | Not implemented in WP-005 | `contract_descriptor_capabilities_and_public_api_boundary` |
| `TcpProxy` | `Unsupported` | Not implemented in WP-005 | `contract_descriptor_capabilities_and_public_api_boundary` |
| `UdpProxy` | `Unsupported` | Not implemented in WP-005 | `contract_descriptor_capabilities_and_public_api_boundary` |
| `GracefulShutdown` | `Unsupported` | Basic stop/join supported; full connection draining not guaranteed/tested | `contract_descriptor_capabilities_and_public_api_boundary` |
| `RuntimeSnapshotReplacement` | `Unsupported` | Hot snapshot swap in adapter deferred to WP-006+ | `contract_descriptor_capabilities_and_public_api_boundary` |
| `ListenerReconfiguration` | `Unsupported` | Dynamic listener rebinding not implemented | `contract_descriptor_capabilities_and_public_api_boundary` |

## Verification

Toolchain & OS: `Pop!_OS 24.04 LTS` (`x86_64`, Linux `7.1.5-76070105-generic`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

- `cargo fmt --all -- --check`: passed (exit `0`)
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: passed (exit `0`)
- `cargo test --workspace --all-features --offline`: passed (exit `0`, `35` passed, `0` failed, `0` ignored):
  - `taiz` unit tests (`4` passed, including `engine::pingora::tests::owner_thread_panic_propagates_to_shutdown_failure`)
  - `tests/pingora_adapter.rs` (`6` passed: `contract_descriptor_capabilities_and_public_api_boundary`, `runtime_integration_rejects_incompatible_snapshots_and_preserves_lkg`, `lifecycle_transitions_and_bind_failure_semantics`, `live_http11_smoke_proxy_and_clean_shutdown`, `live_http11_upstream_connection_failure_returns_502`, `dropping_running_engine_stops_listener_without_leak`)
  - `tests/engine_abstraction.rs` (`4` passed)
  - `tests/joint_integration.rs` (`5` passed)
  - `tests/runtime_lifecycle.rs` (`6` passed)
  - `tests/smoke.rs` (`2` passed)
  - `taiz-domain` contract tests (`7` passed) + `1` `compile_fail` doctest
- `cargo check --workspace --all-targets --all-features --offline`: passed (exit `0`)
- `cargo doc --workspace --no-deps --offline`: passed (exit `0`)
- `cargo tree -i pingora --offline`: verified `pingora v0.9.1` is depended upon only by `taiz`
- Linux CI run: not yet executed remotely (working tree not pushed to GitHub)

## Limitations and risks

- Known unsupported capabilities: HTTP/2, HTTP/3, TLS termination/passthrough, TCP/UDP proxy, graceful drain guarantees, runtime snapshot hot-swap inside the engine, and dynamic listener reconfiguration.
- Smoke proxy limitation: `SmokeProxy` forwards to a single pre-validated `http://` IP-literal upstream extracted at `prepare()` time; DNS hosts and `https://` upstreams are explicitly rejected in WP-005.
- Shutdown/drain limitations: `PingoraConfig::shutdown_timeout` bounds waiting on owner-thread exit; `connections_drained()` always returns `false`.
- Follow-up work required by WP-006: Replace `SmokeProxy` with the real HTTP request pipeline consuming `RuntimeHandle` per request, routing/upstream integration (WP-007), and TLS/connection policy (WP-010).

## Final status

Accepted (approved by project owner on 2026-12-18 before starting WP-006).
