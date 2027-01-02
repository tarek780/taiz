# WP-016 — HTTP/3 Architecture, QUIC Provider Audit, and ADR

**Phase:** 02 — HTTP/3 and QUIC  
**Depends on:** WP-010 (transport/network foundations), WP-011 (configuration), WP-012 (observability), WP-013 (integration baseline), WP-014 and WP-015 (cache foundation and advanced cache)  
**Precedes:** WP-017  
**Primary outcome:** A reviewed, evidence-based HTTP/3 architecture and provider decision. This work package must not claim production HTTP/3 support merely because a library dependency or interface exists.

## 1. Objective

Establish how Taiz will support HTTP/3 without coupling the whole product to one QUIC implementation and without waiting indefinitely for Pingora-native HTTP/3 support.

The design must preserve the existing Pingora-based HTTP/1.1 and HTTP/2 data plane. HTTP/3 should enter through a carefully bounded adapter/transport integration, then feed the same protocol-neutral request processing pipeline wherever technically possible.

WP-016 is primarily an audit, architecture, and decision package. It may include a minimal technical spike to validate the provider, but it must not turn into a broad production implementation. Production integration belongs to WP-017.

## 2. Mandatory repository audit

Before designing or coding:

1. Inspect the workspace layout, crate boundaries, public APIs, feature flags, and current Pingora integration.
2. Identify the actual request/response abstractions and where protocol-specific types leak into routing, policy, cache, resilience, telemetry, and lifecycle code.
3. Inspect WP-010 through WP-015 implementation and tests. Record what is truly implemented versus only declared as a contract.
4. Identify the existing listener lifecycle, TLS configuration, certificate reload, shutdown, health checks, metrics, tracing, and configuration reload paths.
5. Inspect the actual Pingora version and its supported protocols and extension points. Verify current upstream documentation and release notes at implementation time.
6. Identify existing dependencies in `Cargo.lock`, workspace MSRV, target platforms, and offline build constraints.
7. Do not duplicate an existing abstraction. Extend or adapt it only when its semantics are suitable.

Create `WP-016-REPOSITORY-AUDIT.md` with:
- relevant crates/files and responsibilities;
- current inbound/outbound protocol capabilities;
- protocol-specific coupling points;
- gaps and risks;
- dependency and feature-flag constraints;
- test commands and baseline results.

## 3. Provider evaluation

Evaluate at least these candidates, where current maintenance and compatibility permit:

- Quinn with the `h3` ecosystem and `h3-quinn`;
- Cloudflare `quiche`;
- AWS `s2n-quic` with a compatible HTTP/3 integration path.

The list is not a mandate to use all of them. Search for other credible candidates if the current ecosystem provides a materially better option. Do not select a provider before checking current versions and compatibility.

For each candidate, record:

| Dimension | Required investigation |
|---|---|
| Maintenance | Recent releases, repository activity, issue response, known deprecations |
| License | Exact crate and transitive dependency licenses; compatibility with Taiz distribution |
| Rust compatibility | MSRV, supported toolchain, unsafe surface, API stability |
| QUIC | Connection lifecycle, streams, flow control, congestion control, loss recovery |
| HTTP/3 | RFC 9114 support, QPACK behavior, request/response APIs, trailers |
| TLS | TLS 1.3 integration, certificate loading/reload, ALPN `h3` |
| Runtime | Tokio integration and any runtime constraints |
| Operations | Graceful shutdown, connection draining, limits, observability hooks |
| Interop | Browser/client compatibility, known interoperability test coverage |
| Performance | Memory behavior, throughput/latency evidence, benchmark reproducibility |
| Integration | Ability to bridge to Taiz's shared request pipeline and response body model |
| Platform | Linux-first support and relevant non-Linux limitations |

Do not treat a README claim as proof. Cite upstream documentation, release notes, source/API evidence, and reproducible spike results in the ADR.

## 4. Required Architecture

The architecture must distinguish these layers:

1. **QUIC provider:** owns QUIC connections, streams, TLS 1.3 transport integration, flow control, and provider-specific mechanics.
2. **HTTP/3 adapter:** translates HTTP/3 requests, headers, bodies, trailers, cancellation, and response semantics into Taiz's internal request/response representation.
3. **Protocol-neutral pipeline:** routing, policy evaluation, authentication hooks where present, load balancing, resilience, cache, upstream dispatch, and telemetry should be reused rather than reimplemented.
4. **Listener/lifecycle integration:** binds UDP listeners, starts/stops tasks, applies resource limits, participates in health reporting, and drains connections.
5. **Configuration:** defines explicit HTTP/3 listener and QUIC options with validation and safe defaults.

The provider must not become the public API of Taiz. Keep provider-specific types inside the adapter/provider crate or a narrowly scoped module.

Propose crate boundaries based on the existing repository, not by blindly creating a large number of crates. A likely shape is:
- `taiz-http3` for protocol adapter and provider-facing abstractions;
- a provider-specific module or crate selected by ADR;
- existing engine/runtime crate for listener lifecycle integration.

Do not create all of these if the current workspace has a better established boundary.

## 5. Protocol-neutral contract requirements

Audit and, if needed, propose minimal changes to shared request/response contracts to support:

