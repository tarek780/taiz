# WP-006 Test Plan

Tests must use the exact Pingora release pinned by accepted WP-005. Prefer deterministic loopback fixtures and ephemeral ports. Never require public Internet access or privileged ports. Test names below describe behavior, not mandatory Rust function names.

## A. Contract and architecture tests

1. Request context is created per request; concurrent requests do not share mutable state.
2. Exactly one runtime generation/lease is captured for each request.
3. Publishing a newer generation while a request is in flight does not change that request's lease; a later request sees the newer generation.
4. The dispatcher receives the same lease/generation captured at request start.
5. Test-only fixed upstream dispatcher is not exposed as production configuration/API.
6. No public API signature/field/type references Pingora crates or Pingora types.
7. No production route matcher, backend registry, DNS resolver, LB, retry policy, or cache is added by WP-006.

## B. HTTP/1.1 request forwarding

1. GET request forwards method, target/path, query, authority/Host, and required end-to-end headers.
2. Non-GET method and request with no body forward correctly.
3. Fixed-length request body is streamed intact.
4. Chunked request body is forwarded with valid framing; no conflicting Content-Length/Transfer-Encoding is emitted.
5. Large request body is streamed without unbounded/full-body aggregation; use a test large enough to detect accidental whole-body buffering or assert bounded chunk behavior using available instrumentation.
6. Hop-by-hop headers and connection-specific tokens are handled according to HTTP semantics and the pinned Pingora behavior.
7. Unsupported request target/upstream scheme fails deterministically and safely.
8. HEAD request behavior is correct.

## C. HTTP/1.1 response forwarding

1. Upstream status and end-to-end response headers reach downstream correctly.
2. Fixed-length response body is relayed intact.
3. Chunked response body is relayed with valid downstream framing.
4. Large response body streams without whole-response buffering.
5. HEAD and no-body status responses do not emit an invalid body.
6. Response hop-by-hop headers are not incorrectly forwarded.
7. Upstream response header/body filtering is not accidentally applied twice or at the wrong stage.

## D. Errors and cancellation

1. Upstream connection refused maps to the documented product error/client response.
2. Upstream closes before response headers: safe failure mapping.
3. Upstream closes mid-body: no false success; downstream observes an incomplete/failed stream according to protocol behavior.
4. Downstream disconnect cancels/cleans up upstream work without leaking request state/resources.
5. Malformed request rejected at parser boundary without panic.
6. Unsupported dispatch plan and missing plan map to stable typed errors.
7. Error responses do not leak raw internal addresses, credentials, authorization headers, or secret values.
8. Error/log fields are bounded; request bodies and sensitive headers are never logged.

## E. Concurrency and resource behavior

1. Multiple concurrent requests are isolated and receive correct upstream responses.
2. A slow upstream/downstream does not cause unbounded buffering; verify backpressure behavior using controlled fixtures.
3. Request context and runtime lease are released on success, early response, error, and cancellation.
4. No deadlock when requests complete out of order.
5. Repeated requests do not leak listener/upstream resources in test teardown.

## F. End-to-end integration

1. Start local fixture upstream on loopback/ephemeral port.
2. Start Taiz through the accepted WP-005 engine/adapter path with test-only fixed dispatch.
3. Send HTTP/1.1 requests through Taiz and assert method, headers, status, and body.
4. Verify both request-body and response-body streaming.
5. Verify clean shutdown using WP-005 lifecycle semantics; do not assert stronger drain guarantees than the adapter actually provides.

## G. Quality gates

Run from workspace root:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check --workspace --all-targets --all-features
```

Also run the focused WP-006 integration tests separately and record exact commands/results. Linux CI must pass.

## Not required in WP-006

Do not add benchmarks as an acceptance blocker unless a concrete performance regression is observed. Do not require fuzzing/mutation testing by default. Do not test TLS, HTTP/2/3, WebSocket, gRPC, cache, retries, LB, or production routing here; those are separate packages. If a parser/framing issue reveals a security risk, add a focused regression test and record the finding.
