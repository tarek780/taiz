# WP-017 — HTTP/3 Data-Plane Integration and Production Validation

**Phase:** 02 — HTTP/3 and QUIC  
**Depends on:** WP-016 accepted ADR and provider spike; WP-010 through WP-015  
**Primary outcome:** Integrate real HTTP/3 into Taiz's data plane through the approved provider, reusing shared pipeline behavior and proving the supported scope through end-to-end and interoperability tests.

## 1. Objective and scope control

Implement the HTTP/3 scope explicitly approved in `ADR-HTTP3-PROVIDER.md`.

The default expected first milestone is **inbound HTTP/3** (client → Taiz → existing upstream path), unless WP-016 demonstrates that a different order is safer and more valuable. Outbound HTTP/3 (Taiz → HTTP/3 upstream) must be separately implemented and tested; it must not be implied by inbound support.

Keep HTTP/1.1 and HTTP/2 behavior operational. Do not create an independent policy engine for HTTP/3.

## 2. Implementation sequence

### Step A — Provider boundary

1. Implement the provider integration selected by WP-016.
2. Keep provider-specific types private to the adapter boundary.
3. Define clear ownership for connection tasks, stream tasks, cancellation, and shutdown.
4. Use Tokio as the project runtime unless the accepted ADR documents a concrete blocker.
5. Ensure all spawned tasks are supervised and their errors are observable.
6. Avoid detached tasks without lifecycle ownership.

### Step B — UDP/QUIC listener

1. Integrate the UDP listener into Taiz's existing lifecycle and configuration management.
2. Validate bind address, port, socket options, and platform behavior.
3. Ensure listener startup failure is surfaced as a structured startup error.
4. Integrate readiness/liveness reporting accurately.
5. Apply bounded connection and stream admission controls.
6. Support graceful stop and connection draining according to the ADR.
7. Verify IPv4 and IPv6 behavior if both are claimed.

### Step C — TLS and ALPN

1. Use TLS 1.3 as required by HTTP/3 over QUIC.
2. Load certificate and private key through existing secret/config references.
3. Do not duplicate or bypass Taiz's established secret handling.
4. Negotiate `h3` correctly.
5. Validate certificate reload behavior. If safe live reload is not supported by the provider, document whether restart or listener replacement is required.
6. Ensure private key material is never logged or exposed through debug output.

### Step D — HTTP/3 adapter

Implement correct translation for:
- pseudo-headers and ordinary headers;
- method, scheme, authority, and path;
- duplicate headers and header validation;
- request body streaming and backpressure;
- response streaming;
- trailers if supported by the shared contract;
- cancellation, resets, and disconnects;
- timeout/deadline propagation;
- request metadata and peer identity;
- protocol-specific errors and status mapping.

Reject malformed requests safely. Do not silently normalize invalid HTTP/3 input into a different request.

### Step E — Shared request pipeline

Route HTTP/3 requests through the existing common pipeline for:
- route matching;
- policy and middleware execution;
- load-balancer selection and feedback;
- resilience decisions;
- cache lookup/store/invalidation semantics;
- upstream forwarding;
- tracing, metrics, and structured error handling.

If a shared pipeline component assumes HTTP/1.1 semantics, fix the abstraction narrowly and add regression tests rather than copying the component for HTTP/3.

### Step F — HTTP/3 response and client behavior

1. Return valid HTTP/3 responses with correct headers and streaming semantics.
2. Handle peer resets and partially transmitted responses.
3. Support request trailers / response trailers only if the selected provider and Taiz contract support them correctly.
4. Add `Alt-Svc` only under the explicit policy from WP-016.
5. Do not advertise an endpoint that is disabled, unhealthy, or not reachable.
6. Do not claim browser support based solely on a unit test or a custom client.

### Step G — Outbound HTTP/3 (only if included in the approved WP-017 scope)

If WP-016 approved outbound HTTP/3 for this package:
- implement a provider-backed upstream connector;
- support DNS resolution, connection reuse, TLS verification, SNI, ALPN, timeouts, cancellation, and pooling;
- preserve upstream identity and certificate verification;
- integrate retries only through the existing resilience policy, avoiding retry amplification;
- define fallback behavior to HTTP/2 or HTTP/1.1 only when explicitly configured and safe;
- test interoperability against at least one independent HTTP/3 server.

