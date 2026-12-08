//! Structured domain validation errors matching `error-model-v1`.

use std::fmt;

use crate::id::{BackendId, RouteId, UpstreamGroupId};

/// Identifies which strong identifier type failed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdentifierKind {
    /// Route identifier (`RouteId`).
    Route,
    /// Upstream group identifier (`UpstreamGroupId`).
    UpstreamGroup,
    /// Backend identifier (`BackendId`).
    Backend,
    /// Listener identifier (`ListenerId`).
    Listener,
}

impl fmt::Display for IdentifierKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Route => f.write_str("route"),
            Self::UpstreamGroup => f.write_str("upstream group"),
            Self::Backend => f.write_str("backend"),
            Self::Listener => f.write_str("listener"),
        }
    }
}

/// Reason an identifier was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdentifierErrorKind {
    /// Identifier string is empty.
    Empty,
    /// Identifier exceeds maximum allowed length (128 bytes).
    TooLong,
    /// Identifier must start with an ASCII alphanumeric character.
    InvalidStartCharacter,
    /// Identifier contains a disallowed character (allowed: ASCII alphanumeric, `.`, `_`, `-`).
    InvalidCharacter,
    /// Identifier contains consecutive dots (`..`).
    ConsecutiveDots,
}

impl fmt::Display for IdentifierErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("identifier must not be empty"),
            Self::TooLong => f.write_str("identifier exceeds 128 bytes"),
            Self::InvalidStartCharacter => {
                f.write_str("identifier must start with an ASCII alphanumeric character")
            }
            Self::InvalidCharacter => f.write_str(
                "identifier contains an invalid character (allowed: ASCII alphanumeric, '.', '_', '-')",
            ),
            Self::ConsecutiveDots => f.write_str("identifier must not contain consecutive dots '..'"),
        }
    }
}

/// Reason a host value was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostErrorKind {
    /// Host string is empty (including `"."`).
    Empty,
    /// Host contains leading, consecutive, or multiple trailing dots.
    InvalidDots,
    /// Normalized DNS hostname exceeds 253 bytes.
    TooLong,
    /// A DNS label is empty or exceeds 63 bytes.
    InvalidLabelLength,
    /// A DNS label contains invalid characters or starts/ends with `-`.
    InvalidLabelCharacter,
    /// Rightmost DNS label is all-numeric (for example, malformed IPv4 like `999.0.0.1`).
    NumericTopLevelLabel,
}

impl fmt::Display for HostErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("host must not be empty"),
            Self::InvalidDots => {
                f.write_str("host contains invalid leading, consecutive, or multiple trailing dots")
            }
            Self::TooLong => f.write_str("DNS hostname exceeds 253 bytes"),
            Self::InvalidLabelLength => {
                f.write_str("DNS label length must be between 1 and 63 bytes")
            }
            Self::InvalidLabelCharacter => f.write_str(
                "DNS label must start/end with ASCII alphanumeric and contain only ASCII alphanumeric or '-'",
            ),
            Self::NumericTopLevelLabel => {
                f.write_str("rightmost DNS label must not be all-numeric")
            }
        }
    }
}

/// Reason a port value was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortErrorKind {
    /// Port `0` is invalid for an upstream destination.
    Zero,
    /// Port string is not a valid integer in `1..=65535`.
    InvalidSyntaxOrRange,
}

impl fmt::Display for PortErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Zero => f.write_str("port 0 is invalid; allowed range is 1..=65535"),
            Self::InvalidSyntaxOrRange => f.write_str("port must be an integer in range 1..=65535"),
        }
    }
}

/// Reason an upstream endpoint string was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndpointErrorKind {
    /// Endpoint is missing the `scheme://` separator.
    MissingScheme,
    /// Scheme is not `http` or `https`.
    UnsupportedScheme,
    /// Authority contains userinfo (`@`), which is disallowed in upstream endpoints.
    UnexpectedUserInfo,
    /// Endpoint contains a path, query, or fragment (`/`, `?`, `#`).
    UnexpectedPathOrQuery,
    /// Endpoint is missing an explicit `:port`.
    MissingPort,
    /// Bracketed IPv6 literal in endpoint authority is malformed.
    MalformedIpv6Brackets,
}

impl fmt::Display for EndpointErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingScheme => f.write_str("endpoint must begin with 'http://' or 'https://'"),
            Self::UnsupportedScheme => f.write_str("endpoint scheme must be 'http' or 'https'"),
            Self::UnexpectedUserInfo => f.write_str("endpoint must not include userinfo '@'"),
            Self::UnexpectedPathOrQuery => {
                f.write_str("endpoint must not include a path, query, or fragment")
            }
            Self::MissingPort => f.write_str("endpoint must include an explicit port"),
            Self::MalformedIpv6Brackets => {
                f.write_str("endpoint IPv6 literal must use '[addr]:port' syntax")
            }
        }
    }
}

