//! Typed, engine-neutral network, DNS, socket, TLS, pool, and HTTP/3 errors (`WP-010`).

use std::fmt;
use std::sync::Arc;

use taiz_observability::{ErrorCategory, ErrorKindClass, SharedErrorSource, TaizErrorMetadata};
use thiserror::Error;

/// Stable machine-readable error codes for `taiz-network`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetworkErrorCode {
    /// Invalid listener, socket, DNS, TLS, pool, or HTTP/3 configuration.
    InvalidConfiguration,
    /// DNS lookup failed (NXDOMAIN, servfail, timeout, cancelled).
    DnsResolutionFailed,
    /// TCP/UDP/Unix socket bind or connect failed.
    SocketFailed,
    /// Operation timed out waiting on network I/O or resolution.
    Timeout,
    /// Operation was cancelled via shutdown/request cancellation token.
    Cancelled,
    /// TLS policy, certificate validation, expiry, or handshake failure.
    TlsFailed,
    /// Connection pool identity or security context mismatch.
    PoolIncompatible,
    /// Bounded connection/stream/UDP/cache limit reached.
    ResourceExhausted,
    /// Connection lifecycle is draining or closed and rejects new admissions.
    Draining,
    /// HTTP/3 or QUIC capability or transport failure.
    Http3Failed,
    /// Requested transport capability is unsupported by the active provider.
    UnsupportedCapability,
    /// Internal synchronization or invariant failure.
    InternalFailure,
}

impl NetworkErrorCode {
    /// Returns the stable machine-readable error code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidConfiguration => "NETWORK_INVALID_CONFIGURATION",
            Self::DnsResolutionFailed => "NETWORK_DNS_RESOLUTION_FAILED",
            Self::SocketFailed => "NETWORK_SOCKET_FAILED",
            Self::Timeout => "NETWORK_TIMEOUT",
            Self::Cancelled => "NETWORK_CANCELLED",
            Self::TlsFailed => "NETWORK_TLS_FAILED",
            Self::PoolIncompatible => "NETWORK_POOL_INCOMPATIBLE",
            Self::ResourceExhausted => "NETWORK_RESOURCE_EXHAUSTED",
            Self::Draining => "NETWORK_DRAINING",
            Self::Http3Failed => "NETWORK_HTTP3_FAILED",
            Self::UnsupportedCapability => "NETWORK_UNSUPPORTED_CAPABILITY",
            Self::InternalFailure => "NETWORK_INTERNAL_FAILURE",
        }
    }
}

impl fmt::Display for NetworkErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Fine-grained DNS failure classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DnsErrorKind {
    /// Name does not exist (eligible for bounded negative caching).
    NotFound,
    /// Resolver returned a temporary failure.
    TemporaryFailure,
    /// DNS lookup exceeded configured timeout.
    Timeout,
    /// DNS lookup was cancelled before completion.
    Cancelled,
    /// Resolver returned zero usable addresses.
    EmptyResponse,
    /// Internal resolver error.
    ResolverFailure,
}

impl DnsErrorKind {
    /// Returns a bounded lowercase label safe for metrics and logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::TemporaryFailure => "temporary_failure",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::EmptyResponse => "empty_response",
            Self::ResolverFailure => "resolver_failure",
        }
    }
}