- HTTP method, URI, authority, scheme, and version/protocol metadata;
- duplicate headers and correct header semantics;
- request body streaming with backpressure;
- response body streaming;
- trailers where supported;
- cancellation and client disconnect propagation;
- deadlines/timeouts;
- peer/local connection metadata;
- request extensions without exposing provider types;
- structured protocol errors;
- graceful handling of malformed requests and stream resets.

Do not force HTTP/3 into an HTTP/1-specific representation. Do not silently discard semantics that HTTP/3 supports.

Any contract change must include compatibility analysis and tests for existing HTTP/1.1 and HTTP/2 behavior.

## 6. HTTP/3 scope decisions

The ADR must explicitly decide and justify:

- inbound HTTP/3 scope for WP-017;
- outbound HTTP/3 scope for WP-017 or a later WP;
- whether HTTP/3 is enabled on a dedicated UDP listener, a shared port arrangement, or another supported topology;
- certificate and key source integration;
- ALPN behavior;
- Alt-Svc advertisement policy, including when it must not be advertised;
- connection and stream limits;
- idle and handshake timeouts;
- maximum datagram/UDP behavior where relevant;
- IPv4/IPv6 behavior;
- proxy protocol / forwarded client identity interaction, if applicable;
- graceful shutdown and connection draining;
- how HTTP/3 requests share cache, LB, resilience, and tracing paths.

Do not advertise HTTP/3 to clients until the listener is healthy and the implementation is actually usable.

## 7. Security requirements

Document a threat model that includes:

- UDP amplification and resource exhaustion;
- handshake abuse and connection floods;
- stream and connection memory exhaustion;
- QPACK/header decompression abuse;
- oversized headers and bodies;
- timeout and slow-client abuse;
- certificate/key handling;
- denial-of-service through excessive concurrent streams;
- malformed frames and protocol errors;
- information leakage through logs and metrics.

Define bounded defaults for connection count, concurrent streams, header sizes, body sizes where applicable, idle timeouts, handshake timeouts, and memory-sensitive queues. Defaults must be configurable but validated against unsafe values.

Never log secret key material, full sensitive headers, or raw credentials.

## 8. Configuration design

Propose a TOML configuration schema consistent with `taiz-config`. Do not introduce a parallel configuration system.

The schema should cover only settings that the chosen provider actually supports. Include:
- enable/disable;
- UDP bind address and port;
- certificate/key references using the existing secret-reference model;
- ALPN behavior;
- handshake and idle timeouts;
- connection/stream limits;
- header/body limits;
- graceful shutdown/drain timeout;
- provider-specific settings only under a clearly namespaced section.

Provide validation rules, defaults, migration behavior, and documentation. Do not expose unstable low-level tuning knobs without a clear operational need.

## 9. Minimal provider spike

Build a small isolated spike to prove the chosen provider can:
- accept an HTTP/3 request over QUIC;
- negotiate TLS 1.3 and ALPN `h3`;
- read headers and a streaming body;
- return a response;
- handle client disconnect/cancellation;
- shut down cleanly.

The spike must be reproducible and must not be mistaken for production integration. Record exact commands, toolchain, dependency versions, and results.

## 10. ADR deliverable

Create `ADR-HTTP3-PROVIDER.md` containing:
- context and constraints;
- candidates evaluated;
- evidence and comparison table;
- selected provider and exact version range;
- rejected options and reasons;
- architecture diagram (Mermaid is acceptable);
- inbound/outbound scope;
- runtime decision;
- licensing review;
- security and operational trade-offs;
- migration/replacement strategy;
- unresolved risks and follow-up work.

The provider choice must remain replaceable behind a Taiz-owned boundary. Avoid premature generic abstractions: abstract only the stable seams that are required for testing or replacement.

## 11. Tests and acceptance criteria

WP-016 is accepted only when:

- repository audit is complete and accurate;
- ADR compares credible candidates using current evidence;
- a minimal spike demonstrates the selected provider's essential path;
- license review covers direct and relevant transitive dependencies;
- architecture defines how HTTP/3 enters the shared pipeline;
- configuration and lifecycle integration points are identified;
- security limits and threat model are documented;
- existing HTTP/1.1 and HTTP/2 behavior remains unchanged;
- all new code has tests and rustdoc where public;
- no production HTTP/3 support is claimed before WP-017 passes.

Required validation:
- `cargo fmt --all -- --check`
- `cargo check --workspace --all-targets`
- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings` (or document pre-existing exceptions)
- relevant offline commands, with exact results.

## 12. Deliverables

- `WP-016-REPOSITORY-AUDIT.md`
- `ADR-HTTP3-PROVIDER.md`
- provider spike source and reproducible instructions;
- dependency/license audit update;
- configuration proposal and rustdoc;
- test report and known limitations;
- updated `IMPLEMENTATION_STATUS.md`.

## 13. Explicit non-goals

- Do not implement HTTP/3 from scratch.
- Do not rewrite Pingora or replace the existing HTTP/1.1 and HTTP/2 engine.
- Do not implement a second independent routing/cache/resilience pipeline.
- Do not implement Wasmtime, Kubernetes controllers, management API, SDK, or UI.
- Do not add multi-runtime support without evidence.
- Do not claim outbound HTTP/3 if only inbound is proven, or vice versa.
