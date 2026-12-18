# WP-006 Handoff

## Prerequisite evidence
- Repository commit: `5675562` (`main`, with local accepted WP-002..WP-005 updates)
- Branch / working tree: `main` (uncommitted working tree containing WP-004, WP-005, and WP-006)
- WP-002 contract commit/version: `5675562` + addendum 2026-12-17 / `domain-v1`, `error-model-v1`
- WP-003 contract and implementation commit/version: `d25eddf` + addendum 2026-12-17 / `runtime-lifecycle-v1`
- WP-004 contract and implementation commit/version: accepted 2026-12-18 / `proxy-engine-v1`, `capabilities-v1`
- WP-005 accepted commit/version: accepted 2026-12-18 / `pingora-adapter-v1` (`pingora =0.9.1`, `features = ["proxy"]`)
- WP-005 CI run/reference: verified locally on `Pop!_OS 24.04 LTS`; remote GitHub Actions pending push

## Pingora behavior verified
- Exact Pingora version: `0.9.1` (`pingora`, `pingora-core`, `pingora-proxy` all `0.9.1`)
- Enabled features: `["proxy"]` (no TLS provider, no cache feature)
- ProxyHttp callback signatures/source links: verified in local rustdoc `target/doc/src/pingora_proxy/{lib,proxy_trait,proxy_h1,proxy_common}.rs.html`
- Actual callback order: `new_ctx` -> `early_request_filter` -> downstream module filters -> `request_filter` -> `proxy_upstream_filter` -> `upstream_peer` -> `upstream_request_filter` -> streaming request body -> `upstream_response_filter` -> `response_filter` -> streaming response body -> (`fail_to_connect` / `error_while_proxy` / `fail_to_proxy` on error) -> `logging`
- Request-body behavior: streamed incrementally through Pingora HTTP/1.1 pipe without buffering whole bodies; verified via duplex chunk-1-before-chunk-2 test and 2 MiB body echo.
- Response-body behavior: streamed incrementally through Pingora HTTP/1.1 pipe; `HEAD` and `204` emit empty body; `upstream_body_bytes_sent` and `upstream_body_bytes_received` read in `logging`.
- Header/framing behavior: Pingora `sanitize_h1_upstream_request` strips request hop-by-hop headers; `upstream_response_filter` strips upstream response hop-by-hop headers (`connection`, `keep-alive`, `proxy-connection`, `proxy-authenticate`, `proxy-authorization`, `te`, `trailer`, non-101 `upgrade`, and `connection`-nominated headers) once before downstream formatting. Conflicting `CL`+`TE` and malformed lines handled safely without panic.
- Cancellation/disconnect behavior: downstream disconnect mid-stream is observed via `logging` or `RequestContext::drop` as `DownstreamCancelled` / `DownstreamDisconnected`.
- Retry safety: `ServerConf.max_retries = 1` (single upstream attempt, zero implicit retries) and `e.set_retry(false)` in `error_while_proxy` / `fail_to_connect` (avoiding Pingora's `"Retry is not decided"` panic).
- Shutdown semantics reused from WP-005: `PingoraEngine::request_shutdown` + `Drop` cleanup (`connections_drained() == false`).

## Implementation
- Files added/changed:
  - Added: `crates/taiz/src/pipeline/{mod,context,dispatch,error,request}.rs`, `crates/taiz/tests/http_pipeline.rs`, `decisions/proposals/ADR-005-proposal-http-pipeline-dispatch-seam.md`, `work-packages/WP-006/*`
  - Updated: `crates/taiz/src/lib.rs`, `crates/taiz/src/engine/pingora/mod.rs`, `DECISIONS.md`, `IMPLEMENTATION_STATUS.md`, `integration/REGRESSION_STATUS.md`, `work-packages/WP-005/{STATUS,HANDOFF}.md`
  - Unchanged: `crates/taiz-domain/**`, `crates/taiz/src/runtime.rs`, `crates/taiz/Cargo.toml`, `Cargo.toml`, `Cargo.lock` (zero new dependencies)
- Request context type: `taiz::pipeline::RequestContext`
- Runtime lease capture point: `PipelineProxy::new_ctx` via `RuntimeStore::acquire()`
- Dispatch seam and owner: `taiz::pipeline::{RequestDispatcher, DispatchPlan, RequestDescription}` (approved via `ADR-005`; consumed by `PingoraEngine::with_pipeline`; ready for implementation by WP-007)
- Fixed upstream fixture location (must be test-only): `crates/taiz/tests/http_pipeline.rs` (`RecordingDispatcher` / `GenerationAwareDispatcher`) and WP-005 `PingoraEngine::new` smoke path
- Error mapping: `PipelineError` / `PipelineErrorCode` -> safe client HTTP statuses (`400`, `500`, `502`, or `None` on downstream disconnect) with empty error bodies (zero leaked internal ports/secrets)
- Body streaming/backpressure approach: direct Pingora HTTP/1.1 streaming without whole-body buffering

## Verification evidence
Toolchain & OS: `Pop!_OS 24.04 LTS` (`x86_64`, Linux `7.1.5-76070105-generic`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

- Focused test command: `cargo test -p taiz --test http_pipeline --offline` — exit `0` (`6` passed, `0` failed, `0` ignored: `contract_and_boundary_invariants_hold`, `runtime_lease_stays_pinned_for_inflight_request_across_generation_publish`, `http11_request_and_response_forwarding_semantics`, `streaming_request_and_response_do_not_buffer_full_bodies`, `errors_cancellation_and_redaction_are_safe`, `concurrent_requests_complete_out_of_order_without_crosstalk`)
- `cargo fmt --all -- --check` — exit `0`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
- `cargo test --workspace --all-features --offline` — exit `0` (`41` passed, `0` failed, `0` ignored)
- `cargo check --workspace --all-targets --all-features --offline` — exit `0`
- `cargo doc --workspace --no-deps --offline` — exit `0`
- Linux CI run/reference: pending remote push to GitHub
- Public API leakage check: verified in `contract_and_boundary_invariants_hold` (`src/pipeline/**` contains zero `pingora`/`tokio`/`hyper` references; `crates/taiz-domain` untouched)

## Capability and limitation statement
- HTTP/1.1 downstream: Supported (tested end-to-end)
- HTTP/1.1 upstream: Supported for `http://` IPv4/IPv6 literals (tested end-to-end)
- Request streaming: Supported incrementally without full-body buffering
- Response streaming: Supported incrementally without full-body buffering
- TLS: Unsupported (deferred to WP-010; no TLS provider enabled)
- HTTP/2 / WebSocket / gRPC / HTTP/3: Unsupported
- Retries/cache/routing/LB: Explicitly omitted/disabled (`max_retries = 1`, zero implicit retries, no cache, no routing/LB)

## Known limitations / risks
- DNS hostnames and `https://` upstream endpoints are rejected as `UnsupportedUpstream` until WP-007 / WP-010.
- `PingoraConfig` binds a single configured socket address per engine instance; dynamic listener reconfiguration belongs to later packages.
- Remote GitHub Actions CI run has not been triggered yet because the working tree has not been pushed.

## Handoff decision
- [x] Ready for WP-007 (Routing & Upstream Registry) — accepted on 2026-12-18.
- [ ] Blocked — explain exact missing prerequisite or defect
- [x] Accepted by authorized reviewer (project owner approved proceeding to WP-007 on 2026-12-18).