/// Reason a route component (`PathPrefix` or `HttpMethod`) was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RouteErrorKind {
    /// Path prefix is empty.
    EmptyPathPrefix,
    /// Path prefix does not begin with `'/'`.
    MissingLeadingSlash,
    /// Path prefix contains whitespace, control characters, `'\\'`, `'?'`, or `'#'`.
    InvalidPathPrefixCharacter,
    /// Path prefix contains an empty segment (`"//"`).
    EmptyPathSegment,
    /// HTTP method token is empty.
    EmptyMethod,
    /// HTTP method token exceeds 32 bytes.
    MethodTooLong,
    /// HTTP method token contains characters outside RFC 9110 `tchar`.
    InvalidMethodCharacter,
}

impl fmt::Display for RouteErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPathPrefix => f.write_str("path prefix must not be empty"),
            Self::MissingLeadingSlash => f.write_str("path prefix must start with '/'"),
            Self::InvalidPathPrefixCharacter => f.write_str(
                "path prefix contains disallowed whitespace, control, '\\', '?', or '#' character",
            ),
            Self::EmptyPathSegment => f.write_str("path prefix must not contain '//'"),
            Self::EmptyMethod => f.write_str("HTTP method token must not be empty"),
            Self::MethodTooLong => f.write_str("HTTP method token exceeds 32 bytes"),
            Self::InvalidMethodCharacter => {
                f.write_str("HTTP method token contains invalid RFC 9110 token character")
            }
        }
    }
}

/// Stable programmatic error codes matching `error-model-v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DomainErrorCode {
    /// Invalid strongly-typed identifier.
    InvalidIdentifier,
    /// Invalid host literal or DNS name.
    InvalidHost,
    /// Invalid port value.
    InvalidPort,
    /// Invalid upstream endpoint definition.
    InvalidEndpoint,
    /// Invalid route component or definition.
    InvalidRoute,
    /// Duplicate route identifier within a snapshot.
    DuplicateRouteId,
    /// Two routes cannot be deterministically ordered by precedence.
    AmbiguousRoute,
    /// Duplicate upstream group identifier within a snapshot.
    DuplicateUpstreamGroupId,
    /// Upstream group has zero backends.
    EmptyUpstreamGroup,
    /// Duplicate backend identifier within an upstream group.
    DuplicateBackendId,
    /// Route references an upstream group absent from the snapshot.
    MissingUpstreamGroup,
}

impl DomainErrorCode {
    /// Returns a stable machine-readable code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidIdentifier => "DOMAIN_INVALID_IDENTIFIER",
            Self::InvalidHost => "DOMAIN_INVALID_HOST",
            Self::InvalidPort => "DOMAIN_INVALID_PORT",
            Self::InvalidEndpoint => "DOMAIN_INVALID_ENDPOINT",
            Self::InvalidRoute => "DOMAIN_INVALID_ROUTE",
            Self::DuplicateRouteId => "DOMAIN_DUPLICATE_ROUTE_ID",
            Self::AmbiguousRoute => "DOMAIN_AMBIGUOUS_ROUTE",
            Self::DuplicateUpstreamGroupId => "DOMAIN_DUPLICATE_UPSTREAM_GROUP_ID",
            Self::EmptyUpstreamGroup => "DOMAIN_EMPTY_UPSTREAM_GROUP",
            Self::DuplicateBackendId => "DOMAIN_DUPLICATE_BACKEND_ID",
            Self::MissingUpstreamGroup => "DOMAIN_MISSING_UPSTREAM_GROUP",
        }
    }
}

