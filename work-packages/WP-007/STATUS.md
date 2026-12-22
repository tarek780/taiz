# WP-007 Status

**Status: Accepted** (implemented, verified locally on 2026-12-18, and accepted by project owner on 2026-12-20 before WP-008)  
**Acceptance:** Accepted

## Prerequisite checklist
- [x] WP-001 accepted in repository.
- [x] WP-002 accepted; `domain-v1` (`PathPrefix::matches_path` clarified via `ADR-006`) and `error-model-v1` confirmed.
- [x] WP-003 accepted; `RuntimeHandle::snapshot()` / `RuntimeStore` API confirmed.
- [x] WP-004 accepted; engine-neutral boundaries confirmed.
- [x] WP-005 accepted; adapter public API boundary confirmed.
- [x] WP-006 accepted on 2026-12-18; `taiz::pipeline` (`RequestDescription`, `RequestDispatcher`, `DispatchPlan`) confirmed.
- [x] WP-008 candidate seam reviewed against `contracts/routing-upstream-v1.md` (`BackendSelector` explicitly documented as proposed for WP-008 adoption).

## Progress
- [x] Repository inspection completed.
- [x] Contract mapping completed (`crates/taiz-domain`, `taiz::runtime`, `taiz::pipeline`).
- [x] Path-prefix, authority normalization, and canonical candidate ordering Decision Proposal submitted (`ADR-006`, `WP-002/contracts/domain-v1.md` updated).
- [x] Matcher implemented (`SnapshotRouter` / `RouteMatcher` in `crates/taiz/src/routing/`).
- [x] Upstream resolver implemented (`SnapshotRouter` / `UpstreamRegistry` in `crates/taiz/src/routing/`).
- [x] WP-006/WP-008 seams implemented (`RoutedDispatcher`, proposed `BackendSelector`).
- [x] Unit, contract, integration, and live Pingora tests passed (`crates/taiz/tests/routing_upstream.rs` + `taiz-domain/tests/domain_contracts.rs`).
- [x] Workspace quality gates passed (`fmt`, `clippy`, `test`, `check`, `doc`).
- [x] API/architecture boundary review passed (zero Pingora/Hyper/Tokio/unsafe/`unwrap`/`expect` in `crates/taiz/src/routing/`).
- [x] Handoff completed (`HANDOFF.md`).

## Status rules
Use only: Not Started / Ready / In Progress / Review Required / Accepted / Blocked.

Do not mark Accepted merely because tests pass. Acceptance requires prerequisite verification, contract compliance, successful quality gates, and reviewer approval.
