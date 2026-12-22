# ADR-006 Proposal — Path-prefix matching, authority normalization, candidate ordering, and WP-007/WP-008 seams

- **Status:** Accepted (approved by project owner on 2026-12-20)
- **Work package:** WP-007 — Routing & Upstream Registry (clarifying WP-002 `domain-v1` and WP-006 -> WP-007 -> WP-008 interfaces)

## Context & exact ambiguities found

1. **Path-prefix segment-boundary semantics (`domain-v1`)**:
   `crates/taiz-domain/src/route.rs` (`PathPrefix`) defines syntax validation (non-empty, starts with `'/'`, no `"//"`, case-sensitive, trailing-slash-sensitive, verbatim without percent-decoding), and `Route::compare_precedence` defines precedence ordering. However, `domain-v1` did not specify runtime matching behavior—specifically whether `"/api"` matches `"/apix"` or enforces a segment boundary, nor how verbatim request paths containing `"//"` behave.
2. **Request authority normalization (WP-006 -> WP-007)**:
   `taiz::pipeline::RequestDescription::authority()` preserves the HTTP authority string (for example `"Api.Example.COM:8080"`, `"[::1]:8443"`, `"example.com."`), whereas `taiz_domain::Route::host()` holds `Option<taiz_domain::Host>` (no port, unbracketed IPv6, lowercase DNS with trailing root dot stripped).
3. **Upstream candidate ordering (`UpstreamCandidates`)**:
   `taiz_domain::UpstreamGroup::backends()` retains construction slice order, whereas `WP-007` requires candidate order to be stable across repeated runs and independent of construction order where canonical ordering applies.
4. **WP-007 -> WP-008 candidate consumption seam**:
   WP-008 does not yet exist in the repository (`work-packages/WP-008` absent); `WP-007` requires a minimal typed, Pingora-free seam between candidate resolution and backend selection without implementing load balancing in WP-007.

## Options considered

1. **Path-prefix matching**:
   - *Option A (Selected)*: Verbatim byte-prefix comparison with segment boundaries via `PathPrefix::matches_path(&self, request_path: &str) -> bool` in `taiz-domain`:
     - Non-`'/'`-prefixed paths return `false`.
     - Prefix `"/"` matches any path starting with `'/'`.
     - Prefix ending in `'/'` (e.g. `"/api/"`) matches if `request_path.starts_with(prefix)` (never `"/api"`, preserving trailing-slash significance).
     - Prefix not ending in `'/'` (e.g. `"/api"`) matches iff `request_path == prefix` OR `request_path.as_bytes().get(prefix.len()) == Some(&b'/')` (so `"/api"` matches `"/api"`, `"/api/"`, `"/api/v1"`, `"/api//v1"`, and **never** `"/apix"`).
     - No case folding, no percent-decoding (`%2f` != `/`), and no `//` or dot-segment collapsing.
   - *Option B*: Raw byte `starts_with` without segment boundary (`"/api"` matches `"/apix"`). Rejected as unsafe for HTTP reverse-proxy prefix routing.
2. **Authority normalization**:
   - Strip optional `:port` (validating `1..=65535` via `taiz_domain::Port`) and `[ipv6]` brackets before parsing `taiz_domain::Host::parse`, matching `Route::host()` cleanly without DNS lookup. Reject malformed host/port syntax with `RoutingError::InvalidInput`.
3. **Canonical candidate ordering**:
   - Keep `taiz_domain::UpstreamGroup::backends()` unchanged; construct `taiz::routing::UpstreamCandidates` sorted canonically by `BackendId` ascending (`Ord` already implemented in `taiz-domain`), preserving duplicate endpoints across distinct `BackendId`s.
4. **Matching algorithm**:
   - Start with deterministic ordered scan over `DomainSnapshot::routes()` (already sorted by `Route::compare_precedence` at snapshot construction) with no new indexing dependency; verify at runtime that equal `(host, path_prefix)` conflict ties fail with `RoutingError::AmbiguousSnapshot`. Measure `10`–`5000` routes before proposing any trie/index crate.
5. **WP-007 -> WP-008 seam**:
   - Define `taiz::routing::BackendSelector` and `taiz::routing::RoutedDispatcher` (implementing `taiz::pipeline::RequestDispatcher`) inside `taiz::routing`, explicitly documented as proposed for WP-008 adoption without implementing LB algorithms in WP-007.

## Compatibility, performance & dependency impact

- Additive method `PathPrefix::matches_path(&self, request_path: &str) -> bool` in `crates/taiz-domain/src/route.rs` preserves 100% backwards compatibility with existing `taiz-domain` callers.
- Zero new workspace dependencies; zero `unsafe` code; zero Pingora/Tokio/Hyper types in `taiz::routing` or `taiz-domain`.
- Zero allocations on `SnapshotRouter::match_route` hot path (except cloning matched `RouteId`/`UpstreamGroupId` `Arc<str>`s on decision); `UpstreamCandidates` collects sorted `BackendCandidate` handles once per resolved request.

## Tests & rollback plan

- Compatibility tests in `crates/taiz-domain/tests/domain_contracts.rs` verify segment boundary, trailing slash, repeated slash (`//`), percent-encoding, and case sensitivity.
- Integration tests in `crates/taiz/tests/routing_upstream.rs` verify precedence, authority normalization, canonical candidate stability, generation isolation, boundary checks, WP-006 -> WP-007 -> fake WP-008 end-to-end integration, and route-count timing measurements.
- Rollback: revert `PathPrefix::matches_path` and `pub mod routing;` without disturbing WP-001..WP-006.
