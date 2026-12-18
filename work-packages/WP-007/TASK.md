# WP-007 Implementation Task

## Objective
Implement deterministic route matching and upstream-group candidate resolution over the request-pinned immutable runtime snapshot.

## Before coding
- [ ] Inspect the actual workspace, current branch, lockfile, and WP-001..WP-006 status.
- [ ] Verify WP-002 domain-v1/error-model-v1 APIs and WP-003 RuntimeHandle/snapshot API from source.
- [ ] Verify WP-006 routing-input integration seam.
- [ ] Verify WP-008 expected candidate-set input contract if already available; otherwise use the contract in `contracts/routing-upstream-v1.md` as a proposal, not an assumed accepted API.
- [ ] Record exact Pingora version only to confirm it is absent from this package's public API.
- [ ] Record blockers; do not recreate or guess missing modules.

## Implementation steps
1. Review and map existing types; reuse them instead of duplicating IDs, routes, groups, or endpoints.
2. Resolve any underspecified path-prefix semantics through a Decision Proposal before coding.
3. Define minimal engine-neutral routing input.
4. Define typed `RouteDecision` and `UpstreamCandidates` results.
5. Implement route matching with explicit precedence and no incidental tie-breaking.
6. Implement group resolution using the same pinned snapshot.
7. Define deterministic backend candidate ordering based on the accepted domain contract.
8. Add error mapping using WP-002 error model.
9. Integrate WP-006 -> WP-007 -> WP-008 through narrow interfaces.
10. Add tests from `TESTS.md`.
11. Benchmark simple matching at representative route counts; optimize only with evidence.
12. Run all workspace gates and complete handoff.

## File ownership
Own only the routing/upstream-registry implementation and its focused tests/contracts. Likely locations must be discovered from the existing workspace; do not impose a new crate or move files without approval.

Do not modify:
- WP-002 domain model semantics without Decision Proposal;
- WP-003 runtime publication implementation;
- WP-005 Pingora adapter internals;
- WP-006 HTTP pipeline internals beyond a reviewed integration seam;
- WP-008 load-balancing implementation.

## Required handoff
List changed files, public API changes, decisions, commands and exact outcomes, test coverage, benchmarks, limitations, and any follow-up work. Mark `Accepted` only after reviewer approval.
