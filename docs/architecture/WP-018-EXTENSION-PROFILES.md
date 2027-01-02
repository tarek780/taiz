# WP-018 — Extension Runtime Profiles

**Date:** 2027-01-02

| Profile | Status | Allowed Capabilities | WASI Access | Hot Path Allowed | Default Ceilings |
|---|---|---|---|---|---|
| **`taiz-policy`** | **Active (MVP)** | `log_emit`, `set_request_header`, `set_response_header` | **None** | Yes (bounded) | `16 MiB` mem, `1M` fuel, `50ms` deadline, `32` concurrent |
| **`taiz-compute`** | Planned | `log_emit` only (pure CPU) | **None** | Yes (strict fuel) | Tighter fuel/deadline budgets |
| **`taiz-algorithm`** | Planned | Scoring/policy DTOs only | **None** | Yes (strict budget) | No OS I/O |
| **`taiz-content`** | Planned | Bounded body inspect/transform | **None** | Only after streaming backpressure proof | Bounded chunk/memory caps |
| **`taiz-service`** | Planned | Named host services (DNS/KV) | **None** (host brokered) | Caution (latency) | Per-service allowlist + deadline |
| **`taiz-io-restricted`** | Deferred | Narrow preopens only when justified | Restricted Preview 2 | No | Explicit opt-in only |

**Hard prohibitions across ALL profiles:** no raw sockets, no arbitrary filesystem/env/process access, no guest threads, no TLS private keys, no native `.so` plugins, and no bypassing host auth or hard limits.