impl fmt::Display for DomainErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed validation error returned by all fallible domain constructors and aggregate checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    /// Invalid identifier for the given entity kind.
    InvalidIdentifier {
        /// Which identifier type failed validation.
        kind: IdentifierKind,
        /// Specific syntax or length violation.
        reason: IdentifierErrorKind,
    },
    /// Invalid host literal or DNS hostname.
    InvalidHost {
        /// Specific host syntax violation.
        reason: HostErrorKind,
    },
    /// Invalid port number.
    InvalidPort {
        /// Numeric port if already parsed as `u16`.
        port: Option<u16>,
        /// Specific port violation.
        reason: PortErrorKind,
    },
    /// Invalid upstream endpoint definition.
    InvalidEndpoint {
        /// Specific endpoint violation.
        reason: EndpointErrorKind,
    },
    /// Invalid route definition (path prefix or HTTP method).
    InvalidRoute {
        /// Route ID if known at the validation site.
        route_id: Option<RouteId>,
        /// Specific route violation.
        reason: RouteErrorKind,
    },
    /// Duplicate route ID within a snapshot.
    DuplicateRouteId {
        /// Duplicated route ID.
        id: RouteId,
    },
    /// Two routes have equal precedence and overlapping match space.
    AmbiguousRoute {
        /// Earlier route encountered in input.
        first_route_id: RouteId,
        /// Conflicting route encountered in input.
        second_route_id: RouteId,
    },
    /// Duplicate upstream group ID within a snapshot.
    DuplicateUpstreamGroupId {
        /// Duplicated upstream group ID.
        id: UpstreamGroupId,
    },
    /// Upstream group constructed with zero backends.
    EmptyUpstreamGroup {
        /// Identifier of the empty group.
        id: UpstreamGroupId,
    },
    /// Duplicate backend ID inside the same upstream group.
    DuplicateBackendId {
        /// Upstream group containing the duplicate backend.
        group_id: UpstreamGroupId,
        /// Duplicated backend ID.
        backend_id: BackendId,
    },
    /// Route target references an upstream group not present in the snapshot.
    MissingUpstreamGroup {
        /// Route referencing the missing group.
        route_id: RouteId,
        /// Referenced upstream group ID that does not exist.
        group_id: UpstreamGroupId,
    },
}

impl DomainError {
    /// Returns the stable programmatic error code for this error variant.
    #[must_use]
    pub const fn code(&self) -> DomainErrorCode {
        match self {
            Self::InvalidIdentifier { .. } => DomainErrorCode::InvalidIdentifier,
            Self::InvalidHost { .. } => DomainErrorCode::InvalidHost,
            Self::InvalidPort { .. } => DomainErrorCode::InvalidPort,
            Self::InvalidEndpoint { .. } => DomainErrorCode::InvalidEndpoint,
            Self::InvalidRoute { .. } => DomainErrorCode::InvalidRoute,
            Self::DuplicateRouteId { .. } => DomainErrorCode::DuplicateRouteId,
            Self::AmbiguousRoute { .. } => DomainErrorCode::AmbiguousRoute,
            Self::DuplicateUpstreamGroupId { .. } => DomainErrorCode::DuplicateUpstreamGroupId,
            Self::EmptyUpstreamGroup { .. } => DomainErrorCode::EmptyUpstreamGroup,
            Self::DuplicateBackendId { .. } => DomainErrorCode::DuplicateBackendId,
            Self::MissingUpstreamGroup { .. } => DomainErrorCode::MissingUpstreamGroup,
        }
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentifier { kind, reason } => {
                write!(f, "invalid {kind} identifier: {reason}")
            }
            Self::InvalidHost { reason } => write!(f, "invalid host: {reason}"),
            Self::InvalidPort {
                port: Some(port),
                reason,
            } => write!(f, "invalid port {port}: {reason}"),
            Self::InvalidPort { port: None, reason } => write!(f, "invalid port: {reason}"),
            Self::InvalidEndpoint { reason } => write!(f, "invalid upstream endpoint: {reason}"),
            Self::InvalidRoute {
                route_id: Some(id),
                reason,
            } => write!(f, "invalid route '{id}': {reason}"),
            Self::InvalidRoute {
                route_id: None,
                reason,
            } => write!(f, "invalid route definition: {reason}"),
            Self::DuplicateRouteId { id } => write!(f, "duplicate route identifier '{id}'"),
            Self::AmbiguousRoute {
                first_route_id,
                second_route_id,
            } => write!(
                f,
                "ambiguous route rule between '{first_route_id}' and '{second_route_id}'"
            ),
            Self::DuplicateUpstreamGroupId { id } => {
                write!(f, "duplicate upstream group identifier '{id}'")
            }
            Self::EmptyUpstreamGroup { id } => {
                write!(f, "upstream group '{id}' must contain at least one backend")
            }
            Self::DuplicateBackendId {
                group_id,
                backend_id,
            } => write!(
                f,
                "duplicate backend identifier '{backend_id}' in upstream group '{group_id}'"
            ),
            Self::MissingUpstreamGroup { route_id, group_id } => write!(
                f,
                "route '{route_id}' references missing upstream group '{group_id}'"
            ),
        }
    }
}

impl std::error::Error for DomainError {}
