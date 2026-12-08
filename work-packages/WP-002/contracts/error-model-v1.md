# Domain validation error contract v1

Status: Implemented in `crates/taiz-domain/src/error.rs` — awaiting WP-002 review.

Consumers inspect typed `DomainError` variants or `DomainError::code() -> DomainErrorCode` without parsing `Display` strings. No wire/IPC serialization format is frozen in this contract.

## Error variants and stable codes

| `DomainError` variant | `DomainErrorCode` (`as_str()`) | Entity / context fields |
|---|---|---|
| `InvalidIdentifier` | `DOMAIN_INVALID_IDENTIFIER` | `kind: IdentifierKind`, `reason: IdentifierErrorKind` |
| `InvalidHost` | `DOMAIN_INVALID_HOST` | `reason: HostErrorKind` |
| `InvalidPort` | `DOMAIN_INVALID_PORT` | `port: Option<u16>`, `reason: PortErrorKind` |
| `InvalidEndpoint` | `DOMAIN_INVALID_ENDPOINT` | `reason: EndpointErrorKind` |
| `InvalidRoute` | `DOMAIN_INVALID_ROUTE` | `route_id: Option<RouteId>`, `reason: RouteErrorKind` |
| `DuplicateRouteId` | `DOMAIN_DUPLICATE_ROUTE_ID` | `id: RouteId` |
| `AmbiguousRoute` | `DOMAIN_AMBIGUOUS_ROUTE` | `first_route_id: RouteId`, `second_route_id: RouteId` |
| `DuplicateUpstreamGroupId` | `DOMAIN_DUPLICATE_UPSTREAM_GROUP_ID` | `id: UpstreamGroupId` |
| `EmptyUpstreamGroup` | `DOMAIN_EMPTY_UPSTREAM_GROUP` | `id: UpstreamGroupId` |
| `DuplicateBackendId` | `DOMAIN_DUPLICATE_BACKEND_ID` | `group_id: UpstreamGroupId`, `backend_id: BackendId` |
| `MissingUpstreamGroup` | `DOMAIN_MISSING_UPSTREAM_GROUP` | `route_id: RouteId`, `group_id: UpstreamGroupId` |

`DomainError` implements `Debug`, `Clone`, `PartialEq`, `Eq`, `std::fmt::Display`, and `std::error::Error`.
