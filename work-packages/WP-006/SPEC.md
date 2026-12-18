# WP-006 Specification — HTTP Proxy Pipeline

## 1. Objective

Implement Taiz's first usable HTTP proxy request/response pipeline on top of the accepted WP-005 Pingora adapter. The pipeline must process a request, acquire one consistent runtime-generation lease, obtain an upstream plan through a product-owned seam, forward request metadata/body, relay the upstream response/body, finalize request state, and report bounded outcomes. The first production capability target is HTTP/1.1 cleartext only, consistent with WP-005's verified capability matrix.

## 2. Entry gate

Required before implementation:
- WP-001 through WP-005 are implemented and formally Accepted in the checked-out repository.
- WP-005's exact Pingora release, enabled Cargo features, TLS choice (none for this phase unless explicitly approved), server ownership, service construction, and shutdown semantics are recorded.
- The implementer has inspected the exact accepted WP-002/003/004/005 source and test contracts. Do not rely on this ZIP or chat history to infer signatures.
- Working tree state and current branch are recorded; preserve existing user changes.

If any prerequisite is not Accepted or the real API differs from the contract, set this WP to `Blocked`, record exact evidence, and stop at a Decision Proposal where required. Do not silently reimplement WP-005.

## 3. Product outcome

At completion, Taiz can run a real HTTP/1.1 reverse-proxy path through Pingora with a product-owned request context and a replaceable upstream-planning boundary. The path must be proven by local end-to-end tests using loopback/ephemeral listeners and a local fixture upstream. The production route resolver is intentionally supplied by WP-007 later; WP-006 tests may use a fixed test-only dispatcher.

## 4. Architectural invariants

1. **Pingora isolation:** `Session`, `HttpPeer`, `ProxyHttp`, Pingora errors, and Pingora server/service types remain private to the WP-005 adapter implementation. No such type may appear in public Taiz/domain APIs, public function signatures, public fields, or product-owned contracts.
2. **One runtime owner:** WP-003 remains the sole publisher of runtime generations. Every request uses one immutable runtime lease/snapshot for its full lifetime; it must not mix route/policy data from different generations.
3. **No duplicate routing:** WP-006 does not implement route matching, route precedence, backend registry, DNS resolution, load balancing, health selection, or endpoint discovery. Those belong to WP-007/WP-008/WP-009.
4. **Explicit dispatch seam:** define/use the smallest engine-neutral request-planning interface required to pass a validated request description and runtime lease to a resolver. Prefer an existing accepted contract if one exists. If a new shared/public contract is necessary, submit a Decision Proposal before changing WP-002/003/004 or exposing a new stable API. A fixed upstream is permitted only in test fixtures.
5. **Streaming:** request and response bodies are forwarded incrementally. Do not buffer complete bodies by default, impose unbounded buffering, or clone bodies unnecessarily. Any bounded buffering must have explicit limits and tests.
6. **Request isolation:** per-request state is created independently; no mutable request context is shared across concurrent requests unless the type and synchronization contract explicitly permit it.
7. **Failure safety:** errors terminate or respond according to a documented mapping; no panic-based control flow, false success, silent body truncation, or unsafe retry assumptions.
8. **No implicit retries:** WP-006 does not introduce retry policy. Do not retry non-idempotent requests or replay bodies. Retry/failover policy belongs to WP-009 and must later use explicit replay-safety/budget contracts.
9. **No TLS decision creep:** do not add a TLS provider or TLS management here. The selected WP-005 capability matrix remains authoritative. TLS listener/upstream TLS configuration belongs to WP-010.
10. **Bounded observability:** record safe status/error/latency/generation metadata using existing logging/tracing conventions if present. Do not log credentials, authorization/cookie headers, full bodies, private keys, or unbounded user-controlled values. Full OpenTelemetry integration belongs to WP-012.
11. **No AI, UI, Marketplace, WASM, eBPF, Kubernetes, HTTP/3, TCP, or UDP implementation.**
12. Preserve workspace `unsafe_code = "forbid"` and existing dependency/license policy.

## 5. Pipeline behavior in scope

Implement only stages that can be supported by accepted contracts and exact Pingora hooks:

