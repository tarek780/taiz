# WP-007 — Routing & Upstream Registry

**Status:** Ready for implementation after prerequisite verification  
**Domain:** 01 — Proxy & Traffic Runtime

## Purpose
Implement deterministic request-to-route matching and resolve the selected route's upstream group into product-owned backend candidates. This package connects the HTTP pipeline (WP-006) to the load-balancing layer (WP-008) without implementing load balancing itself.

## Read first
1. `SPEC.md`
2. `contracts/routing-upstream-v1.md`
3. `TASK.md`
4. `TESTS.md`
5. `STATUS.md`
6. `HANDOFF.md`

## Non-negotiable boundaries
- Domain models and their invariants remain owned by WP-002.
- Runtime publication and snapshot lifetime remain owned by WP-003.
- Pingora-specific request/session types remain inside the WP-005 adapter boundary.
- HTTP request execution remains owned by WP-006.
- Backend selection remains owned by WP-008.
- Health and resilience eligibility remain owned by WP-009.
- DNS resolution and connection/TLS mechanics must not be silently implemented here.
- No new crate or dependency unless justified by a Decision Proposal and dependency review.

## Acceptance
WP-007 is accepted only when all prerequisites are verified, tests pass, the public API boundary is reviewed, and the handoff is complete. A green test suite alone does not automatically mark the package Accepted.
