# Taiz — Work Packages 001–020

**Document set:** Planning baseline  
**Important:** This index is a roadmap, not proof of implementation or acceptance. Every WP status must be reconciled with repository evidence, CI results, tests, and review records.

## Product architecture

Taiz is a Rust-first, cloud-native programmable reverse proxy / API gateway and traffic-management platform.

```text
External UIs / CLI / Automation
              |
          SDKs
              |
      Management API
              |
        Control Plane
              |
      Runtime Generations
              |
       Data Plane / Proxy
              |
      Pingora Engine Adapter
```

- Pingora is the initial proxy engine, not the owner of Taiz's product architecture.
- LB and Resilience remain engine-neutral and independently structured.
- The Control Plane and Data Plane are logically separated in the MVP; a single OS process is acceptable initially.
- The UI is not part of core implementation. WP-020 defines how independent UIs integrate.
- No AI feature is to be included in the Taiz product.
- Prefer mature, proven libraries and avoid reimplementing existing capabilities without an ADR.
- Keep performance-sensitive data-plane code Rust-first.
- Linux is the initial primary platform; document other platform limitations.

## Work package index

| ID | Work package | Main dependency / gate |
|---|---|---|
| WP-001 | Project Foundation | First |
| WP-002 | Domain Models & Contracts | WP-001 |
| WP-003 | Runtime Lifecycle | WP-002 |
| WP-004 | Proxy Engine Abstraction | WP-002, WP-003 |
| WP-005 | Pingora Integration | WP-003, WP-004 |
| WP-006 | HTTP Proxy Pipeline | WP-002–005 |
| WP-007 | Routing & Upstream Registry | WP-002, WP-003, WP-006 |
| WP-008 | Load Balancing Refactoring & Hardening | WP-003–007 |
| WP-009 | Resilience Refactoring & Hardening | WP-003, WP-005–008 |
| WP-009-O | Observability & Error Handling Foundation | WP-002, WP-003, WP-005–009 |
| WP-010 | Connection & Network Management | WP-008, WP-009, WP-009-O |
| WP-011 | Runtime Configuration & Hot Reload | WP-003, WP-006–010 |
| WP-012 | Full Observability | WP-009-O and runtime integration |
| WP-013 | Integration & Production Validation | Required predecessor WPs |
| WP-014 | Management Control Plane API | WP-002, WP-003, WP-011–013 |
| WP-015 | SDK Architecture & Rust SDK | WP-014 |
| WP-016 | TypeScript SDK | WP-014, WP-015 |
| WP-017 | Authentication, RBAC & Audit | WP-014 |
| WP-018 | Events & Management Streaming API | WP-014, WP-017 |
| WP-019 | CLI Management Client | WP-014, WP-017; WP-015 recommended |
| WP-020 | UI Developer Platform & Integration Contracts | WP-014–018 |

Dependencies are conceptual gates. A WP may have additional technical prerequisites discovered during repository inspection. Do not bypass a gate without a documented decision.

## Required status vocabulary

- **Not Started**
- **Ready**
- **In Progress**
- **Review Required**
- **Accepted**
- **Blocked**

Do not mark a WP Accepted solely because code exists or a single command passed. Acceptance requires its stated criteria, actual test evidence, documentation, and review.

## Global engineering rules

1. Inspect the actual repository before changing code.
2. Reuse Pingora and mature Rust projects where suitable.
3. Check versions, API compatibility, maintenance, features, licenses, and transitive dependencies.
4. Record dependencies in `DEPENDENCY_REGISTRY.md`.
5. Any decision to reimplement a mature capability requires an ADR explaining alternatives, reasons, performance, costs, risks, and tests.
6. Keep engine-specific types inside adapters.
7. Keep Domain contracts independent from infrastructure.
8. Do not create crates solely for cosmetic separation; create them for ownership, dependency, testing, or release boundaries.
9. Use `tracing` for instrumentation; configure subscribers/exporters at composition roots.
10. Telemetry must not be a correctness dependency of the Data Plane.
11. Preserve typed errors and source chains.
12. Bound queues, buffers, concurrency, and resource usage.
13. Define cancellation, deadlines, and shutdown behavior.
14. Do not promise universal hot reload; classify each resource as reloadable, staged, or restart-required.
15. Keep config reference docs close to provider/config implementations and expose docs.rs documentation.
16. No AI runtime feature in the product.
17. Do not implement the official UI in core; provide public APIs and SDKs.

## Cross-cutting architecture ownership

| Concern | Owner |
|---|---|
| Domain identifiers and stable contracts | WP-002 |
| Runtime snapshots and publication | WP-003 |
| Engine-neutral proxy boundary | WP-004 |
| Pingora-specific integration | WP-005 |
| HTTP request lifecycle | WP-006 |
| Route matching and candidate resolution | WP-007 |
| Backend selection | WP-008 |
| Health, circuit, retry, failover, admission resilience | WP-009 |
| Error/tracing/metrics foundation | WP-009-O |
| DNS, connection pools, TLS transport, sockets | WP-010 |
| Config parsing, validation, reload and rollback orchestration | WP-011 |
| Full telemetry export and operations | WP-012 |
| End-to-end production validation | WP-013 |
| Public management boundary | WP-014 |
| Rust client | WP-015 |
| TypeScript client | WP-016 |
| AuthN/AuthZ/RBAC/Audit | WP-017 |
| Management events and streaming | WP-018 |
| CLI client | WP-019 |
| UI developer integration contracts | WP-020 |

## Deferred future work beyond WP-020

These are not silently included in the 001–020 plan and need their own scoped WPs/ADRs:

- Cache Engine: Pingora cache components and mature Rust options first; memory/disk/custom providers and external tiers only with defined consistency semantics.
- Security Engine: authentication integration, authorization policies, WAF integrations, and security controls.
- Protocol expansion: HTTP/2 validation/expansion, HTTP/3 adapter evaluation (e.g. Quinn/h3 only if suitable), gRPC, WebSocket, TCP and UDP pipelines.
- Advanced Traffic Management: traffic splitting, mirroring, shaping, sticky policies, latency-aware and adaptive traffic behavior.
- Wasmtime-based WASM extensibility: sandbox, fuel, memory, time, cancellation, ABI, host permissions, quotas, and failure isolation.
- Kubernetes Gateway API integration and controllers.
- Docker integration.
- Multi-process runtime, supervisor, IPC, graceful replacement.
- Cluster management and centralized/decentralized operating modes.
- Packaging, upgrades, recovery, and enterprise operational capabilities.
- Advanced networking/eBPF/XDP/TC features.

Each future scope must identify ownership, dependencies, security model, compatibility, tests, and whether it is core or optional.

## Release gate

WP-013 must produce an evidence-based readiness report. WP-014 and later management features should build on stable domain/runtime/config contracts, not bypass them. Any change to this roadmap must be recorded in the repository and reflected in this index.
