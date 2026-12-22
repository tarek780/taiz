# WP-009 Implementation Task

## Before coding
- [ ] Inspect workspace, branch, lockfile and WP-001..WP-008 statuses.
- [ ] Verify WP-007 candidate and WP-008 eligibility/selection contracts.
- [ ] Verify WP-003 snapshot/generation API.
- [ ] Verify WP-006 replay, idempotency, response-commit, cancellation and deadline capabilities.
- [ ] Verify WP-010 connection/probe transport ownership.
- [ ] Verify WP-012 bounded telemetry seam, if present.
- [ ] Record missing contracts as blockers.

## Implementation
1. Reuse existing domain IDs, errors, config and runtime types.
2. Define separate health and circuit-breaker state machines.
3. Define passive outcome classification and cancellation exclusions.
4. Define active probe contract and bounded scheduler; defer transport if WP-010 seam is absent.
5. Define generation/epoch-safe state identity and cleanup.
6. Implement eligibility filtering and WP-009 -> WP-008 integration.
7. Implement circuit admission/outcome recording.
8. Define retry classification, replay-safety, deadlines and max-attempt decisions.
9. Implement bounded retry budget and deterministic backoff/jitter abstraction.
10. Integrate execution with WP-006 only where actual capabilities allow.
11. Add all tests in TESTS.md, including concurrency and stale-result races.
12. Run workspace gates and complete handoff.

## File ownership
Own health/resilience contracts, state machines, policy decisions and focused tests. Do not modify WP-002 invariants, WP-003 publication, WP-005 adapter, WP-006 forwarding, WP-007 routing, WP-008 selection, WP-010 connection mechanics or WP-012 exporter without an approved Decision Proposal.

## Handoff
Report changed files, public contracts, state machines, defaults, integration points, exact commands/results, concurrency tests, dependency/license review, deferred work and limitations.
