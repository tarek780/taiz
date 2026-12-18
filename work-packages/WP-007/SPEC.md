# WP-007 Specification — Routing & Upstream Registry

## 1. Objective
Provide a deterministic, engine-neutral routing and upstream-resolution subsystem that:
1. receives a normalized request-routing input from WP-006;
2. matches it against the immutable domain snapshot captured for that request;
3. returns either a typed no-route result or a route decision;
4. resolves the selected route's `UpstreamGroupId` to an immutable, ordered set of backend candidates;
5. exposes that candidate set to WP-008 without selecting a backend.

The subsystem must be safe for concurrent requests and must not observe a mixture of runtime generations within one request.

## 2. Required context and prerequisites
Verify the actual repository and exact accepted contracts before implementation:
- WP-001 Project Foundation is Accepted.
- WP-002 Domain Models & Contracts is Accepted; use the actual `domain-v1` and `error-model-v1` APIs.
- WP-003 Runtime Lifecycle is Accepted; consume its request-held runtime snapshot/handle.
- WP-004 Proxy Engine Abstraction is Accepted.
- WP-005 Pingora Integration Adapter is Accepted.
- WP-006 HTTP Proxy Pipeline is Accepted or has a reviewed integration contract that WP-007 can implement against.

If a prerequisite is not actually accepted in the repository, do not fabricate its API or mark this package Accepted. Record the blocker and request the missing contract or acceptance evidence. This package can be prepared independently, but implementation integration is gated.

## 3. Scope

### 3.1 Request routing input
Define or reuse a product-owned, engine-neutral routing input containing only fields required by the domain contract, typically:
- normalized authority/host (including optional port handling according to the contract);
- request path in the representation agreed with WP-002/WP-006;
- HTTP method;
- the captured runtime generation/snapshot reference.

Do not pass Pingora `Session`, Hyper `Request`, or other engine types into the routing core. WP-006 owns conversion from its HTTP request representation into this input.

Do not invent header-, cookie-, query-, geo-, or TLS-based match conditions; those belong to later traffic-policy work unless already part of an accepted contract.

### 3.2 Route matching
- Match only routes present in the request's captured immutable `DomainSnapshot`.
- Apply the exact precedence rules defined by WP-002 `domain-v1`:
  1. specific host before any-host;
  2. longer path prefix before shorter;
  3. explicit method restriction before method-agnostic.
- Never use insertion order, hash-map iteration order, or backend order as a hidden tie-breaker.
- Ambiguous equal-precedence conflicts must be rejected by the domain validation contract. Runtime matching must still be deterministic if it encounters invalid/unvalidated data: return a typed invalid-snapshot/ambiguous-route error rather than choosing arbitrarily.
- Preserve the matched `RouteId` and `UpstreamGroupId` in the route decision.
- No match is a normal typed outcome (for example `NoRoute`), not an internal panic.

### 3.3 Path-prefix semantics
Use the semantics explicitly defined by the accepted WP-002 contract. If `domain-v1` does not define segment-boundary behavior, case handling, percent-encoding treatment, or normalization, do not guess:
1. document the ambiguity;
2. submit a Decision Proposal to clarify the domain contract;
3. update WP-002 contract and compatibility tests through the project's normal review process;
4. only then implement the agreed behavior.

In particular, do not silently decide whether `/api` matches `/apix`, or normalize paths differently from WP-006.

### 3.4 Upstream registry and resolution
- Resolve a route's `UpstreamGroupId` against the same captured `DomainSnapshot`.
- Return an immutable backend candidate collection with stable, documented ordering.
- Preserve each `BackendId` and its configured endpoint/metadata required by WP-008.
- Missing referenced groups/backends must surface as typed domain/runtime consistency errors; never silently substitute another group.
- Do not perform backend selection, weighting, hashing, retries, health filtering, circuit-breaker checks, or connection establishment.
- Distinct BackendIds may point to the same endpoint if allowed by WP-002; do not deduplicate by endpoint.
- Empty groups or invalid backend definitions must follow WP-002 validation rules and produce typed errors if encountered.

