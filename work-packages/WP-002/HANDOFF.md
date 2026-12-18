# WP-002 handoff

Status: **Review Required** (completed 2026-12-08).

## Prerequisite evidence

- **WP-001** passed all required workspace checks and clean-checkout validation (`work-packages/WP-001/HANDOFF.md`) and was approved by the user on 2026-12-08 before advancing to WP-002 (`work-packages/WP-001/STATUS.md`, `IMPLEMENTATION_STATUS.md`).
- Workspace/toolchain verified on `Pop!_OS 24.04 LTS` (`x86_64`, Linux `7.1.5-76070105-generic`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

## Implemented public API

Implemented in new narrowly scoped crate `crates/taiz-domain` (`taiz-domain` v0.1.0), re-exported in `crates/taiz` as `taiz::domain`:

- **Identifiers** (`crates/taiz-domain/src/id.rs`):
  - `RouteId`, `UpstreamGroupId`, `BackendId`, `ListenerId` — distinct newtypes backed by `Arc<str>`.
  - Constructors: `::new(impl AsRef<str>)`, `FromStr`, `TryFrom<&str>`, `TryFrom<String>`; accessors: `as_str()`, `AsRef<str>`, `Display`.
  - Invariants: `1..=128` bytes, ASCII alphanumeric start, remaining bytes `[A-Za-z0-9._-]`, no `..`, case-sensitive, compile-time non-interchangeable.
- **Generation identity** (`crates/taiz-domain/src/generation.rs`):
  - `RuntimeGeneration` (`Copy`, `Eq`, `Ord`, `Hash`, `Display`) with `INITIAL`, `new(u64)`, `value() -> u64`, checked `next() -> Option<Self>`.
- **Network values** (`crates/taiz-domain/src/network.rs`):
  - `DnsName`: `parse(&str)`, `as_str()`, `Display`, `FromStr`.
  - `Host`: `Ipv4(Ipv4Addr) | Ipv6(Ipv6Addr) | Dns(DnsName)`, `parse(&str)`, `From<{Ipv4Addr, Ipv6Addr, IpAddr, DnsName}>`, `Display`, `FromStr`.
  - `Port`: `new(u16)`, `from_non_zero(NonZeroU16)`, `get() -> u16`, `HTTP_DEFAULT`, `HTTPS_DEFAULT`, `FromStr`, `TryFrom<u16>`. Range `1..=65535` (`0` rejected).
  - `Scheme`: `Http | Https`, `as_str()`, `Display`.
  - `UpstreamEndpoint`: `new(Scheme, Host, Port)`, `parse(&str)`, `scheme()`, `host()`, `port()`, `Display`, `FromStr`.
- **Upstreams** (`crates/taiz-domain/src/upstream.rs`):
  - `Backend`: `new(BackendId, UpstreamEndpoint)`, `id()`, `endpoint()`.
  - `UpstreamGroup`: `new(UpstreamGroupId, impl IntoIterator<Item = Backend>)`, `id()`, `backends()`, `backend(&BackendId)`. Rejects empty groups and duplicate `BackendId`s.
- **Routes** (`crates/taiz-domain/src/route.rs`):
  - `PathPrefix`: `new(impl AsRef<str>)`, `root()`, `as_str()`, `len()`, `is_empty()`, `FromStr`, `Display`.
  - `HttpMethod`: constants `GET`, `POST`, `PUT`, `DELETE`, `PATCH`, `HEAD`, `OPTIONS`, `new(impl AsRef<str>)`, `as_str()`, `FromStr`, `Display`.
  - `Route`: `new(RouteId, Option<Host>, PathPrefix, impl IntoIterator<Item = HttpMethod>, UpstreamGroupId)`, accessors `id()`, `host()`, `path_prefix()`, `methods()`, `accepts_any_method()`, `target_group()`, plus `compare_precedence(&Self)` and `conflicts_with(&Self)`.
- **Aggregate snapshot** (`crates/taiz-domain/src/snapshot.rs`):
  - `DomainSnapshot`: `new(RuntimeGeneration, routes, upstream_groups)`, `generation()`, `routes()`, `route(&RouteId)`, `upstream_group(&UpstreamGroupId)`, `upstream_groups()`.
- **Structured errors** (`crates/taiz-domain/src/error.rs`):
  - `DomainError`, `DomainErrorCode` (`DomainError::code()`), `IdentifierKind`, `IdentifierErrorKind`, `HostErrorKind`, `PortErrorKind`, `EndpointErrorKind`, `RouteErrorKind`.

## Contract decisions

- **Crate boundary**: Placed domain contracts in `crates/taiz-domain` (rather than directly inside the binary-bearing `crates/taiz`) so future `taiz-pingora` / `taiz-runtime` crates can depend on `taiz-domain` without creating a Cargo dependency cycle with `taiz`.
- **Host normalization & DNS syntax**: Syntax-only validation (zero DNS/network I/O). Unbracketed IPv6 literals are parsed by `Host::parse` (`[::1]:port` bracket syntax is used in `UpstreamEndpoint::parse`). DNS names strip at most one trailing dot, normalize to ASCII lowercase, enforce `1..=253` total and `1..=63` per-label bounds, require `[A-Za-z0-9]` start/end with internal `-`, and reject all-numeric rightmost labels (`999.0.0.1`, `127.0.0.1.`).
- **Path & method semantics**: `PathPrefix` preserves case, trailing slashes, and percent-encodings verbatim; rejects empty strings, missing leading `'/'`, `"//"`, whitespace, control chars, `'\\'`, `'?'`, and `'#'`. `HttpMethod` validates RFC 9110 `tchar` tokens (`1..=32` bytes) and preserves case (`GET` != `get`). Empty method set means any method.
- **Duplicate endpoint policy**: Distinct `BackendId` values within the same `UpstreamGroup` are allowed to point to the same `UpstreamEndpoint` address; `BackendId` uniqueness is enforced per group.
- **Route precedence & conflicts**: Strict total order `(specific host > any-host, longer path_prefix > shorter, explicit methods > any-method, canonical tie-breakers)`. At equal `(host, path_prefix)`, two method-agnostic routes or two explicit routes with overlapping methods are rejected as `AmbiguousRoute`; disjoint explicit sets and explicit vs any-method are permitted.

## Files changed

Created:
- `crates/taiz-domain/Cargo.toml`
- `crates/taiz-domain/src/lib.rs`
- `crates/taiz-domain/src/error.rs`
- `crates/taiz-domain/src/id.rs`
- `crates/taiz-domain/src/generation.rs`
- `crates/taiz-domain/src/network.rs`
- `crates/taiz-domain/src/upstream.rs`
- `crates/taiz-domain/src/route.rs`
- `crates/taiz-domain/src/snapshot.rs`
- `crates/taiz-domain/tests/domain_contracts.rs`

Updated:
- `Cargo.toml` (added `"crates/taiz-domain"` member)
- `Cargo.lock` (workspace package linkage only; 0 external crates)
- `crates/taiz/Cargo.toml` (depends on `taiz-domain` path crate)
- `crates/taiz/src/lib.rs` (re-exports `pub use taiz_domain as domain;`)
- `DEPENDENCY_REGISTRY.md`
- `IMPLEMENTATION_STATUS.md`
- `integration/REGRESSION_STATUS.md`
- `work-packages/WP-001/STATUS.md`
- `work-packages/WP-002/contracts/README.md`
- `work-packages/WP-002/contracts/domain-v1.md`
- `work-packages/WP-002/contracts/error-model-v1.md`
- `work-packages/WP-002/STATUS.md`
- `work-packages/WP-002/HANDOFF.md`

## Dependencies and license evidence

None added (`0` third-party crates). `Cargo.lock` contains only `taiz` and `taiz-domain`.

## Commands and results

Environment: `Pop!_OS 24.04 LTS` (`x86_64`, Linux `7.1.5-76070105-generic`), `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`.

- `cargo fmt --all -- --check` — exit `0`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — exit `0`
- `cargo test --workspace --all-features` — exit `0` (`1` `taiz` unit test + `2` `taiz` smoke tests + `7` `taiz-domain` contract tests + `1` `compile_fail` doctest = `11` passed, `0` failed, `0` ignored)
- `cargo check --workspace --all-targets --all-features` — exit `0`

### Joint-batch addendum re-verification (2026-12-17)

- **Base commit**: `5675562` (`main`, dirty working tree with addendum updates)
- **Additional checks**:
  - `cargo test -p taiz-domain --offline` — exit `0` (`7` contract tests + `1` `compile_fail` doctest passed, `0` failed, `0` ignored; includes endpoint `?query`/`#frag` rejection, per-group `BackendId` scoping across multiple groups, and `DomainErrorCode` uniqueness across all 11 variants).
  - `cargo tree -p taiz-domain -e normal --offline` — zero external dependencies.
  - `work-packages/WP-002/contracts/domain-v1.md` updated to state explicit ASCII LDH / non-IDNA DNS policy.
- **Reviewer acceptance**: Project owner (`Accepted` on `2026-12-08`, re-verified `2026-12-17`).

## Known limitations

- No HTTP request/response types, router matching execution, DNS resolution, load-balancing state, health checking, TLS/PKI configuration, or config-file parsing exist yet (all intentionally deferred to WP-003 through WP-012).
- `DomainError` intentionally defines no wire/JSON/IPC serialization format (`error-model-v1`).
- Uncommitted working tree in `/home/tarek/Desktop/proxy/taiz`.

## Next-package readiness

- **WP-003 (Runtime Lifecycle)** can consume `RuntimeGeneration`, `DomainSnapshot`, and `DomainError` once WP-002 is reviewed and accepted.
- **WP-004 (Proxy Engine Abstraction)** can consume `RouteId`, `UpstreamGroupId`, `BackendId`, `ListenerId`, `RuntimeGeneration`, `Host`, `Port`, `Scheme`, `UpstreamEndpoint`, `Backend`, `UpstreamGroup`, `Route`, and `DomainSnapshot` while defining engine traits free of Pingora types.
- **WP-007 (Routing & Upstream Registry)** (after WP-006) can consume `Route`, `PathPrefix`, `HttpMethod`, `Route::compare_precedence`, `UpstreamGroup`, and `DomainSnapshot` as the canonical source of route precedence and duplicate-address rules.