/// Product-owned network error preserving error codes, metadata, and optional causal chains.
///
/// Never leaks Pingora, Quinn, h3, quiche, Tokio, or raw private key/credential material.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NetworkError {
    /// Invalid network, DNS, socket, TLS, pool, or HTTP/3 policy configuration.
    #[error("invalid network configuration: {reason}")]
    InvalidConfiguration {
        /// Bounded validation reason.
        reason: Arc<str>,
    },
    /// DNS resolution failure.
    #[error("dns resolution failed ({kind:?}): {reason}")]
    DnsResolutionFailed {
        /// DNS failure classification.
        kind: DnsErrorKind,
        /// Bounded diagnostic reason (no raw secrets).
        reason: Arc<str>,
    },
    /// TCP, UDP, or Unix socket failure.
    #[error("socket operation '{operation}' failed: {reason}")]
    SocketFailed {
        /// Operation context (`"bind"`, `"connect"`, `"read"`, `"write"`, `"configure"`).
        operation: &'static str,
        /// Bounded diagnostic reason.
        reason: Arc<str>,
        /// Optional preserved causal source.
        #[source]
        source: Option<SharedErrorSource>,
    },
    /// Network operation timed out.
    #[error("network operation '{operation}' timed out")]
    Timeout {
        /// Operation context.
        operation: &'static str,
    },
    /// Network operation cancelled.
    #[error("network operation '{operation}' cancelled")]
    Cancelled {
        /// Operation context.
        operation: &'static str,
    },
    /// TLS validation, policy, certificate expiry, or handshake failure.
    #[error("tls failure during '{operation}': {reason}")]
    TlsFailed {
        /// Operation context.
        operation: &'static str,
        /// Sanitized reason (never contains key bytes or certificates).
        reason: Arc<str>,
    },
    /// Attempted to reuse a pooled connection across incompatible identity/security contexts.
    #[error("incompatible connection pool reuse: {reason}")]
    PoolIncompatible {
        /// Bounded incompatibility reason.
        reason: Arc<str>,
    },
    /// Bounded connection, stream, UDP, or cache resource limit exhausted.
    #[error("network resource '{resource}' exhausted: {reason}")]
    ResourceExhausted {
        /// Bounded resource name.
        resource: &'static str,
        /// Bounded reason.
        reason: Arc<str>,
    },
    /// New connection rejected because listener/pool is draining or closed.
    #[error("network lifecycle rejected connection while draining: {reason}")]
    Draining {
        /// Bounded reason.
        reason: Arc<str>,
    },
    /// HTTP/3 or QUIC provider error.
    #[error("http/3 transport failure during '{operation}': {reason}")]
    Http3Failed {
        /// Operation context.
        operation: &'static str,
        /// Sanitized diagnostic reason.
        reason: Arc<str>,
    },
    /// Requested capability is unsupported by the active provider.
    #[error("unsupported network capability '{capability}': {reason}")]
    UnsupportedCapability {
        /// Capability name.
        capability: &'static str,
        /// Bounded explanation.
        reason: Arc<str>,
    },
    /// Unexpected internal synchronization or invariant failure.
    #[error("internal network failure: {reason}")]
    InternalFailure {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
}

impl NetworkError {
    /// Returns the stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> NetworkErrorCode {
        match self {
            Self::InvalidConfiguration { .. } => NetworkErrorCode::InvalidConfiguration,
            Self::DnsResolutionFailed { .. } => NetworkErrorCode::DnsResolutionFailed,
            Self::SocketFailed { .. } => NetworkErrorCode::SocketFailed,
            Self::Timeout { .. } => NetworkErrorCode::Timeout,
            Self::Cancelled { .. } => NetworkErrorCode::Cancelled,
            Self::TlsFailed { .. } => NetworkErrorCode::TlsFailed,
            Self::PoolIncompatible { .. } => NetworkErrorCode::PoolIncompatible,
            Self::ResourceExhausted { .. } => NetworkErrorCode::ResourceExhausted,
            Self::Draining { .. } => NetworkErrorCode::Draining,
            Self::Http3Failed { .. } => NetworkErrorCode::Http3Failed,
            Self::UnsupportedCapability { .. } => NetworkErrorCode::UnsupportedCapability,
            Self::InternalFailure { .. } => NetworkErrorCode::InternalFailure,
        }
    }
}

impl TaizErrorMetadata for NetworkError {
    fn code_str(&self) -> &'static str {
        self.code().as_str()
    }

    fn subsystem(&self) -> &'static str {
        "network"
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::InvalidConfiguration { .. } => "validate_config",
            Self::DnsResolutionFailed { .. } => "dns_resolve",
            Self::SocketFailed { operation, .. }
            | Self::Timeout { operation }
            | Self::Cancelled { operation }
            | Self::TlsFailed { operation, .. }
            | Self::Http3Failed { operation, .. } => operation,
            Self::PoolIncompatible { .. } => "check_pool_compatibility",
            Self::ResourceExhausted { .. } => "acquire_resource",
            Self::Draining { .. } => "admit_connection",
            Self::UnsupportedCapability { .. } => "check_capability",
            Self::InternalFailure { .. } => "network_internal",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidConfiguration { .. } | Self::UnsupportedCapability { .. } => {
                ErrorCategory::Configuration
            }
            Self::InternalFailure { .. } => ErrorCategory::Internal,
            Self::Draining { .. } => ErrorCategory::Lifecycle,
            _ => ErrorCategory::Transport,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self {
            Self::InternalFailure { .. } => ErrorKindClass::ProgrammingDefect,
            Self::Cancelled { .. } => ErrorKindClass::ClientCaused,
            _ => ErrorKindClass::ExpectedOperational,
        }
    }

    fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Timeout { .. }
                | Self::SocketFailed {
                    operation: "connect",
                    ..
                }
                | Self::DnsResolutionFailed {
                    kind: DnsErrorKind::TemporaryFailure | DnsErrorKind::Timeout,
                    ..
                }
        )
    }
}
