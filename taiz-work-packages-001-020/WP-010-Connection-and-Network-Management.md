# WP-010 — Connection & Network Management

**Status:** Planned  
**Depends on:** WP-008, WP-009, WP-009-O; also WP-003, WP-005, WP-006  
**Blocks:** WP-011, WP-013 and protocol expansion

## Objective

Implement the upstream connection and network resource layer required by the proxy. Keep network/transport ownership separate from Routing, LB policy, and Resilience policy.

## Scope

- DNS resolution and caching policy.
- Upstream connection establishment.
- Connection pooling/reuse.
- TCP connection lifecycle.
- TLS client-side/upstream configuration.
- Socket options supported by the target platform.
- Timeouts and resource limits.
- Graceful connection draining.
- Address-family and endpoint handling.
- Transport error classification and tracing.

## Non-goals

- Reimplementing Pingora connection facilities without evidence.
- Owning route matching or LB algorithms.
- Owning retry/circuit-breaker policy.
- Implementing every advanced kernel feature or eBPF feature in the first iteration.

## Reuse-first investigation

Inspect the pinned Pingora version and its connector/upstream facilities before implementing custom pools or connection management. Evaluate mature Rust libraries only where Pingora does not provide a suitable capability. Record API limitations, license, version, and decision in `DEPENDENCY_REGISTRY.md` or an ADR.

## Requirements

- Define DNS resolution ownership, TTL behavior, refresh, stale data, and failure handling.
- Define pool keys and isolation dimensions (scheme, authority, TLS identity, relevant policy).
- Prevent unsafe reuse across incompatible TLS/security configurations.
- Bound idle and active connections.
- Define connection acquisition timeout separately from request deadline.
- Propagate cancellation and deadlines.
- Support upstream TLS verification and explicit trust configuration.
- Avoid disabling certificate validation as a workaround.
- Define graceful draining for old runtime generations.
- Distinguish connection failures from HTTP response failures.
- Keep transport-specific types inside transport/engine adapters.
- Document Linux-specific socket features and capability requirements.
- Do not promise identical socket behavior on Docker Desktop/Windows-hosted containers.

## TLS scope

Evaluate and document:

- Upstream TLS.
- SNI.
- ALPN.
- Certificate and hostname verification.
- Trust stores and custom CA configuration.
- Client certificates/mTLS where supported.
- Certificate rotation and connection invalidation.
- TLS provider compatibility.

Inbound TLS termination and certificate management must be coordinated with protocol/listener capabilities and configuration work; do not duplicate certificate ownership.

## Tests

- DNS success, failure, refresh, and stale resolution.
- Connection pool reuse and isolation.
- Pool exhaustion and acquisition timeout.
- Upstream connect timeout.
- TLS verification and invalid certificate cases.
- SNI/ALPN behavior where supported.
- Cancellation and draining.
- Runtime generation changes.
- IPv4/IPv6 and supported socket behavior.
- Integration with Pingora's actual connector APIs.
- Load/stress tests for pool contention and resource bounds.

## Acceptance

- Reuse-first assessment is documented.
- Connection resources are bounded and correctly isolated.
- TLS verification is secure by default.
- Cancellation, timeout, and drain behavior are tested.
- Transport errors are classified without taking over Resilience policy.
- Linux support and platform limitations are documented.

## Deliverables

Connection/network modules or adapter changes, tests, benchmarks, TLS capability matrix, docs, and dependency/ADR updates.
