# ADR-005 Proposal — Engine-neutral HTTP pipeline and dispatch seam (`taiz::pipeline`)

- **Status:** Accepted (approved by project owner on 2026-12-18)
- **Work package:** WP-006 — HTTP Proxy Pipeline

## Problem & current contract

WP-002 (`taiz-domain`), WP-003 (`taiz::runtime`), WP-004 (`taiz::engine`), and WP-005 (`taiz::engine::pingora`) establish domain models, atomic snapshot leases (`RuntimeHandle`), engine lifecycle (`ProxyEngine`), and the private Pingora adapter (`PingoraEngine`). None of them defines a product-owned request context or upstream-planning boundary through which WP-006 can request an upstream plan for an incoming HTTP request and hand it off to WP-007 (Routing & Upstream Registry) without exposing Pingora types (`Session`, `HttpPeer`, `ProxyHttp`, `pingora::Error`).

## Proposed change

Introduce a minimal, engine-neutral `taiz::pipeline` module inside the existing `taiz` crate containing:
- `RequestDescription`: bounded, engine-neutral view of the request (`HttpMethod`, optional authority, verbatim path+query, `HeaderMetadata` without cloning all headers or secrets, `BodyStreamState`, `RuntimeGeneration`).
- `RequestContext`: per-request isolated context holding exactly one WP-003 `RuntimeHandle` captured at request admission, optional `DispatchPlan`, byte counters, and terminal `RequestOutcome`.
- `DispatchPlan`: product-owned plan holding `UpstreamEndpoint` (from `taiz-domain`), `preserve_host: bool`, and optional domain IDs (`RouteId`, `UpstreamGroupId`, `BackendId`).
- `RequestDispatcher` trait (`Send + Sync`): `plan(&self, &RequestDescription, &RuntimeHandle) -> Result<DispatchPlan, PipelineError>`.
- `PipelineObserver` trait (`Send + Sync`): optional bounded diagnostics observer receiving `RequestGeneration` and `RequestOutcome` (never bodies, credentials, or sensitive headers).
- `PipelineError` & `PipelineErrorCode`: typed product error taxonomy for request admission, dispatch, transport/scheme validation, upstream failures, downstream disconnect, and internal adapter failures.

Attach `RuntimeStore` + `Arc<dyn RequestDispatcher>` (+ optional `Arc<dyn PipelineObserver>`) to `PingoraEngine` via `PingoraEngine::with_pipeline(...)` without changing `ProxyEngine` signatures or exposing any Pingora types. Fixed loopback dispatchers remain strictly inside tests.

## Alternatives considered

1. **Private-only pipeline types inside `engine::pingora`**: Rejected because WP-007 (Routing & Upstream Registry) must implement the dispatch seam independently of Pingora types.
2. **Creating a new `taiz-pipeline` crate**: Rejected per `AGENTS.md` ("Do not create speculative crates") since `taiz` already owns `runtime` and `engine`.
3. **Async `RequestDispatcher` trait**: Rejected to avoid `async-trait` or boxed-future overhead on the hot path; `RuntimeHandle` lookup and WP-007 in-memory route matching are synchronous CPU operations.

## Compatibility, ownership & dependency impact

- Zero changes to `crates/taiz-domain/**`, `crates/taiz/src/runtime.rs`, or `ProxyEngine` trait signatures.
- `PingoraEngine::new(config)` remains intact for WP-005 smoke compatibility.
- Zero new Cargo dependencies added; Pingora version (`=0.9.1`) and `features = ["proxy"]` remain unchanged.

## Tests & rollback plan

- Verified by `crates/taiz/tests/http_pipeline.rs` covering request isolation, single-lease capture across live generation updates, request/response streaming without whole-body buffering, hop-by-hop header handling, framing/HEAD/no-body semantics, error/disconnect cleanup, and public API boundary checks.
- Rollback: removing `pub mod pipeline;` and `PingoraEngine::with_pipeline` reverts cleanly to WP-005 without affecting WP-002..WP-005 contracts.
