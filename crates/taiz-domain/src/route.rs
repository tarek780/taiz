//! Route definitions, path prefixes, HTTP methods, and precedence ordering.

use std::cmp::{Ordering, Reverse};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use crate::error::{DomainError, RouteErrorKind};
use crate::id::{RouteId, UpstreamGroupId};
use crate::network::Host;

const MAX_METHOD_LEN: usize = 32;

/// Validated HTTP request path prefix.
///
/// Path semantics:
/// - Must be non-empty and start with `'/'`.
/// - Must not contain `"//"`, whitespace, ASCII control characters, `'\\'`, `'?'`, or `'#'`.
/// - Preserved verbatim: case-sensitive (`/API` != `/api`), trailing-slash-sensitive
///   (`/api/` != `/api`), and never silently percent-decoded or normalized.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PathPrefix(Arc<str>);

impl PathPrefix {
    /// Validates a path prefix without mutating case, percent-encoding, or trailing slashes.
    pub fn new(raw: impl AsRef<str>) -> Result<Self, DomainError> {
        let value = raw.as_ref();
        if value.is_empty() {
            return Err(DomainError::InvalidRoute {
                route_id: None,
                reason: RouteErrorKind::EmptyPathPrefix,
            });
        }
        if !value.starts_with('/') {
            return Err(DomainError::InvalidRoute {
                route_id: None,
                reason: RouteErrorKind::MissingLeadingSlash,
            });
        }
        if value.contains("//") {
            return Err(DomainError::InvalidRoute {
                route_id: None,
                reason: RouteErrorKind::EmptyPathSegment,
            });
        }
        if value.bytes().any(|b| {
            b < 0x20 || b == 0x7F || b.is_ascii_whitespace() || matches!(b, b'\\' | b'?' | b'#')
        }) {
            return Err(DomainError::InvalidRoute {
                route_id: None,
                reason: RouteErrorKind::InvalidPathPrefixCharacter,
            });
        }

        Ok(Self(Arc::from(value)))
    }

    /// Returns the root path prefix `"/"`.
    #[must_use]
    pub fn root() -> Self {
        Self(Arc::from("/"))
    }

    /// Returns the path prefix string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the byte length used for route-precedence length comparisons.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Always returns `false` because valid path prefixes start with `'/'`.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Matches a request path against this prefix using verbatim, case-sensitive,
    /// segment-boundary semantics (`domain-v1` / `ADR-006`).
    ///
    /// - Returns `false` if `request_path` does not start with `'/'`.
    /// - Root `"/"` matches any `'/'`-prefixed request path.
    /// - A trailing-slash prefix (e.g. `"/api/"`) matches iff `request_path.starts_with(prefix)`.
    /// - A non-trailing-slash prefix (e.g. `"/api"`) matches iff `request_path == prefix`
    ///   or the byte immediately following `prefix` in `request_path` is `'/'`.
    #[must_use]
    pub fn matches_path(&self, request_path: &str) -> bool {
        if !request_path.starts_with('/') {
            return false;
        }
        let prefix = self.as_str();
        if prefix == "/" || prefix.ends_with('/') {
            return request_path.starts_with(prefix);
        }
        request_path.starts_with(prefix)
            && matches!(request_path.as_bytes().get(prefix.len()), None | Some(b'/'))
    }
}

impl AsRef<str> for PathPrefix {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for PathPrefix {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl fmt::Display for PathPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone)]
enum MethodRepr {
    Static(&'static str),
    Shared(Arc<str>),
}

impl MethodRepr {
    fn as_str(&self) -> &str {
        match self {
            Self::Static(s) => s,
            Self::Shared(s) => s,
        }
    }
}

/// Case-sensitive HTTP method token validated against RFC 9110 `tchar`.
#[derive(Clone)]
pub struct HttpMethod(MethodRepr);

impl HttpMethod {
    /// Standard `GET` method token.
    pub const GET: Self = Self(MethodRepr::Static("GET"));
    /// Standard `POST` method token.
    pub const POST: Self = Self(MethodRepr::Static("POST"));
    /// Standard `PUT` method token.
    pub const PUT: Self = Self(MethodRepr::Static("PUT"));
    /// Standard `DELETE` method token.
    pub const DELETE: Self = Self(MethodRepr::Static("DELETE"));
    /// Standard `PATCH` method token.
    pub const PATCH: Self = Self(MethodRepr::Static("PATCH"));
    /// Standard `HEAD` method token.
    pub const HEAD: Self = Self(MethodRepr::Static("HEAD"));
    /// Standard `OPTIONS` method token.
    pub const OPTIONS: Self = Self(MethodRepr::Static("OPTIONS"));

