# WP-005 Test Plan

Tests must validate the adapter against WP-004 and the actual selected Pingora release. Prefer deterministic tests and local loopback fixtures. Do not rely on public internet services.

## A. Contract and boundary tests

1. `PingoraEngine` descriptor has a stable engine ID and non-empty display name.
2. Engine descriptor version reports the selected Pingora release or a documented adapter version consistently.
3. Capability list is deterministic and contains no duplicate capability identifiers.
4. Required capability negotiation succeeds only for genuinely supported capabilities.
5. Unsupported required capability fails with the exact WP-004 typed error/category.
6. Conditional capability without its required condition fails; with all documented conditions it succeeds.
7. Optional unsupported capability does not incorrectly fail negotiation, following WP-004 semantics.
8. No Pingora types occur in public exports or public signatures. Add compile-time/API inspection test or source-level guard consistent with project conventions.
9. No product public contract depends on Pingora crates; only adapter dependency boundary may do so.

## B. Runtime integration tests

1. Adapter prepare accepts a valid WP-003 runtime handle/snapshot.
2. Adapter prepare rejects invalid/incompatible runtime input without publishing a generation.
3. Adapter does not mutate or replace WP-003's RuntimeStore.
4. Existing snapshot handles remain valid across runtime generation changes, as guaranteed by WP-003.
5. Prepare failure leaves the current last-known-good generation unchanged.
6. Adapter reads one coherent runtime generation for each operation where required; no partial state is observable.

## C. Lifecycle tests

1. Constructed -> Prepared -> Starting -> Ready -> Stopping -> Stopped transitions follow WP-004 state model (adapt names to actual contract).
2. Invalid transitions return the expected typed error.
3. Readiness is not reported before listener/service readiness.
4. Startup failure is propagated and never leaves a false Ready state.
5. Shutdown before start and repeated shutdown follow documented WP-004 idempotency semantics.
6. Shutdown signal reaches the Pingora server/service owner.
7. Shutdown timeout/failure is represented honestly; tests must not assert connection drain if Pingora API/configuration does not guarantee it.
8. If a dedicated owner thread is used, test thread termination, panic/error propagation, and no leaked thread after shutdown.
9. No deadlock when shutdown is requested while startup is in progress.

## D. HTTP smoke integration

1. Start a local fixture upstream on loopback/ephemeral port.
2. Start the Taiz Pingora adapter listener on loopback/ephemeral port.
3. Send a basic HTTP/1.1 request through the proxy.
4. Assert upstream receives the expected request and downstream receives expected status/body/headers within the deliberately minimal smoke contract.
5. Assert a connection failure maps to a product-facing error/response according to the smoke service's documented behavior.
6. Stop the engine and verify the listener is no longer accepting new connections.
7. Ensure tests clean up fixture processes/sockets on both success and failure.
8. Tests use bounded timeouts and cannot hang CI.

Do not test routing precedence, load balancing, retry, cache, policy ordering, or production header semantics here; those belong to later work packages.

## E. Dependency and build gates

- `cargo tree -d` reviewed for unintended duplicate Pingora versions.
- `cargo tree -i pingora` (or exact crate name) reviewed to confirm dependency boundary.
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo test --workspace --all-features`
- `cargo check --workspace --all-targets --all-features`
- Linux CI passes.

If all-features activates mutually exclusive TLS providers, fix feature design rather than weakening the gate silently.

## F. Manual review checklist

- [ ] No Pingora types leak from adapter.
- [ ] No second RuntimeStore or competing generation authority.
- [ ] No false capability declarations.
- [ ] No false readiness or graceful-drain claims.
- [ ] No unbounded channel/task growth introduced.
- [ ] No secrets or sensitive headers logged.
- [ ] No unapproved contract changes.
- [ ] Test ports are loopback/ephemeral and cleanup is reliable.
