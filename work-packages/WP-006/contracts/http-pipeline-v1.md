# HTTP Pipeline Contract v1 (WP-006)

**Status:** Implemented in `taiz::pipeline` and wired into `taiz::engine::pingora` (`ADR-005` Accepted) — awaiting WP-006 review.

## 1. Purpose

Define the product-owned boundary between an HTTP/1.1 request's lifecycle and the concrete proxy engine adapter (`PingoraEngine`). No Pingora, Tokio, or Hyper types appear in `taiz::pipeline`.

## 2. Pingora 0.9.1 hook mapping (`ProxyHttp`)

Verified against `pingora-proxy 0.9.1` (`features = ["proxy"]`):

| Product pipeline stage | Pingora `ProxyHttp` callback | Behavior implemented |
|---|---|---|
| Request admission & single lease capture | `new_ctx` | Acquires exactly one WP-003 `RuntimeHandle` from `RuntimeStore` and constructs an isolated `RequestContext`. |
| Admission validation & description | `early_request_filter` | Validates HTTP method and request URI scheme (`http` or origin-form); extracts bounded `RequestDescription` (`HeaderMetadata`, `BodyStreamState`, `RuntimeGeneration`). |
| Upstream planning | `request_filter` | Calls `RequestDispatcher::plan(&RequestDescription, &RuntimeHandle)`, validates `DispatchPlan` (`Scheme::Http`, IP literal), stores plan in `RequestContext`. |
| Upstream peer construction | `upstream_peer` | Converts validated `DispatchPlan` endpoint to private `HttpPeer` (`tls = false`). |
| Upstream request headers | `upstream_request_filter` | Preserves downstream `Host` when `preserve_host == true`, or rewrites `Host` to endpoint `host:port` when `false`. Hop-by-hop request headers are stripped by Pingora's `sanitize_h1_upstream_request`. |
| Request body streaming | *(Pingora streaming pipe)* | Streamed incrementally without full-body buffering (`request_body_filter` unused; zero-copy pass-through). |
| Upstream response headers | `upstream_response_filter` | Records upstream status on `RequestContext` and strips upstream hop-by-hop headers (`Connection`, `Keep-Alive`, `Proxy-Connection`, `Proxy-Authenticate`, `Proxy-Authorization`, `TE`, `Trailer`, non-101 `Upgrade`, and `Connection`-nominated headers) once before downstream formatting. |
| Response body streaming | *(Pingora streaming pipe)* | Streamed incrementally without full-body buffering. |
| Connection/proxy failure | `fail_to_connect`, `error_while_proxy`, `fail_to_proxy` | Classifies into `PipelineErrorCode`, explicitly sets `e.set_retry(false)` (`ServerConf.max_retries = 1` enforces 0 implicit retries), and writes generic status (`400`/`500`/`502`) with empty body (zero internal addresses or secrets). |
| Safe diagnostics & finalization | `request_summary`, `logging`, `Drop` | Emits bounded summary (`METHOD path gen=N`, no query/headers) and notifies `PipelineObserver` once with `RequestOutcome` (`Completed`, `EarlyResponse`, `Failed`, or `DownstreamCancelled`). |
| Unimplemented hooks (deferred) | `request_cache_filter`, `cache_*`, `upstream_response_body_filter`, `response_filter`, `response_body_filter` | Intentionally left at Pingora no-op defaults (caching, retries, routing, LB, TLS are out of scope). |

## 3. Request-scoped invariants

- One `RequestContext` per downstream request.
- One immutable WP-003 `RuntimeHandle` captured once in `new_ctx` and retained for the full request lifetime.
- `RequestContext::drop` guarantees observer finalization (`DownstreamCancelled` or `Failed`) if a session aborts prior to `logging`.

## 4. Engine-neutral request description & dispatch seam

- `RequestDescription` (`crates/taiz/src/pipeline/request.rs`): `HttpMethod`, optional `authority` (max 255 bytes, no `@` userinfo), verbatim `path_and_query` (`path()` / `query()`), bounded `HeaderMetadata` (counts and boolean flags only; never stores `Authorization` or `Cookie` values), `BodyStreamState`, `RuntimeGeneration`.
- `DispatchPlan` & `RequestDispatcher` (`crates/taiz/src/pipeline/dispatch.rs`): engine-neutral planning interface consumed by adapters and intended for implementation by WP-007 (Routing & Upstream Registry). Fixed upstream dispatchers are strictly test-only.

## 5. Error & body semantics

- `PipelineError` / `PipelineErrorCode` (`crates/taiz/src/pipeline/error.rs`): `MalformedRequest` (`400`), `UnsupportedRequest` (`400`), `NoDispatchPlan` (`502`), `UnsupportedUpstream` (`502`), `UpstreamConnectFailed` (`502`), `UpstreamProtocolFailed` (`502`), `DownstreamDisconnected` (`None`), `InternalAdapterFailure` (`500`).
- Request and response bodies stream incrementally through Pingora without whole-body aggregation.