### 3.5 Runtime generation consistency
- Route match and upstream-group resolution must use one request-pinned runtime snapshot.
- Never fetch the current global runtime snapshot again halfway through a request.
- A runtime publication during request processing must not change the route or candidate group observed by that request.
- New requests may use the newly published generation through WP-003.
- Return or retain the generation in diagnostic/result metadata where the accepted contracts require it; avoid redundant mutable global state.

### 3.6 Integration with WP-006 and WP-008
- WP-006 calls the routing interface and passes the resulting upstream candidate set to WP-008.
- WP-007 does not know Pingora types and does not create an HTTP connection.
- WP-008 owns selection from the candidate set.
- The seam between WP-007 and WP-008 must be typed, minimal, and independent of Pingora.
- The seam with WP-006 must not force WP-006 to know internal route-index implementation details.

## 4. Determinism and performance
- Matching results must be deterministic for the same snapshot and routing input.
- Avoid per-request cloning of the complete domain snapshot or full route/backend collections.
- Prefer borrowing or cheap immutable handles where compatible with WP-003 lifetime rules.
- Do not add a trie/radix tree/prefix index preemptively. Start with the simplest correct implementation, benchmark representative route counts, then propose an index if justified.
- If an index is built, it must be immutable and tied to a specific runtime generation; no stale cross-generation index reuse.
- Do not add caches that can return decisions from a different runtime generation.
- Keep lock contention out of the read path where possible; align with WP-003's immutable snapshot model.

## 5. Error model
Use stable product-owned error codes/types consistent with WP-002 `error-model-v1`. Expected categories include:
- no route matched (if represented as an error rather than an outcome);
- invalid routing input;
- ambiguous/invalid snapshot encountered at runtime;
- missing upstream group;
- invalid/empty upstream candidate set;
- internal registry inconsistency.

Do not expose Pingora errors or dependency-specific error types from public domain-facing APIs. Preserve source errors internally where appropriate.

## 6. Non-goals
- Load-balancing algorithms or backend selection (WP-008).
- Health checks, health state, circuit breakers, retries, failover, timeouts (WP-009).
- DNS lookup, DNS cache, refresh policy, endpoint discovery (separate reviewed scope; do not add implicitly).
- TLS, SNI-based routing, certificates, connection pools, sockets (WP-010).
- HTTP parsing, body streaming, header rewriting, response forwarding (WP-006).
- Header/cookie/query/geo/latency/traffic-splitting policies not already in accepted WP-002 contracts.
- Configuration parsing, hot reload, control-plane APIs.
- Pingora integration internals or engine lifecycle.
- UI, Marketplace, AI features, WASM.

## 7. Dependency policy
- Prefer existing workspace types and standard-library capabilities.
- No new runtime, async, router, URL, or indexing dependency by default.
- Any proposed dependency requires exact version, purpose, alternatives, license of the crate and relevant transitive dependencies, maintenance/security review, and a Decision Proposal.
- Do not add a dependency solely to avoid a small, well-tested matcher.

## 8. Deliverables
1. Product-owned route matching interface and implementation.
2. Upstream group resolver/registry interface and implementation.
3. Typed route decision and upstream candidate result contracts.
4. Unit and integration tests described in `TESTS.md`.
5. WP-006/WP-008 integration notes and examples.
6. Updated dependency/decision/status records, if applicable.
7. Handoff report with commands, results, known limitations, and changed files.

## 9. Acceptance criteria
- All prerequisites are verified against repository state.
- Route precedence exactly matches accepted WP-002 contract.
- Ambiguous route ties never resolve by accidental ordering.
- Path matching behavior is explicitly specified and tested.
- Group resolution uses the same request-pinned snapshot as route matching.
- Backend candidate order is stable and endpoint duplicates are preserved when BackendIds differ.
- No selection, health, DNS, connection, or TLS behavior leaks into WP-007.
- No Pingora/Hyper/Tokio-specific types leak into product-owned public contracts.
- Concurrent tests prove snapshot isolation across runtime publication.
- Formatting, lint, docs, unit, integration, and workspace gates pass.
- Architecture/API review and handoff are complete.
