# Domain Contract v1

Status: Implemented in `crates/taiz-domain` (`taiz_domain`, re-exported as `taiz::domain`) — awaiting WP-002 review.

## Crate boundary

- Domain crate: `crates/taiz-domain` (`taiz-domain` v0.1.0).
- Zero third-party dependencies (`std` only); no Pingora, Tokio, Hyper, socket runtime, DNS resolution, or configuration-file parsing.

## Identifiers

Distinct strongly-typed newtypes backed by `Arc<str>`:
- `RouteId`
- `UpstreamGroupId`
- `BackendId`
- `ListenerId`

Rules enforced by `::new`, `FromStr`, `TryFrom<&str>`, and `TryFrom<String>`:
- Non-empty ASCII string, `1..=128` bytes.
- Must start with an ASCII alphanumeric character (`A-Z`, `a-z`, `0-9`).
- Remaining characters may be ASCII alphanumeric, `.`, `_`, or `-`.
- Must not contain consecutive dots (`..`).
- Case-sensitive; not interchangeable across identifier types at compile time.

## Runtime generation

`RuntimeGeneration` (`Copy`, `Eq`, `Ord`, `Hash`, `Display`):
- Immutable non-negative `u64` counter (`RuntimeGeneration::INITIAL = 0`).
- `RuntimeGeneration::next(self) -> Option<Self>` uses checked addition (`None` on `u64::MAX`).
- Identifies a complete runtime configuration snapshot; does not publish or manage it.

## Host (`Host` & `DnsName`)

`Host` is an enum over:
- `Host::Ipv4(std::net::Ipv4Addr)`
- `Host::Ipv6(std::net::Ipv6Addr)`
- `Host::Dns(DnsName)`

Rules enforced by `Host::parse` and `DnsName::parse` (syntax only; no DNS lookup):
- IPv4 literals are parsed via `Ipv4Addr::from_str`.
- IPv6 literals are parsed unbracketed via `Ipv6Addr::from_str` (e.g. `::1`, `2001:db8::1`).
- DNS names:
  - A single trailing root dot (`.`) is stripped (`Api.Example.COM.` -> `api.example.com`).
  - Empty strings, `"."`, leading `.`, consecutive `..`, and multiple trailing `..` are rejected.
  - Normalized length (without trailing dot) is `1..=253` bytes.
  - Each label is `1..=63` bytes, starts and ends with ASCII alphanumeric, and contains only ASCII alphanumeric or `-`.
  - The rightmost label must not be all-numeric (prevents malformed IPv4 literals such as `999.0.0.1` or `127.0.0.1.` from parsing as DNS names).
  - Normalized to ASCII lowercase.
  - ASCII LDH / A-labels only; internationalized domain names (IDNA / U-label Punycode conversion) are not automatically performed in `domain-v1`.

## Port

`Port` wraps `std::num::NonZeroU16`:
- Inclusive range `1..=65535`; `0` is rejected (`Port::new(0)` and `Port::from_str("0")`).
- Constants: `Port::HTTP_DEFAULT` (`80`), `Port::HTTPS_DEFAULT` (`443`).

## Upstream endpoint

`Scheme` (`Http`, `Https`) and `UpstreamEndpoint`:
- Contains private `scheme: Scheme`, `host: Host`, and `port: Port`.
- `UpstreamEndpoint::new(scheme, host, port)` constructs from validated values.
- `UpstreamEndpoint::parse(raw)` accepts `http://host:port`, `https://host:port`, or `scheme://[ipv6]:port` (ASCII case-insensitive scheme, explicit port required, no `@` userinfo, no path/query/fragment).
- `Scheme` expresses upstream connection intent only; TLS negotiation, trust stores, certificates, ALPN, and connection pooling belong to later packages.

## Upstream group and backends

- `Backend::new(id: BackendId, endpoint: UpstreamEndpoint)` pairs a backend identity with an upstream endpoint.
- `UpstreamGroup::new(id: UpstreamGroupId, backends)` requires at least one backend (`EmptyUpstreamGroup` otherwise) and unique `BackendId` values within the group (`DuplicateBackendId` otherwise).
- **Duplicate-address policy**: distinct `BackendId` values within the same `UpstreamGroup` are permitted to reference the same `UpstreamEndpoint` address, because backend identity and endpoint address are separate domain concepts.

## Route, path prefix, and HTTP method

- `PathPrefix::new(raw)` (and `PathPrefix::root()` for `"/"`):
  - Non-empty, starts with `'/'`, must not contain `"//"`, whitespace, ASCII control chars, `'\\'`, `'?'`, or `'#'`.
  - Preserved verbatim: case-sensitive (`/API` != `/api`), trailing-slash-sensitive (`/api/` != `/api`), and never silently percent-decoded or normalized.
- `PathPrefix::matches_path(request_path)` (WP-007 `ADR-006` clarification):
  - Rejects any `request_path` not starting with `'/'` (`false`).
  - Root `"/"` matches every valid `'/'`-prefixed request path.
  - Trailing-slash prefix (e.g. `"/api/"`) matches iff `request_path.starts_with("/api/")` (never `"/api"`).
  - Non-trailing-slash prefix (e.g. `"/api"`) matches iff `request_path == "/api"` or the byte immediately following `"/api"` in `request_path` is `'/'` (matches `"/api"`, `"/api/"`, `"/api/v1"`, `"/api//v1"`, and never `"/apix"`).
  - Verbatim byte comparison: no case folding, no percent-decoding, and no `"//"` or dot-segment collapsing on `request_path`.
- `HttpMethod::new(raw)` (plus constants `GET`, `POST`, `PUT`, `DELETE`, `PATCH`, `HEAD`, `OPTIONS`):
  - Non-empty, `1..=32` bytes, valid RFC 9110 `tchar` bytes, case-sensitive (`GET` != `get`).
- `Route::new(id, host: Option<Host>, path_prefix, methods, target_group)`:
  - `host == None` means any host; `Some(host)` matches that normalized host.
  - `methods` is a canonical `BTreeSet<HttpMethod>`; an empty set means any HTTP method is permitted.

## Route precedence

`Route::compare_precedence` defines a strict total order (`Ordering::Less` = higher precedence):
1. Specific host (`Some(_)`) before any-host (`None`).
2. Longer `PathPrefix` byte length before shorter length.
3. Explicit non-empty `HttpMethod` set before any-method (empty set).
4. Deterministic canonical tie-breakers (`host`, `path_prefix`, `methods`, `id`), never insertion-order dependent.

`Route::conflicts_with` detects ambiguous equal-precedence rules: two routes conflict when they share identical `(host, path_prefix)` and either both are method-agnostic or their explicit method sets overlap (`!is_disjoint`). Disjoint explicit method sets (e.g. `{GET}` vs `{POST}`) and explicit vs any-method at the same `(host, path_prefix)` do not conflict.

## Aggregate validation (`DomainSnapshot`)

`DomainSnapshot::new(generation, routes, upstream_groups)` enforces:
- Unique `UpstreamGroupId` across all groups.
- Unique `RouteId` across all routes.
- Unique `BackendId` within each group (enforced at `UpstreamGroup` construction).
- Every route's `target_group` exists in `upstream_groups`.
- No ambiguous equal-precedence route conflicts.
- Routes are stored sorted deterministically by `Route::compare_precedence`, independent of input order.
