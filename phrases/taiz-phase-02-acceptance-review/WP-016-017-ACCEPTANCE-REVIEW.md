# WP-016 / WP-017 — Acceptance Review and Verification Gate

**Purpose:** Independent acceptance review of the completed HTTP/3 work before authorizing Phase 03 (Wasmtime Extensions).

**Scope:** WP-016 and WP-017, including their integration with WP-010 through WP-015. This is a verification and defect-fix task, not authorization for new feature development.

## 1. Mandatory rules

- Inspect the actual repository, Git diff/history, source code, tests, manifests, lockfile, and reports. Do not trust previous agent summaries or status labels without evidence.
- Map every acceptance criterion in WP-016 and WP-017 to source-code and test evidence.
- Use statuses: `PASS`, `FAIL`, `PARTIAL`, `NOT APPLICABLE`, `NOT VERIFIED`.
- A trait, public API, config field, mock, stub, TODO, placeholder, or compile-only contract is not proof of a working feature.
- Record exact commands, exit codes, toolchain, environment, and relevant output. Never claim tests passed unless they were run.
- Do not delete or weaken tests, suppress lint errors, or relax assertions merely to obtain green results.
- Fix verified defects within WP-016/WP-017 scope. Record unrelated issues separately.
- Preserve HTTP/1.1 and HTTP/2 compatibility.
- Do not claim outbound HTTP/3 if only inbound works, or production HTTP/3 if only a spike exists.
- Do not start WP-018 until this review reaches an allowed acceptance decision.

## 2. Required inputs

Locate and inspect these artifacts and the corresponding implementation:

- `WP-016-http3-architecture-and-provider-selection.md`
- `WP-017-http3-data-plane-integration.md`
- `ADR-HTTP3-PROVIDER.md`
- `WP-016-REPOSITORY-AUDIT.md`
- `WP-017-INTEGRATION-REPORT.md`
- `WP-017-TEST-MATRIX.md`
- `WP-017-PERFORMANCE-REPORT.md`
- `WP-017-SECURITY-REVIEW.md`
- `IMPLEMENTATION_STATUS.md`
- dependency/license registry and relevant Cargo manifests/lockfile

Record missing artifacts as missing. Never fabricate reports or evidence.

## 3. Review A — repository and architecture

### Source audit

Verify:
- actual QUIC provider and exact resolved versions in `Cargo.lock`;
- provider matches the ADR and the ADR is evidence-based;
- direct and relevant transitive dependency licenses and notices;
- unsafe code/FFI boundaries introduced by the provider;
- provider-specific types remain behind a Taiz-owned adapter boundary;
- no QUIC or HTTP/3 stack was reimplemented from scratch;
- no duplicated routing, cache, load-balancing, resilience, or policy pipeline;
- Tokio remains the runtime unless a documented, accepted requirement says otherwise;
- listener, connection, stream, task, cancellation, and shutdown ownership is explicit;
- no private keys, credentials, or secrets leak into source, fixtures, logs, snapshots, or errors.

Produce an architecture map reflecting actual code:

`UDP listener → QUIC provider → HTTP/3 adapter → shared Taiz pipeline → upstream connector → response adapter`

For every boundary, identify crate/module, API, data types, task/resource ownership, error mapping, and tests. Remove nonexistent components from the diagram.

### ADR audit

Confirm the ADR:
- compares credible providers using current evidence;
- records exact versions and compatibility;
- covers maintenance, license, MSRV, Tokio, platform, security, interoperability, and operational lifecycle;
- explains selection and rejected alternatives;
- explicitly states inbound/outbound scope;
- records replacement strategy and unresolved risks.

An unsupported decision is `NOT VERIFIED`.

## 4. Review B — execute the test suite

Run from repository root and record exact results:

```bash
rustc --version
cargo --version
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo doc --workspace --no-deps
cargo check --workspace --all-targets --offline
cargo test --workspace --offline
```