1. Receive HTTP/1.1 request through WP-005 service.
2. Create per-request context and capture the current WP-003 runtime lease exactly once.
3. Extract a bounded, engine-neutral request description (method, authority/host as available, path/query representation, headers metadata needed for dispatch, body presence/stream state). Preserve protocol semantics; do not normalize away information required for correct forwarding.
4. Apply only mandatory, already-defined validation/error gates. Do not invent authentication, authorization, rate limiting, WAF, or security policy; those are separate domains.
5. Ask the injected product-owned dispatch/planning seam for an upstream plan using the same runtime lease. In WP-006 tests, provide a fixed loopback plan through a test-only implementation.
6. Convert the plan into Pingora's private peer/configuration representation inside the adapter boundary. Reject unsupported schemes/transport options explicitly.
7. Forward request headers and body safely. Preserve correct framing, hop-by-hop header handling, Host behavior, connection semantics, and HTTP/1.1 upgrade behavior only to the extent explicitly supported and tested by the selected Pingora release. Do not hand-roll framing if Pingora owns it.
8. Relay upstream status, headers, and body to downstream, preserving streaming and backpressure behavior.
9. Finalize per-request outcome and emit bounded diagnostics.

The implementer must verify the exact order and semantics of callbacks in the pinned Pingora release. The `ProxyHttp` trait has multiple hooks with distinct timing (for example request filtering, upstream request filtering, upstream response filtering, response filtering, and body filters); do not infer their ordering or caching semantics from method names alone.

## 6. Out of scope / explicit deferrals

- Production route matching and route precedence (WP-007).
- Backend/upstream registry, DNS resolution, service discovery (WP-007 / later provider work).
- Load-balancing algorithms and backend selection (WP-008).
- Active/passive health checks, retries, circuit breakers, failover, timeouts policy, retry budgets (WP-009).
- TLS termination/passthrough, certificates, mTLS, trust stores, TLS provider selection (WP-010).
- Response cache and cache policy/storage/admission/eviction (later cache work package; do not enable Pingora cache in this WP).
- AuthN/AuthZ, rate limits, WAF, request transformation policies, traffic splitting/mirroring (later domains/packages).
- HTTP/2, WebSocket, gRPC, HTTP/3, TCP, UDP unless WP-005 already proved and explicitly accepted a capability; this WP's baseline acceptance remains HTTP/1.1.
- OpenTelemetry exporters/metrics backend integration (WP-012).
- Runtime config parser/hot reload (WP-011).

## 7. Request and response correctness

The implementation and tests must explicitly address:
- Method, request target, authority/Host, query string, and header preservation.
- Hop-by-hop headers and connection-specific semantics.
- Content-Length and Transfer-Encoding correctness; reject or safely handle ambiguous/conflicting framing according to the pinned HTTP/Pingora behavior.
- Empty body, fixed-length body, and chunked request/response streaming.
- Large bodies without full in-memory aggregation.
- Upstream status and end-to-end headers.
- HEAD response semantics, no-body statuses, and downstream disconnect/cancellation behavior.
- Upstream connect failure and mid-stream failure mapping.
- Malformed request/header handling at the parser boundary.
- Header/body size limits only if configured by an accepted contract or explicit safe default; document exact limits and rationale rather than inventing hidden limits.
- Request context cleanup on success, early response, error, and cancellation.

Do not claim WebSocket/gRPC support from a basic HTTP smoke test.

## 8. Error model

Map failures to existing WP-002/WP-004 typed product errors where applicable. If the existing taxonomy cannot accurately express a required pipeline failure, propose a stable error-model extension instead of returning Pingora error values publicly. Distinguish at least:
- malformed/unsupported request;
- no dispatch plan / unsupported upstream scheme;
- upstream connection failure;
- upstream protocol/stream failure;
- downstream disconnect/cancellation;
- internal adapter failure.

Do not expose internal addresses, secrets, or raw upstream error text in client responses. Keep diagnostic source/context safe and bounded.

## 9. Dependency and Pingora constraints

- Use the exact Pingora version pinned by accepted WP-005; do not independently upgrade or mix crate versions.
- Do not add TLS provider features.
- Do not enable Pingora cache or unrelated features.
- Avoid new dependencies unless required; record exact crate/version/license/transitive review in `DEPENDENCY_REGISTRY.md`.
- Do not introduce a second Tokio runtime, new unbounded channels, or a new crate without documented justification and approval.

## 10. Acceptance outcome

The package is Accepted only when all tests in `TESTS.md` and workspace gates pass, the request pipeline contract is documented, no Pingora types leak through public APIs, all non-goals remain deferred, Linux CI passes, and the handoff records exact commands/results and known limitations.
