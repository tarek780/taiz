//! Engine-neutral routing inputs, route decisions, and upstream candidate models.

use std::net::Ipv6Addr;
use std::str::FromStr;
use std::sync::Arc;

use taiz_domain::{
    Backend, BackendId, Host, HttpMethod, Port, RouteId, RuntimeGeneration, UpstreamEndpoint,
    UpstreamGroupId,
};

use crate::pipeline::RequestDescription;
use crate::routing::error::RoutingError;
use crate::runtime::RuntimeHandle;

const MAX_AUTHORITY_BYTES: usize = 255;

/// Engine-neutral request routing input pinned to a single [`RuntimeHandle`].
///
/// Normalizes optional request authority into domain [`Host`] / [`Port`] while
/// preserving the request path verbatim for segment-boundary prefix matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingInput {
    method: HttpMethod,
    host: Option<Host>,
    port: Option<Port>,
    path: Arc<str>,
    runtime: RuntimeHandle,
}

impl RoutingInput {
    /// Converts a WP-006 [`RequestDescription`] and its pinned [`RuntimeHandle`]
    /// into a validated [`RoutingInput`].
    ///
    /// Rejects generation mismatches between `request` and `runtime` so one request
    /// never mixes runtime generations.
    pub fn from_request(
        request: &RequestDescription,
        runtime: &RuntimeHandle,
    ) -> Result<Self, RoutingError> {
        if request.generation() != runtime.generation() {
            return Err(RoutingError::GenerationMismatch {
                request_generation: request.generation(),
                snapshot_generation: runtime.generation(),
            });
        }
        Self::new(
            request.method().clone(),
            request.authority(),
            request.path(),
            runtime.clone(),
        )
    }

    /// Constructs a validated [`RoutingInput`] bound to `runtime`.
    pub fn new(
        method: HttpMethod,
        authority: Option<&str>,
        path: impl AsRef<str>,
        runtime: RuntimeHandle,
    ) -> Result<Self, RoutingError> {
        let (host, port) = match authority {
            Some(raw) => {
                let (parsed_host, parsed_port) = parse_authority(raw)?;
                (Some(parsed_host), parsed_port)
            }
            None => (None, None),
        };

        let raw_path = path.as_ref();
        validate_request_path(raw_path)?;

        Ok(Self {
            method,
            host,
            port,
            path: Arc::from(raw_path),
            runtime,
        })
    }

    /// Returns the validated HTTP method token.
    #[must_use]
    pub const fn method(&self) -> &HttpMethod {
        &self.method
    }

    /// Returns the normalized domain host extracted from request authority, if any.
    #[must_use]
    pub const fn host(&self) -> Option<&Host> {
        self.host.as_ref()
    }

    /// Returns the optional validated authority port, if one was present.
    #[must_use]
    pub const fn port(&self) -> Option<Port> {
        self.port
    }

    /// Returns the verbatim request path (without query string or normalization).
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns the request-pinned immutable runtime snapshot handle.
    #[must_use]
    pub const fn runtime(&self) -> &RuntimeHandle {
        &self.runtime
    }

    /// Returns the pinned runtime generation for this routing input.
    #[must_use]
    pub fn generation(&self) -> RuntimeGeneration {
        self.runtime.generation()
    }
}

/// Successful deterministic route match returned by a [`crate::routing::RouteMatcher`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDecision {
    route_id: RouteId,
    upstream_group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
}

impl RouteDecision {
    /// Creates a route decision bound to the resolved runtime generation.
    #[must_use]
    pub const fn new(
        route_id: RouteId,
        upstream_group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
    ) -> Self {
        Self {
            route_id,
            upstream_group_id,
            generation,
        }
    }

    /// Returns the matched route identifier.
    #[must_use]
    pub const fn route_id(&self) -> &RouteId {
        &self.route_id
    }

    /// Returns the target upstream group identifier configured on the matched route.
    #[must_use]
    pub const fn upstream_group_id(&self) -> &UpstreamGroupId {
        &self.upstream_group_id
    }

    /// Returns the runtime generation of the snapshot that produced this decision.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.generation
    }
}

