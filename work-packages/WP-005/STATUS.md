# WP-005 Status

**Status: Accepted** (implemented, verified locally on 2026-12-18, and accepted by project owner before WP-006)

Prerequisites verified against repository files before implementation:
- Base commit: `5675562` (`main`) + local accepted WP-002/003/004 working tree.

| Gate | Assessment | Evidence |
|---|---|---|
| WP-001 | Accepted | `work-packages/WP-001/STATUS.md`, `IMPLEMENTATION_STATUS.md` |
| WP-002 | Accepted | `work-packages/WP-002/STATUS.md`, `7` contract tests + `1` doctest passing |
| WP-003 | Accepted | `work-packages/WP-003/STATUS.md`, `6` runtime lifecycle integration tests + `2` unit tests passing |
| WP-004 | Accepted | `work-packages/WP-004/STATUS.md`, `4` engine abstraction tests + `5` joint integration tests passing |
| WP-005 | Accepted | `taiz::engine::pingora` implemented with `pingora =0.9.1` (`features = ["proxy"]`); all `35` workspace tests pass; accepted by project owner 2026-12-18 |

## Progress

- [x] Prerequisites verified
- [x] Pingora version/features selected (`pingora = "=0.9.1"`, `features = ["proxy"]`, no TLS provider)
- [x] Dependency/license review completed (`DEPENDENCY_REVIEW.md` and `DEPENDENCY_REGISTRY.md`)
- [x] Adapter implemented (`crates/taiz/src/engine/pingora/{mod,config}.rs`)
- [x] Lifecycle bridge verified (`SmokeServiceHost`, `AdapterShutdownWatch`, dedicated owner thread)
- [x] Capability matrix verified (`Http11` Supported; all others Unsupported in WP-005)
- [x] HTTP smoke test passes (`live_http11_smoke_proxy_and_clean_shutdown`, `live_http11_upstream_connection_failure_returns_502`)
- [x] Workspace gates pass (`fmt`, `clippy`, `test`, `check`, `doc`)
- [ ] CI passes (remote GitHub Actions run pending push)
- [ ] Review accepted
