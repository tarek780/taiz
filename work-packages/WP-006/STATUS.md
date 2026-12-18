# WP-006 Status

**Status: Accepted** (implemented, verified locally on 2026-12-18, and accepted by project owner before WP-007)

## Prerequisite evidence

| Prerequisite | Status | Evidence / commit |
|---|---|---|
| WP-001 | Accepted | `work-packages/WP-001/STATUS.md`, `IMPLEMENTATION_STATUS.md` |
| WP-002 | Accepted | `work-packages/WP-002/STATUS.md`, `crates/taiz-domain` (`7` contract tests + `1` doctest passing) |
| WP-003 | Accepted | `work-packages/WP-003/STATUS.md`, `taiz::runtime` (`6` lifecycle tests + `2` unit tests passing) |
| WP-004 | Accepted | `work-packages/WP-004/STATUS.md`, `taiz::engine` (`4` contract tests + `5` joint integration tests passing) |
| WP-005 | Accepted | Approved by project owner on 2026-12-18; `work-packages/WP-005/STATUS.md`, `taiz::engine::pingora` (`6` adapter tests + `1` unit test passing) |

## Implementation status

- [x] Actual Pingora hook order documented (`contracts/http-pipeline-v1.md`).
- [x] Request context/runtime lease implemented (`crates/taiz/src/pipeline/context.rs`).
- [x] Engine-neutral dispatch seam approved (`ADR-005`) and implemented (`crates/taiz/src/pipeline/dispatch.rs`).
- [x] Request forwarding and body streaming implemented (`crates/taiz/src/engine/pingora/mod.rs`).
- [x] Response forwarding and body streaming implemented (`crates/taiz/src/engine/pingora/mod.rs`).
- [x] Error/cancellation handling implemented (`crates/taiz/src/pipeline/error.rs` & `PipelineProxy`).
- [x] Tests passed (`crates/taiz/tests/http_pipeline.rs`, `6` comprehensive tests).
- [x] Workspace gates passed (`fmt`, `clippy`, `test`, `check`, `doc`).
- [ ] Linux CI passed (remote GitHub Actions run pending push).
- [x] Public API boundary reviewed (no Pingora/Tokio/Hyper types in `taiz::pipeline`).
- [x] Handoff completed (`HANDOFF.md`).

## Current status

Accepted by project owner on 2026-12-18; ready for WP-007.
