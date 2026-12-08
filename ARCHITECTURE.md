# Architecture — initial baseline

## Product

A programmable, cloud-native reverse proxy and API gateway / traffic management
platform. The initial release is Linux-first and focuses on a standalone HTTP reverse
proxy core. Docker and Kubernetes deployment are later deployment targets, not
requirements for the first functional proxy.

## Architectural boundaries

### Data plane

The data plane accepts client connections, processes protocols, applies routing and
traffic policies, communicates with upstreams, and returns responses.

- Implement performance-sensitive paths in Rust.
- Pingora is the initial engine.
- Pingora integration is isolated behind a product-owned adapter.
- Product policy and domain logic must not depend on Pingora session or peer types.
- Remote management, telemetry exporters, and control-plane availability must not
  be required for an already-running data plane to serve traffic.

### Control and management concerns

Configuration parsing, validation, versioning, runtime publication, lifecycle
management, and future administrative APIs are logically separate from request
processing. The MVP may run them in one OS process; logical separation is still
required.

## Runtime configuration pipeline

Source -> Parse -> Normalize -> Validate -> Resolve inheritance -> Detect conflicts
-> Build candidate runtime generation -> Validate resource compatibility
-> Publish atomically -> Drain old resources -> Emit lifecycle events.

A failed update must preserve the last known good runtime generation (LKG).
Requests already in flight must retain a consistent generation for their lifetime.
New requests use the newly published generation.

Hot reload is supported only for changes that can be applied safely. Listener
addresses and process-level resources may require staged reconfiguration or a
controlled restart/replacement; do not promise universal hot reload.

## Initial request pipeline

The exact hook mapping must be validated against the selected Pingora version before
implementation. Conceptually:

1. Accept connection.
2. Negotiate transport and TLS where configured.
3. Parse HTTP request.
4. Create request context and attach runtime generation.
5. Apply mandatory request limits and security gates.
6. Match route.
7. Resolve upstream candidates.
8. Apply load-balancing selection.
9. Perform cache lookup when enabled and eligible.
10. Apply resilience policy and establish upstream connection.
11. Forward request and process upstream response.
12. Apply response policy and cache storage.
13. Finalize response and emit bounded observability events.

Cache lookup and cache storage are distinct phases. Cache lookup is before upstream
fetch; cache storage occurs after a successful/eligible response.

## Process model

- MVP: single Rust process.
- Control plane and data plane are separate logical subsystems.
- Future multi-process workers and IPC are possible but not required for MVP.
- Do not confuse OS processes, Tokio runtime worker threads, and Pingora service
  threads.
- Use typed, versioned messages at boundaries that may later cross IPC.
- Use bounded channels and explicit backpressure.
- The data plane must retain its last valid runtime if management connectivity fails.

## Protocol strategy

Initial functional scope: HTTP/1.1 reverse proxy. HTTP/2 and TLS are added only
after compatibility and integration tests prove the selected engine path.

Later, separately evaluated capabilities include gRPC, WebSocket, HTTP/3, TCP, UDP,
transparent proxying, and advanced network integrations. Do not assume support merely
because a protocol name appears in the roadmap. HTTP/3 may require a separate engine
adapter.

## Dependency strategy

Reuse mature projects where technically and legally appropriate. Evaluate each crate
and transitive dependency independently. Keep replaceability at meaningful boundaries;
do not add abstraction layers that harm hot-path performance without a demonstrated
need.