If not included, record it as deferred with a concrete follow-up scope. Do not create a fake connector or report contract-only work as support.

## 3. Resource limits and defensive behavior

Enforce validated, configurable bounds for:
- active QUIC connections;
- concurrent streams per connection and globally;
- request header size and count;
- body size or streaming quotas;
- idle and handshake timeouts;
- pending accept/stream queues;
- response buffering;
- connection and stream task counts.

Prefer streaming and backpressure over unbounded buffering. Ensure overload results in controlled rejection or load shedding rather than process-wide memory exhaustion.

Validate behavior under:
- UDP packet loss and reordering;
- high latency;
- client stalls;
- abrupt disconnects;
- connection migration if supported and enabled;
- malformed frames and invalid headers;
- repeated handshake failures;
- resource-limit exhaustion.

Do not claim support for QUIC connection migration unless verified with the chosen provider and tests.

## 4. Cache and HTTP semantics

Verify HTTP/3 requests use the same cache implementation and policy as other protocols. Test:
- cacheable and non-cacheable methods;
- `Cache-Control`, `Vary`, validators, and conditional requests;
- `Age` and freshness metadata;
- stale behavior according to configured policy;
- request/response body streaming and cache fill limits;
- purge/invalidation behavior.

Do not weaken RFC-compliant cache behavior to accommodate the transport adapter.

## 5. Observability

Integrate with existing `tracing` and metrics contracts:
- connection lifecycle and handshake outcomes;
- active connections and streams;
- request totals and latency;
- response status classes;
- stream resets and transport errors;
- rejected connections/streams due to limits;
- timeouts and shutdown drain outcomes;
- provider-specific diagnostics with bounded cardinality.

Propagate trace context from valid HTTP headers through the shared pipeline. Never use untrusted header values as unbounded metric labels. Redact credentials and sensitive headers. Avoid logging packet payloads or secrets.

If OTLP export is not implemented elsewhere, do not silently add a separate exporter here; emit through the existing observability boundary and document the current exporter limitation.

## 6. Configuration and reload

Integrate with `taiz-config` and existing atomic generation/reload behavior.

Requirements:
- schema and semantic validation for all HTTP/3 fields;
- safe defaults and explicit enablement;
- invalid reload must preserve last-known-good configuration;
- define which changes can be applied live and which require listener replacement/restart;
- do not report reload success until the effective listener state matches the new generation;
- tests for rollback and partial listener failure.

Document every public configuration field in rustdoc and the config reference.

## 7. Required test matrix

### Unit tests
- pseudo-header parsing and validation;
- header translation and duplicate handling;
- URI/authority/scheme validation;
- error and status mapping;
- limits and configuration validation;
- cancellation and timeout propagation;
- Alt-Svc enable/disable policy;
- metrics labels and redaction.

### Integration tests
- valid HTTP/3 request and response;
- multiple concurrent streams;
- multiple requests over one connection;
- request and response streaming;
- trailers where supported;
- client disconnect during upload and download;
- server shutdown with active connections;
- graceful drain timeout;
- invalid certificate and TLS handshake failure;
- malformed request/header behavior;
- connection and stream limit enforcement;
- configuration reload and rollback;
- cache hit/miss and invalidation through HTTP/3;
- tracing propagation and request correlation.

### Compatibility tests
- run existing HTTP/1.1 and HTTP/2 integration suites unchanged;
- verify shared routing, load balancing, resilience, cache, and error behavior;
- compare response semantics across protocols where the semantics should match.

### Interoperability tests
Use at least two independent HTTP/3 clients where practical, such as a current curl build with HTTP/3 support and a browser or another maintained client. Verify the exact client build supports HTTP/3; do not assume the system curl does.

If outbound is implemented, test against an independent HTTP/3 upstream server.

