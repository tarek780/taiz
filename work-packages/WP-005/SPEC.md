# WP-005 Specification — Pingora Integration Adapter

## 1. Objective

Provide the first real engine implementation for Taiz by adapting Pingora to the product-owned engine contract established in WP-004. Keep the adapter isolated so a future engine can replace Pingora without changing domain models, runtime contracts, or callers.

## 2. Prerequisites and entry gate

- WP-001 foundation is present and accepted.
- WP-002 domain models/contracts are implemented, tested, and accepted.
- WP-003 runtime lifecycle is implemented, tested, and accepted.
- WP-004 engine abstraction and capability negotiation are implemented, tested, and accepted.
- The target checkout contains the exact accepted contracts and current status evidence.

The user reports that the combined WP-002/003/004 tests have passed. Treat this as useful owner-provided evidence, but verify the committed implementation and contract files before coding. If a prerequisite is missing or materially differs from the package, mark WP-005 Blocked and report the exact discrepancy; do not recreate or silently reinterpret earlier work.

## 3. Architectural invariants

1. Pingora types (`pingora::*`, `pingora_core::*`, `pingora_proxy::*`, `Session`, `HttpPeer`, `Server`, Pingora errors, and Pingora service types) must not appear in public product/domain APIs or WP-004 public contracts.
2. Only the Pingora adapter module/package may depend directly on Pingora crates.
3. WP-003 remains the sole owner of runtime snapshot publication. The adapter consumes the WP-004/WP-003 runtime handle or snapshot lease; it must not create a competing store or publish generations itself.
4. No request may observe a partially constructed adapter configuration. Prepare and validate resources before exposing the engine as ready.
5. Adapter capability declarations must be conservative and evidence-based. Do not advertise HTTP/2, TLS modes, graceful drain, runtime replacement, listener reconfiguration, or other features merely because Pingora has some related API.
6. Product-facing errors must be mapped into WP-004 typed errors. Do not leak Pingora error values through public interfaces.
7. Do not add a second Tokio runtime or introduce an unbounded task/channel architecture without a documented need and approved decision.
8. No unsafe code. Preserve workspace `unsafe_code = "forbid"`.
9. Linux-first target. Do not claim portability beyond tested targets.
10. Do not alter accepted WP-002/003/004 contracts in place. Propose changes through a Decision Proposal and obtain approval.

## 4. Pingora API/version verification

At preparation time, current docs.rs pages showed Pingora 0.9.1 and the upstream quick-start documented `Server`, `http_proxy_service`, and the `ProxyHttp` trait. This is research context, not permission to blindly use `latest`.

Before adding dependencies:

- Inspect the exact current `Cargo.lock`, workspace MSRV/toolchain, and crate layout.
- Select one coherent Pingora release line; pin compatible Pingora crates to the same release family. Do not mix versions of `pingora`, `pingora-core`, `pingora-proxy`, etc.
- Verify that the chosen release compiles with the repository's edition and MSRV.
- Inspect actual feature flags from the selected release's Cargo manifests. Enable only features required by this WP. TLS provider choice must follow an explicit project decision; do not enable multiple mutually exclusive providers.
- Record license identifiers and review transitive dependencies using the repository's dependency policy.
- Commit the lockfile changes.

Do not use unpinned `latest` assumptions in code or documentation.

## 5. Scope

### 5.1 Adapter implementation

- Implement the exact WP-004 engine trait/API; do not invent a parallel abstraction.
- Add a `PingoraEngine` (or name consistent with repository conventions) implementing descriptor, capabilities, requirement validation, prepare, start, state inspection, and shutdown semantics as defined by WP-004.
- Convert product runtime inputs into private Pingora-owned configuration structures inside the adapter.
- Keep conversions explicit and fallible. Validate unsupported combinations before startup.
- Map Pingora startup/runtime/shutdown failures into stable WP-004 error categories while retaining safe diagnostic context.
- Expose no Pingora object, error, session, peer, callback context, or server handle outside the adapter boundary.

### 5.2 Minimal service host

Create the smallest Pingora service needed to prove the engine can host a listener and proxy a request to a known local fixture upstream.

