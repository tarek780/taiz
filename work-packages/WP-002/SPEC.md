# WP-002 — Domain Models & Contracts

## Objective
Implement the first small, stable set of product-owned domain types and documented contracts required by the reverse-proxy MVP. They must be independent of Pingora and avoid speculative features.

## Context
The product is a Linux-first Rust reverse proxy/API gateway. Pingora is the planned initial data-plane engine behind an adapter. The first milestone is a simple HTTP reverse proxy. The product owns identifiers, route/upstream concepts, runtime generation identity, and domain validation. It does not yet own HTTP parser/session types, sockets/TLS implementation, runtime publication, load-balancing execution, health checks, retries, or config-file parsing.

## Prerequisites
WP-001 Project Foundation must be Accepted. Verify the actual workspace and toolchain before implementation. If WP-001 is not Accepted, this package may be reviewed but implementation must wait.

## Scope
1. Strongly typed IDs: RouteId, UpstreamGroupId, BackendId, ListenerId.
2. Immutable, comparable RuntimeGeneration.
3. Engine-independent host and port values supporting IPv4, IPv6, and DNS names. Validate syntax only; never resolve DNS in constructors.
4. Upstream endpoint with host, port, and only the minimum HTTP scheme distinction: http/https.
5. Route model: ID, optional host match, path prefix, optional method restrictions, target upstream group.
6. Upstream group model: ID and one or more backends; backend IDs unique within group.
7. Structured validation errors for invalid identifiers/hosts/ports/endpoints/routes, duplicate IDs, ambiguous rules, empty groups, and missing group references.
8. Contract documentation matching the implemented API.

## Route precedence contract
1. Specific host before host-agnostic.
2. Longer path prefix before shorter prefix.
3. Explicit method restriction before method-agnostic.
4. Equal-precedence conflicts are invalid; never depend on insertion order.

This package documents precedence; it does not implement a router.

## Explicit non-goals
- No Pingora dependency or Pingora types.
- No HTTP request/response/session abstraction.
- No route matching execution engine or DNS resolver.
- No load balancing, health checking, retries, circuit breaker, TLS manager, or PKI.
- No TOML/YAML/JSON parser.
- No cache, WASM, eBPF, HTTP/3, TCP, or UDP.
- No automatic serde/UUID/URL dependency.
- No generic plugin or type-erasure framework.

## File ownership
May modify the domain crate established by WP-001 (or create one narrowly scoped crate if justified), its tests, `contracts/domain-v1.md`, `contracts/error-model-v1.md`, `contracts/README.md`, and dependency registry entries.
Must not implement engine adapter, runtime lifecycle, routing execution, load-balancer selection, or unrelated packages.

## API constraints
- Public types must not expose Pingora, Tokio, Hyper, socket-runtime, or OS-specific session types.
- Use typed newtypes rather than interchangeable raw strings.
- Constructors must be fallible where invariants exist.
- Keep fields private when direct construction could violate invariants.
- Document host normalization, trailing-dot behavior, path-prefix semantics, case sensitivity, and duplicate endpoint policy.
- No async traits, network I/O, or DNS resolution.
- Avoid unnecessary allocations/cloning in hot-path-facing types.

## Implementation steps
1. Verify WP-001 acceptance and inspect the real workspace.
2. Prefer one domain crate unless an independent boundary is demonstrated.
3. Finalize contract docs alongside the API.
4. Implement typed IDs and generation identity.
5. Implement validated host, port, endpoint, backend, and upstream-group types.
6. Implement route types and aggregate validation.
7. Add tests for valid, invalid, boundary, and ambiguous cases.
8. Review public API for engine/runtime coupling.
9. Record dependency/license evidence for any dependency.
10. Update status and handoff with actual test evidence.

## Dependency policy
Do not add serde, uuid, url, idna, or property-testing crates by default. If a dependency is genuinely necessary, inspect the exact package/version/license/transitives and maintenance/security posture, record it in `DEPENDENCY_REGISTRY.md`, and justify why the standard library is insufficient.

## Compatibility
The initial contract is `domain-v1`. The Rust API and contract docs must agree before acceptance. Once consumed by another accepted package, incompatible changes require a documented proposal and coordinated dependent updates. Do not claim a release-level semver policy yet.

## Deliverables
- Compilable engine-independent domain API.
- Typed IDs and generation identity.
- Validated route/upstream models.
- Structured domain validation errors.
- `contracts/domain-v1.md`, `contracts/error-model-v1.md`, `contracts/README.md`.
- Unit tests, dependency evidence if applicable, updated project status, and completed HANDOFF.

## Acceptance criteria
- WP-001 is Accepted.
- Domain crate compiles without Pingora.
- No public API exposes Pingora, Tokio, Hyper, or transport session types.
- IDs are strongly typed.
- IPv4, IPv6, DNS names, and valid ports are represented correctly.
- Invalid ports/hosts, empty groups, duplicate IDs, invalid routes, missing references, and ambiguous rules are rejected with inspectable errors.
- Route precedence is documented and deterministic.
- Constructors perform no DNS lookup or network I/O.
- No unnecessary dependency is introduced.
- Tests and docs match the API; all workspace checks pass.