### Fault and load tests
- packet loss, delay, and reordering using a controlled test environment;
- connection churn;
- concurrent streams;
- slow readers/writers;
- overload and resource bounds;
- sustained run and graceful restart.

Tests must be deterministic where possible. Separate flaky external interoperability tests from the default offline suite, but document how to run them.

## 8. Performance validation

Create reproducible benchmarks comparing HTTP/3 against Taiz's HTTP/1.1 and HTTP/2 paths under equivalent conditions.

Measure:
- requests/second;
- p50, p95, and p99 latency;
- CPU utilization;
- resident memory;
- connection establishment/handshake cost;
- throughput for small and large payloads;
- behavior with concurrent streams;
- resource usage under loss/latency if the test environment permits.

Record hardware, OS/kernel, Rust toolchain, provider version, client version, server configuration, payloads, concurrency, warm-up, duration, and commands.

Do not claim HTTP/3 is universally faster. Explain workload-specific trade-offs and any regression. Benchmarks must not be used as correctness tests.

## 9. Security review

Perform a focused review of:
- UDP exposure and firewall assumptions;
- amplification and handshake rate limiting;
- certificate and key lifecycle;
- header/QPACK limits;
- connection/stream exhaustion;
- denial-of-service and overload behavior;
- error messages and information leakage;
- dependency advisories and license compliance;
- unsafe code introduced by integration.

Document mitigations, residual risks, and operational recommendations.

## 10. Documentation

Add:
- HTTP/3 enablement guide;
- listener and certificate configuration reference;
- supported clients and known limitations;
- firewall/network requirements;
- troubleshooting guide;
- graceful shutdown behavior;
- explicit inbound/outbound support matrix;
- provider attribution and license notices where required.

All public Rust APIs need rustdoc. Keep docs close to implementation and ensure examples compile where practical.

## 11. Acceptance criteria

WP-017 is accepted only when:

1. The selected provider is integrated through the approved Taiz-owned boundary.
2. Real HTTP/3 traffic is accepted and processed for the explicitly approved direction(s).
3. HTTP/3 uses the shared Taiz pipeline; no duplicated routing/cache/resilience implementation exists.
4. TLS 1.3 and ALPN `h3` are verified in integration tests.
5. HTTP/1.1 and HTTP/2 regression suites pass.
6. Limits, cancellation, overload, and graceful shutdown are tested.
7. Cache and observability integration are verified for HTTP/3.
8. Interoperability tests use independent clients.
9. Benchmarks and security review are documented.
10. Config reload behavior is correct and last-known-good is preserved on failure.
11. The implementation status distinguishes inbound and outbound support accurately.
12. No test-only mock is presented as a production provider.

## 12. Required deliverables

- production adapter/provider integration;
- tests described above, with a documented split between offline and network-dependent suites;
- HTTP/3 configuration and rustdoc;
- `WP-017-INTEGRATION-REPORT.md`;
- `WP-017-TEST-MATRIX.md`;
- `WP-017-PERFORMANCE-REPORT.md`;
- `WP-017-SECURITY-REVIEW.md`;
- updated `ADR-HTTP3-PROVIDER.md` if implementation reveals necessary changes;
- updated dependency/license registry;
- updated `IMPLEMENTATION_STATUS.md`.

## 13. Final report format

The agent must end with a concise, evidence-based status table:

| Capability | Status | Evidence |
|---|---|---|
| Inbound HTTP/3 | Implemented / Partial / Deferred | Test names and commands |
| Outbound HTTP/3 | Implemented / Partial / Deferred | Test names and commands |
| TLS 1.3 + ALPN h3 | Implemented / Partial / Blocked | Integration evidence |
| HTTP/1.1 regression | Pass / Fail | Command and result |
| HTTP/2 regression | Pass / Fail | Command and result |
| Shared cache path | Pass / Fail / Not in scope | Integration test |
| Tracing and metrics | Pass / Partial / Deferred | Evidence |
| Graceful shutdown | Pass / Fail | Test evidence |
| Interoperability | Pass / Partial | Client and version |
| Security review | Complete / Incomplete | Report path |

Do not mark WP-017 complete while a mandatory acceptance criterion is failing or unverified.
