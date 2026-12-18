# Routing & Upstream Resolution Contract v1

**Owner:** Taiz product domain (`crates/taiz/src/routing/`, subordinate to `crates/taiz-domain` `domain-v1` and `error-model-v1`)  
**Status:** Implemented (`ADR-006`) — Review Required (`BackendSelector` proposed for WP-008 adoption)

## 1. Input (`taiz::routing::RoutingInput`)
`RoutingInput` is engine-neutral and contains:
- validated `HttpMethod` (from `taiz_domain`);
- normalized `Option<Host>` and optional validated `Option<Port>` parsed from request authority (`host`, `host:port`, `[ipv6]`, `[ipv6]:port`, ASCII lowercase DNS with trailing root dot stripped; zero DNS lookups);
- verbatim request `path` (must start with `'/'`, non-empty, no ASCII control/whitespace/`?`/`#`/`\\`; repeated slashes `//` and percent-encodings are preserved verbatim);
- pinned `RuntimeHandle` (`taiz::runtime::RuntimeHandle`).

`RoutingInput::from_request(&RequestDescription, &RuntimeHandle)` enforces `request.generation() == runtime.generation()` (`RoutingError::GenerationMismatch` otherwise). Contains zero Pingora, Hyper, or Tokio types.

## 2. Route decision (`RouteDecision`, `RouteMatchOutcome`)
`RouteMatcher::match_route(&RoutingInput) -> Result<RouteMatchOutcome, RoutingError>` yields:
- `RouteMatchOutcome::Matched(RouteDecision)` with `route_id: RouteId`, `upstream_group_id: UpstreamGroupId`, and `generation: RuntimeGeneration`;
- `RouteMatchOutcome::NoRoute { generation }` when no route matches (never a panic or implicit fallback).

## 3. Matching & precedence
Evaluates `input.runtime().snapshot().routes()` (sorted deterministically at snapshot construction by `Route::compare_precedence`):
1. specific host before any-host;
2. longer path prefix byte length before shorter;
3. explicit method restriction before method-agnostic;
4. deterministic canonical tie-breakers.

Path matching delegates directly to `taiz_domain::PathPrefix::matches_path(input.path())` (`domain-v1` / `ADR-006`): verbatim byte comparison, case-sensitive, trailing-slash-sensitive, segment-boundary enforced (`/` matches `/...`, `/api/` matches `/api/...`, `/api` matches `/api` or `/api/...` and never `/apix`). Equal-precedence conflicts yield `RoutingError::AmbiguousSnapshot`.

## 4. Upstream candidates (`UpstreamCandidates`, `BackendCandidate`)
`UpstreamRegistry::resolve_group(group_id, runtime)` and `resolve_for_decision(&decision, runtime)` return `UpstreamCandidates`:
- immutable `Arc<[BackendCandidate]>` retaining each `BackendId` and `UpstreamEndpoint`;
- sorted canonically by ascending `BackendId` (`ADR-006`), independent of input slice order and never relying on `HashMap` order;
- preserves duplicate endpoints when `BackendId` values differ;
- missing group -> `RoutingError::MissingUpstreamGroup`; empty/invalid group -> `RoutingError::InvalidUpstreamGroup`; cross-generation decision -> `RoutingError::GenerationMismatch`.

## 5. Snapshot consistency & WP-006/WP-008 seams
- `SnapshotRouter::resolve(&RoutingInput)` runs route matching and upstream resolution against the single `input.runtime()` handle without re-acquiring `RuntimeStore`.
- Proposed WP-008 seam: `BackendSelector::select(&RouteDecision, &UpstreamCandidates) -> Result<BackendCandidate, RoutingError>`.
- WP-006 bridge: `RoutedDispatcher<S>` implements `taiz::pipeline::RequestDispatcher` (`ADR-005`), converting `RequestDescription` + `RuntimeHandle` -> `RoutingInput` -> `SnapshotRouter::resolve` -> `BackendSelector::select` -> `DispatchPlan`.

## 6. Ownership boundaries
- `taiz-domain` (WP-002) owns `Route`, `PathPrefix::matches_path`, `Host`, `UpstreamGroup`, `DomainSnapshot`.
- `taiz::runtime` (WP-003) owns `RuntimeStore` / `RuntimeHandle`.
- `taiz::pipeline` (WP-006) owns `RequestDescription`, `RequestDispatcher`, `DispatchPlan`, `PipelineError`.
- `taiz::routing` (WP-007) owns matching, group candidate resolution, and `RoutedDispatcher`.
- WP-008 owns load-balancing `BackendSelector` implementations; WP-009 owns health/resilience; WP-010 owns TLS/connection pooling.