If offline commands fail only because dependencies are not cached, record that as an environment limitation and run the online equivalent where possible. Run documented feature-specific suites and all-features tests when the project's feature model and environment support them. Do not conceal skipped/ignored/flaky tests.

### HTTP/1.1 and HTTP/2 regression

Run the full existing protocol suites without weakening them. Verify startup/shutdown, routing, headers, bodies, upstream behavior, timeout/cancellation, cache, LB feedback, resilience, tracing/metrics, config reload, and last-known-good rollback. Compilation alone is not a protocol regression test.

### Real HTTP/3 end-to-end

Use the integrated listener and selected provider, not mocks or the WP-016 spike. Verify:
1. A real independent HTTP/3 client completes a request against Taiz.
2. TLS 1.3 is negotiated and ALPN selects `h3`.
3. Request reaches the shared pipeline and a real upstream response returns.
4. Request/response body streaming and backpressure work where claimed.
5. Multiple streams on one connection and multiple concurrent connections work.
6. Header and pseudo-header validation is correct.
7. Disconnect/reset cancels relevant work.
8. Graceful shutdown/drain follows documented policy.
9. Invalid certificates and malformed requests fail safely.
10. Configured connection/stream/resource limits are enforced.

Use two independent clients where practical. Verify the exact client binary supports HTTP/3; do not assume the installed curl does. Record versions and commands. Keep external network tests separately runnable from offline tests.

### Directional proof

Report independently:
- **Inbound:** client → Taiz → upstream.
- **Outbound:** Taiz → HTTP/3 upstream.

Use `PASS`, `PARTIAL`, `FAIL`, or `NOT IMPLEMENTED`, with evidence. Do not infer one direction from the other.

## 5. Review C — shared pipeline integration

Verify HTTP/3 uses the intended shared paths for:
- routing and route policies;
- load balancing and completion feedback;
- resilience/retry policy;
- cache lookup, fill, freshness, invalidation, purge;
- authentication/authorization hooks where implemented;
- request IDs and trace propagation;
- structured errors and metrics.

If a component is unsupported for HTTP/3, document the limitation and ensure it is not silently bypassed. Add regression tests for any shared contract changes.

## 6. Review D — protocol correctness

Review:
- pseudo-header ordering and validation;
- forbidden connection-specific headers;
- duplicate header handling;
- method, scheme, authority, and path mapping;
- body streaming/backpressure and trailers where claimed;
- reset/cancellation mapping;
- QPACK limits and decompression failures;
- GOAWAY and graceful shutdown;
- timeout semantics;
- TLS 1.3 and ALPN;
- Alt-Svc advertisement only when endpoint is actually usable;
- IPv4/IPv6 claims;
- connection migration only if enabled and proven.

Provider capability alone is not proof that Taiz integration supports a feature.

## 7. Review E — security and resource limits

Independently verify runtime enforcement for:
- UDP amplification and handshake abuse;
- connection/stream floods;
- unbounded task creation or queues;
- header/body size limits and QPACK abuse;
- slow clients and idle resource retention;
- CPU/memory exhaustion;
- certificate/key loading and rotation;
- secret redaction;
- unsafe/FFI boundaries;
- dependency advisories and license obligations.

Run controlled tests for packet loss/delay/reordering where feasible, slow readers/writers, abrupt disconnects, handshake failure, limit exhaustion, sustained concurrency, and connection churn. Record residual risks; never claim DoS-proof behavior.

## 8. Review F — observability

Verify real HTTP/3 operations emit through Taiz's existing observability boundary:
- connection lifecycle and handshake outcomes;
- active connections/streams;
- request count/latency/status class;
- resets, transport failures, timeouts, limit rejections;
- drain/shutdown outcomes.

Check trace propagation, request correlation, bounded metric cardinality, and redaction of credentials/sensitive headers. If OTLP export is deferred elsewhere, report it as deferred; local tracing instrumentation is not proof of an OTLP exporter.

