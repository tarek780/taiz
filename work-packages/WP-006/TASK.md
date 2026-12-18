# WP-006 Implementation Task

## Objective
Implement Taiz's first real HTTP/1.1 request/response proxy pipeline using the accepted WP-005 Pingora adapter, with an engine-neutral per-request context and an injectable upstream-planning seam.

## Prerequisites
- [ ] WP-001 accepted.
- [ ] WP-002 accepted; domain/error contracts inspected.
- [ ] WP-003 accepted; runtime lease/generation semantics inspected.
- [ ] WP-004 accepted; engine and capability APIs inspected.
- [ ] WP-005 accepted; exact adapter APIs, Pingora version/features, lifecycle, and smoke tests inspected.
- [ ] Current checkout/branch and working-tree changes recorded and preserved.
- [ ] Exact Pingora hook order/semantics verified from the pinned version's docs/source.

If any prerequisite is false, mark `Blocked` with evidence. Do not infer from chat or this package.

## Scope checklist
- [ ] Document actual callback flow for the pinned Pingora version.
- [ ] Define/use a product-owned request context and request description.
- [ ] Acquire exactly one WP-003 runtime lease per request.
- [ ] Define/use the smallest dispatch/planning seam; test-only fixed upstream fixture only.
- [ ] Implement private Pingora callback wiring for request and response forwarding.
- [ ] Stream request/response bodies with bounded memory and correct cancellation/backpressure.
- [ ] Preserve HTTP/1.1 semantics and correctly handle hop-by-hop/framing headers.
- [ ] Map pipeline failures into stable product-owned errors.
- [ ] Add local loopback end-to-end tests and concurrency/failure tests.
- [ ] Verify public API boundary and dependency/license boundary.
- [ ] Update package status, handoff, dependency registry, and index/status only within owned scope.

## Non-goals
- No production routing, route matching, upstream registry, DNS, or LB.
- No retries, circuit breakers, health checks, failover, or retry budgets.
- No TLS provider/termination/cert management.
- No cache.
- No auth, rate limiting, WAF, or traffic policies.
- No HTTP/2/3, WebSocket, gRPC, TCP/UDP claims unless already accepted and separately tested; baseline remains HTTP/1.1.
- No OpenTelemetry integration, hot reload, WASM, eBPF, UI, Marketplace, Kubernetes, or AI.

## File ownership
Own only the existing HTTP pipeline/adapter integration modules, their tests and fixtures, and WP-006 documentation/status/handoff. Update `DEPENDENCY_REGISTRY.md` only if dependencies change. Update global indexes/status only according to repository governance and avoid unrelated edits. Do not rewrite WP-002 through WP-005 or reformat unrelated code.

## Implementation steps
1. Read all governance files and accepted WP-002..WP-005 artifacts.
2. Record prerequisite commit hashes and contract versions in `HANDOFF.md`.
3. Inspect the exact pinned Pingora `ProxyHttp` hooks, callback order, body streaming, header/framing behavior, disconnect behavior, and error semantics from the pinned release source/docs.
4. Draw a concise actual callback-to-product-pipeline mapping in `contracts/http-pipeline-v1.md` or implementation docs. Clearly mark unimplemented hooks.
5. Identify existing request context/dispatch/runtime interfaces. Reuse them if present. If a new public/shared contract is required, stop and submit a Decision Proposal before changing accepted contracts.
6. Implement the engine-neutral request context and runtime lease acquisition. Ensure one generation is retained through the request lifetime.
7. Implement a private dispatcher seam and test-only fixed upstream fixture. Do not add production routing.
8. Implement private Pingora callback glue for request planning, upstream peer conversion, request forwarding, response forwarding, and finalization.
9. Add streaming and framing tests incrementally; avoid whole-body buffering.
10. Add error mapping, cancellation cleanup, and bounded diagnostics.
11. Run package tests, all workspace quality gates, and Linux CI.
12. Review forbidden scope creep, public type leakage, capability claims, and memory/backpressure behavior.
13. Complete `STATUS.md` and `HANDOFF.md` with exact evidence and limitations.

## Acceptance criteria
- [ ] The accepted WP-005 adapter is reused; no parallel Pingora server/adapter is created.
- [ ] Every request holds one consistent WP-003 runtime lease for its lifetime.
- [ ] The dispatch seam is product-owned/engine-neutral; fixed upstream exists only in tests.
- [ ] Request and response bodies stream incrementally with bounded memory.
- [ ] HTTP/1.1 request/response semantics and framing are tested.
- [ ] Error/cancellation paths do not panic, falsely succeed, or silently truncate data.
- [ ] No implicit retry or cache behavior is introduced.
- [ ] No routing/LB/TLS/security/observability subsystem scope is implemented.
- [ ] No Pingora types leak through public Taiz APIs.
- [ ] Tests in `TESTS.md` pass.
- [ ] `cargo fmt --all -- --check` passes.
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes.
- [ ] `cargo test --workspace --all-features` passes.
- [ ] `cargo check --workspace --all-targets --all-features` passes.
- [ ] Linux CI passes.
- [ ] Status/handoff include exact evidence, capability boundaries, and known limitations.

## Deliverables
- HTTP pipeline implementation and private Pingora callback wiring.
- Product-owned request context/dispatch seam (or documented reuse of accepted contracts).
- Local fixture upstream and automated integration tests.
- Updated API/contract docs, status, handoff, and dependency record if applicable.
