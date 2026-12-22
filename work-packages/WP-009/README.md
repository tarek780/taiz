# WP-009 — Health & Resilience Engine
**Domain:** 01 — Proxy & Traffic Runtime
**Initial status:** Ready after prerequisite verification
**Acceptance:** Not Accepted

Purpose: implement independent health assessment and request-time resilience policy, integrating WP-007 candidates with WP-008 selection and WP-006 execution.

Read: SPEC.md, contracts/health-resilience-v1.md, TASK.md, TESTS.md, DEPENDENCY_REVIEW.md, STATUS.md, HANDOFF.md.

Ownership:
- WP-007: routes and configured upstream candidates.
- WP-008: backend selection algorithms.
- WP-009: active/passive health, eligibility, circuit breakers, retry/failover decisions, deadlines and retry budgets.
- WP-006: HTTP execution, body replay, response commit and forwarding.
- WP-010: DNS, TLS, sockets, connection and approved probe transport mechanics.
- WP-003: runtime snapshot publication/lifetime.
- WP-012: telemetry export; WP-009 must work if telemetry is unavailable.
- WP-005: Pingora adapter; no Pingora types in WP-009 public contracts.

Do not add dependencies or cross package boundaries without evidence and an approved Decision Proposal.
