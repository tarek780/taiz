# WP-004 — Proxy Engine Abstraction Specification

**Status:** Prepared; implementation gated by prerequisites  
**Domain:** Domain 01 — Proxy & Traffic Runtime  
**Prerequisites:** WP-001 Accepted, WP-002 Accepted, WP-003 Accepted  
**Primary package:** existing `taiz` crate  
**First concrete adapter:** WP-005 — Pingora Integration

## 1. Objective

Create the product-owned, engine-neutral boundary through which Taiz can identify, inspect, prepare, start and stop a concrete proxy engine.

The abstraction must:
1. Keep engine-specific types and lifecycle details inside adapters.
2. Allow capability validation before startup.
3. Provide typed product errors and inspectable lifecycle states.
4. Be implementable by a fake engine for tests.
5. Avoid coupling domain models or runtime lifecycle to Pingora.
6. Remain small enough for another engine to implement without changing domain contracts.

## 2. Placement

Implement under a bounded module such as `taiz::engine`, adapting to the actual source layout. Do not create a new crate solely for this package. Taiz owns the abstraction; WP-005 owns the Pingora adapter.

## 3. Scope

### 3.1 Engine descriptor

Provide a stable engine identifier, display name, optional engine version and optional adapter version. The stable identifier must not be derived from a Rust type name.

### 3.2 Capability model

Represent actual adapter capabilities, initially covering:
- HTTP/1.1, HTTP/2, HTTP/3;
- TLS termination and TLS passthrough;
- TCP and UDP proxying;
- graceful shutdown/draining;
- runtime snapshot replacement;
- listener reconfiguration.

Each capability must distinguish Supported, Unsupported and Conditional where appropriate. Conditional support needs typed, machine-readable constraints; display text alone is insufficient. This list is a roadmap baseline, not a claim that the first adapter supports every item. Report what the selected adapter build and configuration actually provide.

### 3.3 Capability requirements and negotiation

Represent Required and Optional requirements. Validation is deterministic:
- supported required capability: pass;
- unsupported required capability: typed incompatibility error;
- conditional required capability: pass only when its typed condition is satisfied by supplied context;
- optional unavailable capability: does not block startup.

Do not implement config-file parsing or user-facing policy here.

### 3.4 Engine lifecycle contract

Define a minimal product-owned API for:
- engine descriptor and capabilities;
- startup requirement validation;
- preparation against the current WP-003 `RuntimeHandle`;
- start after successful preparation;
- lifecycle-state inspection;
- graceful shutdown request.

Keep signatures aligned with actual Rust edition/MSRV and repository conventions. Do not add an async runtime solely for this trait. If async object-safe methods are truly necessary, submit a decision proposal comparing native async traits, boxed futures and a narrowly scoped helper dependency.

### 3.5 Lifecycle semantics

Represent preparation separately from running. Preparation failure must not report Prepared; start is permitted only after successful preparation; start failure must not report Running. Define repeated prepare/start/shutdown behavior explicitly. Shutdown request must not falsely imply that all connections have drained.

Do not implement OS listeners, task supervision or Pingora server operations here.

### 3.6 Typed errors

At minimum distinguish missing required capability, unmet conditional capability, invalid lifecycle transition, preparation failure, start failure, shutdown failure and engine-reported failure. Callers must not parse Display strings. Concrete engine error types must remain private to adapters. Retain a safe source only if compatible with project MSRV and error conventions.

### 3.7 Runtime boundary

The abstraction may consume `RuntimeHandle` during preparation. It must not redefine domain types, publish snapshots independently of `RuntimeStore`, create a competing source of truth, mutate snapshots, or expose synchronization internals. WP-003 remains the sole owner of snapshot publication.

## 4. Non-goals

No Pingora implementation (WP-005), HTTP request/response pipeline (WP-006), route execution, load balancing, listener model, TLS manager, cache/security/WASM/eBPF engines, config parser, admin API, IPC, multi-process support, UI, Marketplace or AI feature.

## 5. Constraints

- No Pingora, Tokio, Hyper or concrete engine types in public abstraction signatures.
- No engine-specific dependency in `taiz-domain`.
- Prefer std and existing workspace conventions.
- Do not expose locks, channels, executor details or trait-object internals.
- No speculative plugin registry or dynamic library loading.
- Capability negotiation must be deterministic and testable.

## 6. Acceptance criteria

1. Product-owned descriptor, capabilities, requirements and typed errors exist.
2. Lifecycle transitions and failure behavior are documented and tested.
3. A test-only fake engine implements the contract without a concrete proxy engine dependency.
4. Negotiation tests cover supported, unsupported, conditional and optional capabilities.
5. No Pingora/Tokio/Hyper types appear in public APIs.
6. `taiz-domain` remains independent of engine abstractions and adapter dependencies.
7. Runtime snapshot publication remains exclusively owned by WP-003.
8. Tests and workspace gates pass in CI.
9. Public API docs explain invariants and extension points.
10. Handoff evidence is complete and a reviewer accepts the package.