/// Typed outcome of matching a [`RoutingInput`] against a pinned snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteMatchOutcome {
    /// Exactly one route matched with highest precedence.
    Matched(RouteDecision),
    /// No route in the pinned snapshot matched the request.
    NoRoute {
        /// Runtime generation of the evaluated snapshot.
        generation: RuntimeGeneration,
    },
}

impl RouteMatchOutcome {
    /// Returns the matched [`RouteDecision`] if a route matched.
    #[must_use]
    pub const fn decision(&self) -> Option<&RouteDecision> {
        match self {
            Self::Matched(decision) => Some(decision),
            Self::NoRoute { .. } => None,
        }
    }
}

/// Single eligibility-independent backend candidate exposed by WP-007 to WP-008.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BackendCandidate {
    id: BackendId,
    endpoint: UpstreamEndpoint,
}

impl BackendCandidate {
    /// Constructs a candidate from its validated domain [`Backend`].
    #[must_use]
    pub fn from_domain(backend: &Backend) -> Self {
        Self {
            id: backend.id().clone(),
            endpoint: backend.endpoint().clone(),
        }
    }

    /// Constructs a candidate from validated components.
    #[must_use]
    pub const fn new(id: BackendId, endpoint: UpstreamEndpoint) -> Self {
        Self { id, endpoint }
    }

    /// Returns the backend identifier.
    #[must_use]
    pub const fn id(&self) -> &BackendId {
        &self.id
    }

    /// Returns the configured upstream endpoint.
    #[must_use]
    pub const fn endpoint(&self) -> &UpstreamEndpoint {
        &self.endpoint
    }
}

/// Immutable, canonically ordered collection of configured backends for one [`UpstreamGroupId`].
///
/// Candidates are sorted by canonical ascending [`BackendId`] order (`ADR-006`) and preserve
/// distinct [`BackendId`] entries even when they share the same [`UpstreamEndpoint`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamCandidates {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    candidates: Arc<[BackendCandidate]>,
}

impl UpstreamCandidates {
    pub(crate) fn new(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        candidates: Vec<BackendCandidate>,
    ) -> Result<Self, RoutingError> {
        if candidates.is_empty() {
            return Err(RoutingError::InvalidUpstreamGroup {
                group_id,
                reason: Arc::from("upstream group contains zero backends"),
                generation,
            });
        }
        Ok(Self {
            group_id,
            generation,
            candidates: Arc::from(candidates.into_boxed_slice()),
        })
    }

    /// Returns the resolved upstream group identifier.
    #[must_use]
    pub const fn group_id(&self) -> &UpstreamGroupId {
        &self.group_id
    }

    /// Returns the runtime generation of the snapshot that resolved these candidates.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.generation
    }

    /// Returns the immutable candidate slice in canonical [`BackendId`] order.
    #[must_use]
    pub fn as_slice(&self) -> &[BackendCandidate] {
        &self.candidates
    }

    /// Returns the immutable candidate slice in canonical [`BackendId`] order.
    #[must_use]
    pub fn candidates(&self) -> &[BackendCandidate] {
        self.as_slice()
    }

    /// Returns the number of configured candidates in this group.
    #[must_use]
    pub fn len(&self) -> usize {
        self.candidates.len()
    }

    /// Always returns `false` because valid upstream groups contain at least one candidate.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }
}

/// Combined route decision and upstream candidate set resolved from a single snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRoute {
    decision: RouteDecision,
    candidates: UpstreamCandidates,
}

impl ResolvedRoute {
    /// Constructs a resolved route pair.
    #[must_use]
    pub const fn new(decision: RouteDecision, candidates: UpstreamCandidates) -> Self {
        Self {
            decision,
            candidates,
        }
    }

    /// Returns the matched route decision.
    #[must_use]
    pub const fn decision(&self) -> &RouteDecision {
        &self.decision
    }

    /// Returns the ordered upstream backend candidates.
    #[must_use]
    pub const fn candidates(&self) -> &UpstreamCandidates {
        &self.candidates
    }

    /// Consumes this value into `(RouteDecision, UpstreamCandidates)`.
    #[must_use]
    pub fn into_parts(self) -> (RouteDecision, UpstreamCandidates) {
        (self.decision, self.candidates)
    }
}