    /// Validates an HTTP method token without changing case.
    pub fn new(raw: impl AsRef<str>) -> Result<Self, DomainError> {
        let token = raw.as_ref();
        if token.is_empty() {
            return Err(DomainError::InvalidRoute {
                route_id: None,
                reason: RouteErrorKind::EmptyMethod,
            });
        }
        if token.len() > MAX_METHOD_LEN {
            return Err(DomainError::InvalidRoute {
                route_id: None,
                reason: RouteErrorKind::MethodTooLong,
            });
        }
        if !token.bytes().all(is_http_tchar) {
            return Err(DomainError::InvalidRoute {
                route_id: None,
                reason: RouteErrorKind::InvalidMethodCharacter,
            });
        }

        let repr = match token {
            "GET" => MethodRepr::Static("GET"),
            "POST" => MethodRepr::Static("POST"),
            "PUT" => MethodRepr::Static("PUT"),
            "DELETE" => MethodRepr::Static("DELETE"),
            "PATCH" => MethodRepr::Static("PATCH"),
            "HEAD" => MethodRepr::Static("HEAD"),
            "OPTIONS" => MethodRepr::Static("OPTIONS"),
            other => MethodRepr::Shared(Arc::from(other)),
        };

        Ok(Self(repr))
    }

    /// Returns the method token string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

const fn is_http_tchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

impl fmt::Debug for HttpMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("HttpMethod").field(&self.as_str()).finish()
    }
}

impl fmt::Display for HttpMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq for HttpMethod {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for HttpMethod {}

impl PartialOrd for HttpMethod {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HttpMethod {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl std::hash::Hash for HttpMethod {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl AsRef<str> for HttpMethod {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for HttpMethod {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

/// Product-owned route definition.
///
/// An empty `methods` set means any HTTP method is permitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    id: RouteId,
    host: Option<Host>,
    path_prefix: PathPrefix,
    methods: BTreeSet<HttpMethod>,
    target_group: UpstreamGroupId,
}

impl Route {
    /// Constructs a route definition from validated domain parts.
    #[must_use]
    pub fn new(
        id: RouteId,
        host: Option<Host>,
        path_prefix: PathPrefix,
        methods: impl IntoIterator<Item = HttpMethod>,
        target_group: UpstreamGroupId,
    ) -> Self {
        Self {
            id,
            host,
            path_prefix,
            methods: methods.into_iter().collect(),
            target_group,
        }
    }

    /// Returns the route identifier.
    #[must_use]
    pub const fn id(&self) -> &RouteId {
        &self.id
    }

    /// Returns the optional host matcher (`None` matches any host).
    #[must_use]
    pub const fn host(&self) -> Option<&Host> {
        self.host.as_ref()
    }

    /// Returns the configured path prefix.
    #[must_use]
    pub const fn path_prefix(&self) -> &PathPrefix {
        &self.path_prefix
    }

    /// Returns the explicit method restriction set (empty means any method).
    #[must_use]
    pub const fn methods(&self) -> &BTreeSet<HttpMethod> {
        &self.methods
    }

    /// Returns `true` when this route accepts any HTTP method.
    #[must_use]
    pub fn accepts_any_method(&self) -> bool {
        self.methods.is_empty()
    }

    /// Returns the target upstream group identifier.
    #[must_use]
    pub const fn target_group(&self) -> &UpstreamGroupId {
        &self.target_group
    }

    /// Compares two routes according to `domain-v1` precedence rules
    /// (`Ordering::Less` means `self` has higher precedence than `other`):
    ///
    /// 1. Specific host before any-host.
    /// 2. Longer path prefix before shorter prefix.
    /// 3. Explicit method restriction before any-method.
    /// 4. Deterministic canonical tie-breakers (never insertion-order dependent).
    #[must_use]
    pub fn compare_precedence(&self, other: &Self) -> Ordering {
        let key_self = (
            self.host.is_none(),
            Reverse(self.path_prefix.len()),
            self.methods.is_empty(),
            &self.host,
            &self.path_prefix,
            &self.methods,
            &self.id,
        );
        let key_other = (
            other.host.is_none(),
            Reverse(other.path_prefix.len()),
            other.methods.is_empty(),
            &other.host,
            &other.path_prefix,
            &other.methods,
            &other.id,
        );
        key_self.cmp(&key_other)
    }

    /// Returns `true` if `self` and `other` have equal precedence and overlapping
    /// `(host, path_prefix, method)` match space, forming an ambiguous configuration.
    #[must_use]
    pub fn conflicts_with(&self, other: &Self) -> bool {
        if self.host != other.host || self.path_prefix != other.path_prefix {
            return false;
        }
        match (self.methods.is_empty(), other.methods.is_empty()) {
            (true, true) => true,
            (true, false) | (false, true) => false,
            (false, false) => !self.methods.is_disjoint(&other.methods),
        }
    }
}
