# WP-018 — Taiz Extension Surface Inventory

**Date:** 2027-01-02  
**Status values:** `IMPLEMENTED` / `MVP` / `PLANNED` / `NOT_APPLICABLE` / `BLOCKED`

> No arbitrary percentage is claimed here; each actual Taiz subsystem is classified honestly based on verified code in the repository.

| # | Taiz Subsystem | Customization Scope | Status | Contract / Host Boundary | Target WP / Notes |
|---|---|---|---|---|---|
| 1 | Request lifecycle | Method code & path length inspection; allow/reject (`400..=599`) | **MVP** | `taiz_on_request_headers(i32, i32) -> i32` | `taiz-extensions-wasmtime` (`t06_t09_*`) |
| 2 | Headers (request/response) | Set safe non-hop-by-hop headers with CRLF/size/count validation | **MVP** | `taiz_host_v1::set_{request,response}_header` | Tested (`t06_t09_*`) |
| 3 | Observability (telemetry) | Emit redacted structured diagnostic events via `tracing` | **MVP** | `taiz_host_v1::log_emit` (`LogEmit` cap) | Host-enforced redaction/length bound |
| 4 | Discovery & Manifest | Strict TOML manifest, ABI v1 negotiation, SHA-256 digest pinning | **IMPLEMENTED** | `manifest::parse_manifest_toml` | Tested (`t01_t05_*`) |
| 5 | Resource governance | Memory cap, fuel budget, epoch deadline, concurrency limit | **IMPLEMENTED** | `ResourceLimits` + `WasmtimeRuntime` | Tested (`t11_t12_*`) |
| 6 | Lifecycle & reload | Atomic `ArcSwap` activation, LKG preservation, `unload_with_drain` | **IMPLEMENTED** | `WasmtimeRuntime::{load_and_activate, unload_with_drain}` | Tested (`t17_t20_*`) |
| 7 | Response lifecycle | Inspect status/headers/metadata after upstream response | **PLANNED** | `taiz:proxy/response` | Future ABI v2 |
| 8 | Routing | Route hints / bounded rewrite within host policy | **PLANNED** | `taiz:routing/policy` | Host retains final routing decision |
| 9 | Load balancing | Custom backend preference / scoring hint | **PLANNED** | `taiz:load-balancing/strategy` | Host enforces health/eligibility |
| 10 | LB feedback | Deliver latency/outcome feedback to stateful guest strategy | **PLANNED** | `taiz:load-balancing/feedback` | Future ABI v2 |
| 11 | Resilience | Retry/timeout/circuit hints within hard limits | **PLANNED** | `taiz:resilience/policy` | Host owns hard ceilings |
| 12 | Cache policy | Key/TTL/tag/cacheability hints | **PLANNED** | `taiz:cache/policy` | `taiz-cache` retains storage/locking |
| 13 | Authentication / AuthZ | Custom authn/authz policy decisions | **PLANNED** | `taiz:security/auth` | Requires WP-021 Security Engine |
| 14 | Rate limiting | Key/limit policy hints | **PLANNED** | `taiz:traffic/rate-limit` | Requires WP-022 Traffic Policies |
| 15 | Body inspection/transform | Bounded streaming body filter | **PLANNED** | `taiz:proxy/body` | Only after streaming backpressure proof |
| 16 | TLS policy | Certificate selection / SNI policy hints | **PLANNED** | `taiz:security/tls-policy` | Private keys strictly host-owned |
| 17 | Protocols / framing | Low-level HTTP/1.1, HTTP/2, HTTP/3, QUIC parsing | **NOT_APPLICABLE** | Protected in host | Guests may never mutate framing |
| 18 | Configuration | Extension-scoped typed non-secret config reads | **PLANNED** | `taiz:config/extension` | Secret values excluded |
| 19 | Admin lifecycle API | Remote enable/disable/status/reload over REST/gRPC | **PLANNED** | Control Plane | Scheduled for WP-025/026 |
| 20 | Named services | Call allowlisted Taiz services with deadlines | **PLANNED** | `taiz:services/resolver` | Default-deny |
| 21 | Background work | Bounded scheduled guest tasks | **PLANNED** | Separate contract | Must not run on hot path |
| 22 | Storage / KV | Extension-scoped tenant-isolated KV | **PLANNED** | `taiz:state/kv` | Quota-bounded |
| 23 | DNS | Resolver lookup capability (no raw sockets) | **PLANNED** | `taiz:services/resolver` | Zero raw sockets |
| 24 | Secrets | Named secret broker with least privilege | **PLANNED** | Host secret broker | Never exposed by default |
| 25 | Custom algorithms | Register strategy by ID inside host registry | **PLANNED** | Strategy registry | Separate from Wasmtime (`taiz-lb`/`taiz-cache` Rust traits exist today) |