- This is an adapter smoke service only.
- A fixed test/demo upstream is acceptable inside test-only or clearly isolated smoke wiring.
- Do not implement route matching, upstream registry, load balancing, retries, cache, auth, traffic policies, or production configuration here; those belong to later WPs.
- Keep `ProxyHttp` callback implementation private to the adapter.
- The smoke path must be removable/replaced by WP-006 without changing public engine contracts.

### 5.3 Lifecycle bridge

Pingora's server/service lifecycle may not map one-to-one to WP-004's abstract lifecycle. Investigate the selected release's actual `Server` startup, blocking behavior, shutdown signal, service readiness, and listener ownership.

- Preserve WP-004 semantics exactly where possible.
- If Pingora's one-shot/blocking server model requires a dedicated owner thread, supervisor, or lifecycle adjustment, document the concrete reason, resource ownership, cancellation, panic/error propagation, and shutdown ordering.
- Do not smuggle a new process model, multi-process supervisor, or independent Tokio runtime into this WP.
- If a clean implementation is impossible without changing WP-004, stop and submit a Decision Proposal. Do not weaken lifecycle guarantees silently.

### 5.4 Capability reporting

Report only capabilities actually implemented and tested by this adapter/release/configuration. In particular:

- HTTP/1.1: may be declared supported only after the smoke test passes.
- HTTP/2: conditional or unsupported until the selected downstream/upstream configuration and tests prove it.
- TLS termination and upstream TLS: report independently and only if a selected provider is configured and tested.
- TLS passthrough, TCP, UDP, HTTP/3, runtime snapshot replacement, graceful connection draining, and listener reconfiguration: do not claim support in this WP without direct implementation and tests. Prefer `Unsupported` or `Conditional` with precise conditions.
- Distinguish Pingora library capability from Taiz adapter capability.

## 6. File ownership and placement

Follow the existing workspace layout and naming conventions. Do not create a new crate automatically.

Preferred initial placement is within the existing `taiz` crate under a clearly private module such as `engine::pingora` or the repository's established equivalent. A separate crate is allowed only if the actual dependency boundary, feature isolation, compile-time cost, or license boundary justifies it; document the rationale first.

The implementation owns only:
- Pingora adapter source and its private tests;
- Pingora dependency declarations/features and lockfile changes;
- adapter-specific test fixtures and smoke-test wiring;
- dependency registry entries and WP-005 status/handoff updates.

Do not modify WP-002/003/004 contract files except through an approved decision.

## 7. Dependencies

- Product domain types from WP-002.
- Runtime lifecycle/handle from WP-003.
- Engine contract and capability negotiation from WP-004.
- A single compatible Pingora release line.
- Existing workspace async/runtime dependencies only where required by the selected Pingora APIs.

No additional abstraction crate is expected unless justified. Avoid adding `async-trait`, Tokio, channels, or synchronization crates if already provided or unnecessary.

## 8. Error and readiness semantics

- `prepare` must validate requirements and construct all non-listening resources without accepting traffic.
- `start` must not report Ready before Pingora service/listener readiness is established according to the actual API.
- Startup failure must be observable to the caller and leave the engine in a defined failed/stopped state; no false-ready state.
- Shutdown must be idempotent to the degree required by WP-004 and must not claim completed drain unless it is measured/guaranteed.
- If the selected Pingora API cannot provide the exact shutdown guarantee, return/report the weaker actual guarantee through the approved WP-004 semantics or submit a decision proposal.
- Preserve the WP-003 last-known-good runtime on any adapter prepare/start failure.

## 9. Security and operational requirements

- Bind smoke listeners only to loopback or ephemeral local ports.
- Do not bind privileged ports in tests.
- Do not log secrets, private keys, authorization headers, or full request bodies.
- Do not accept arbitrary external upstreams in the smoke configuration.
- No filesystem/network access is introduced for plugins; WASM is out of scope.
- Ensure errors and logs are bounded and avoid unbounded per-request allocations in adapter glue.

## 10. Acceptance

All requirements in `TESTS.md` pass; public API boundary is verified; Pingora version/features/licenses are recorded; no prior contract is changed without approval; and the handoff contains exact commands, results, and known limitations.