fn validate_request_path(path: &str) -> Result<(), RoutingError> {
    if path.is_empty() {
        return Err(RoutingError::InvalidInput {
            reason: Arc::from("request path must not be empty"),
        });
    }
    if !path.starts_with('/') {
        return Err(RoutingError::InvalidInput {
            reason: Arc::from("request path must start with '/'"),
        });
    }
    if path.bytes().any(|b| {
        b < 0x20 || b == 0x7F || b.is_ascii_whitespace() || matches!(b, b'\\' | b'?' | b'#')
    }) {
        return Err(RoutingError::InvalidInput {
            reason: Arc::from("request path contains disallowed character"),
        });
    }
    Ok(())
}

fn parse_authority(raw: &str) -> Result<(Host, Option<Port>), RoutingError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RoutingError::InvalidInput {
            reason: Arc::from("authority must not be empty when provided"),
        });
    }
    if trimmed.len() > MAX_AUTHORITY_BYTES {
        return Err(RoutingError::InvalidInput {
            reason: Arc::from("authority exceeds 255 bytes"),
        });
    }
    if trimmed.bytes().any(|b| {
        b < 0x20
            || b == 0x7F
            || b.is_ascii_whitespace()
            || matches!(b, b'@' | b'/' | b'?' | b'#' | b'\\')
    }) {
        return Err(RoutingError::InvalidInput {
            reason: Arc::from("authority contains disallowed syntax"),
        });
    }

    if let Some(after_open) = trimmed.strip_prefix('[') {
        let Some((addr_str, remainder)) = after_open.split_once(']') else {
            return Err(RoutingError::InvalidInput {
                reason: Arc::from("unclosed IPv6 bracket in authority"),
            });
        };
        let ipv6 = Ipv6Addr::from_str(addr_str).map_err(|_| RoutingError::InvalidInput {
            reason: Arc::from("invalid IPv6 literal inside authority brackets"),
        })?;
        let port = if remainder.is_empty() {
            None
        } else if let Some(port_str) = remainder.strip_prefix(':') {
            Some(parse_port(port_str)?)
        } else {
            return Err(RoutingError::InvalidInput {
                reason: Arc::from("unexpected characters after bracketed IPv6 authority"),
            });
        };
        return Ok((Host::Ipv6(ipv6), port));
    }

    if trimmed.contains(']') {
        return Err(RoutingError::InvalidInput {
            reason: Arc::from("unexpected closing IPv6 bracket in authority"),
        });
    }

    let colon_count = trimmed.bytes().filter(|&b| b == b':').count();
    match colon_count {
        0 => {
            let host = Host::parse(trimmed).map_err(|_| RoutingError::InvalidInput {
                reason: Arc::from("invalid host in authority"),
            })?;
            Ok((host, None))
        }
        1 => {
            let Some((host_str, port_str)) = trimmed.split_once(':') else {
                return Err(RoutingError::InvalidInput {
                    reason: Arc::from("invalid host:port syntax"),
                });
            };
            if host_str.is_empty() {
                return Err(RoutingError::InvalidInput {
                    reason: Arc::from("authority missing host before ':port'"),
                });
            }
            let host = Host::parse(host_str).map_err(|_| RoutingError::InvalidInput {
                reason: Arc::from("invalid host before ':port'"),
            })?;
            let port = parse_port(port_str)?;
            Ok((host, Some(port)))
        }
        _ => {
            // Unbracketed IPv6 literal without trailing port (e.g. `::1`).
            let ipv6 = Ipv6Addr::from_str(trimmed).map_err(|_| RoutingError::InvalidInput {
                reason: Arc::from("invalid unbracketed IPv6 authority"),
            })?;
            Ok((Host::Ipv6(ipv6), None))
        }
    }
}

fn parse_port(port_str: &str) -> Result<Port, RoutingError> {
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(RoutingError::InvalidInput {
            reason: Arc::from("invalid authority port syntax"),
        });
    }
    Port::from_str(port_str).map_err(|_| RoutingError::InvalidInput {
        reason: Arc::from("authority port out of range 1..=65535"),
    })
}
