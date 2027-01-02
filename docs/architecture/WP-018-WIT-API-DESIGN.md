# WP-018 — WIT API Design (v2 Roadmap)

**Date:** 2027-01-02  
**Active MVP ABI:** Core Wasm ABI v1 (`taiz_abi_version`, `taiz_on_request_headers`, `taiz_host_v1::*`).  
**Planned Component Model Package:** [`crates/taiz-extensions-wasmtime/wit/taiz-extension-v1.wit`](../../crates/taiz-extensions-wasmtime/wit/taiz-extension-v1.wit) (`package taiz:extension@0.1.0`).

## Planned WIT Domains

| WIT Package | Status | Responsibility |
|---|---|---|
| `taiz:extension/types` | Drafted (`.wit`) | Shared `header`, `policy-error`, `decision` types. |
| `taiz:extension/host-headers` | Drafted (`.wit`) | Capability-gated request/response header mutations. |
| `taiz:extension/host-telemetry` | Drafted (`.wit`) | Redacted bounded diagnostic events. |
| `taiz:routing/policy` | Planned | Route hints validated by host `SnapshotRouter`. |
| `taiz:load-balancing/strategy` | Planned | Custom backend scoring hints within host eligibility. |
| `taiz:cache/policy` | Planned | Key/TTL/cacheability hints (host retains storage). |
| `taiz:resilience/policy` | Planned | Retry/timeout hints within hard host ceilings. |
| `taiz:security/auth` | Planned (`WP-021`) | AuthN/AuthZ policy decisions. |
| `taiz:traffic/rate-limit` | Planned (`WP-022`) | Key/limit policy (host owns atomic counters). |
| `taiz:services/resolver` | Planned | Allowlisted DNS lookup without raw sockets. |
| `taiz:state/kv` | Planned | Quota-bounded tenant-isolated KV store. |

Every interface must carry explicit typed errors, semver versioning, bounded payload sizes, per-call capability checks, and no raw host pointers or Pingora types.
