# WP-008 — Load Balancing Engine

**Domain:** 01 — Proxy & Traffic Runtime  
**Initial status:** Ready for implementation after prerequisite verification  
**Acceptance:** Not Accepted

## Purpose
Select one backend from the immutable candidate set produced by WP-007 using a product-owned, extensible algorithm interface. Keep selection independent from Pingora and health/resilience policy.

## Read first
1. SPEC.md
2. contracts/load-balancing-v1.md
3. TASK.md
4. TESTS.md
5. DEPENDENCY_REVIEW.md
6. STATUS.md
7. HANDOFF.md

## Boundaries
- WP-007 owns route matching and upstream candidate resolution.
- WP-008 owns backend selection and algorithm implementations.
- WP-009 owns health, circuit breakers, retry, failover, and resilience eligibility.
- WP-010 owns DNS, connections, TLS, and connection mechanics.
- WP-006 owns HTTP request execution and response forwarding.
- WP-005 owns Pingora integration; no Pingora types in WP-008 public contracts.
- No new dependency or broad framework without evidence and a Decision Proposal.

A passing test suite is necessary but not sufficient for acceptance.