## 9. Review G — configuration and lifecycle

Verify safe defaults, semantic validation, bind conflict handling, disabled listener behavior, existing secret references, reload semantics, last-known-good rollback, listener replacement without task/socket leaks, readiness accuracy, and graceful shutdown deadlines.

Test startup, reload, rollback, and shutdown—not merely parsing.

## 10. Review H — performance and operations

Audit benchmark methodology and reproducibility. Require hardware, OS/kernel, toolchain, provider/client versions, commands, equivalent payload/concurrency, warm-up, duration, throughput, p50/p95/p99, CPU, memory, handshake cost, small/large payload results, and discussion of regressions.

Do not require HTTP/3 to beat HTTP/2 for every workload. Require honest results and no unexplained severe regression/resource leak.

Verify operational documentation for UDP/firewall requirements, certificates, supported clients, troubleshooting, enable/disable, monitoring, and known limitations.

## 11. Defect management

For each finding record ID, severity (`Critical`, `High`, `Medium`, `Low`), affected WP/files, reproducible evidence, impact, required fix, regression test, and status.

Fix Critical and High findings before acceptance. Medium findings must be fixed or explicitly accepted with rationale and owner. Low findings may be deferred with a tracked issue. Do not expand into unrelated features.

## 12. Required deliverables

Create:
1. `WP-016-017-ACCEPTANCE-REVIEW.md`
2. `WP-016-017-TEST-EXECUTION-LOG.md`
3. `WP-016-017-SECURITY-AND-DEPENDENCY-REVIEW.md`
4. `WP-016-017-DEFECT-REGISTER.md`
5. Updated `IMPLEMENTATION_STATUS.md`
6. Corrected ADR/reports only where evidence requires it.

Include a criterion-by-criterion matrix:

| Criterion | Status | Code evidence | Test evidence | Finding/follow-up |
|---|---|---|---|---|

Include this capability matrix:

| Capability | Status | Evidence |
|---|---|---|
| Provider decision and license review | | |
| Real inbound HTTP/3 | | |
| Real outbound HTTP/3 | | |
| TLS 1.3 and ALPN `h3` | | |
| HTTP/1.1 regression | | |
| HTTP/2 regression | | |
| Streaming/backpressure | | |
| Multi-stream concurrency | | |
| Shared routing/LB/resilience | | |
| Shared cache integration | | |
| Tracing and metrics | | |
| Config reload/rollback | | |
| Graceful shutdown | | |
| Security/resource limits | | |
| Interoperability | | |
| Performance report | | |
| Documentation/operations | | |

## 13. Final decision gate

Choose exactly one:

### `ACCEPTED`
All mandatory criteria pass, no Critical/High findings remain, and evidence is reproducible.

### `ACCEPTED WITH EXPLICIT LIMITATIONS`
Core criteria pass; remaining limitations are non-critical, documented, and do not make advertised capabilities misleading. Product/config/docs must accurately reflect each limitation.

### `REJECTED — FIXES REQUIRED`
Any mandatory criterion fails, core path is mocked/stubbed, provider evidence is inadequate, security/resource controls are missing, or compatibility regresses.

### `NOT VERIFIED — ENVIRONMENT BLOCKED`
Tests could not run due to a documented environment blocker. This is not acceptance and does not authorize Phase 03.

**Phase 03 is authorized only after `ACCEPTED` or `ACCEPTED WITH EXPLICIT LIMITATIONS`, and only if limitations do not undermine security/correctness foundations needed by Wasmtime.**

## 14. Required final agent response

Include:
- final decision;
- actual implementation inspected;
- exact commands and pass/fail results;
- inbound/outbound HTTP/3 status;
- HTTP/1.1 and HTTP/2 regression status;
- security/dependency review summary;
- unresolved limitations;
- defect counts by severity;
- paths to reports;
- explicit `Phase 03 authorized: YES/NO`.

A generic “all tests passed” is not acceptable.
