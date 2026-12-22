# WP-008 Implementation Task

## Objective
Build a product-owned extensible load-balancing engine that selects one backend from WP-007's candidate set.

## Before coding
- [ ] Inspect actual workspace, branch, lockfile, and WP-001..WP-007 statuses.
- [ ] Read accepted WP-007 candidate contract and actual types.
- [ ] Read WP-003 generation/snapshot lifetime semantics.
- [ ] Verify configuration representation; do not introduce a config parser.
- [ ] Review the planned WP-009 eligibility seam without implementing health/resilience.
- [ ] Record missing contracts as blockers instead of guessing.

## Implementation steps
1. Reuse existing BackendId, endpoint, candidate, and generation types.
2. Propose and review the minimal algorithm contract.
3. Define typed algorithm IDs and validated configuration.
4. Define state ownership and generation/candidate-set identity behavior.
5. Implement Round Robin.
6. Implement Weighted Round Robin with documented weight semantics.
7. Implement Random with an injectable deterministic source.
8. Implement a static registry/factory; avoid dynamic plugin loading.
9. Define typed selection results and errors.
10. Add shared conformance and focused tests.
11. Add WP-007 -> WP-008 integration tests and WP-009 eligibility seam if its contract exists.
12. Benchmark representative candidate counts/concurrency; optimize only with evidence.
13. Run workspace gates and complete handoff.

## File ownership
Discover existing workspace layout first. Own only load-balancing contracts, implementations, and focused tests.

Do not modify WP-002 domain semantics, WP-003 runtime publication, WP-005 adapter internals, WP-006 HTTP pipeline, WP-007 routing/candidate construction, or WP-009 health/resilience behavior without an approved Decision Proposal.

## Handoff
Report changed files, APIs, algorithm semantics, state ownership, generation behavior, exact commands/results, tests, benchmark methodology/results, dependency/license review, limitations, and follow-up work.
