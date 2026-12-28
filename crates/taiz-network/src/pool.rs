//! Connection pool identity & reuse compatibility policy (`WP-010` §3.4).
//!
//! Taiz intentionally **reuses** Pingora `0.9.1`'s upstream connection pool (`pingora-pool`)
//! instead of building a duplicate pool. This module owns the product-level reuse safety
//! invariant: two requests may share a pooled connection ONLY when backend identity,
//! endpoint, protocol, TLS security context fingerprint, and compatible runtime generation match.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamEndpoint};

use crate::contracts::TransportProtocol;
use crate::errors::NetworkError;

/// Strict identity key preventing cross-backend or cross-security-context connection reuse.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PoolIdentityKey {
    /// Logical backend identifier selected by LB.
    pub backend_id: BackendId,
    /// Upstream host/port/scheme endpoint.
    pub endpoint: UpstreamEndpoint,
    /// Negotiated application protocol.
    pub protocol: TransportProtocol,
    /// Canonical TLS policy/CA/mTLS identity fingerprint (`None` for plaintext HTTP).
    pub tls_context_fingerprint: Option<Arc<str>>,
    /// Runtime generation that configured this security context.
    pub generation: RuntimeGeneration,
}

impl PoolIdentityKey {
    /// Validates whether `other` may safely reuse a connection created for `self`.
    pub fn ensure_compatible(
        &self,
        other: &Self,
        allow_cross_generation: bool,
    ) -> Result<(), NetworkError> {
        if self.backend_id != other.backend_id {
            return Err(NetworkError::PoolIncompatible {
                reason: Arc::from("cross-backend connection reuse forbidden"),
            });
        }
        if self.endpoint != other.endpoint {
            return Err(NetworkError::PoolIncompatible {
                reason: Arc::from("upstream endpoint mismatch"),
            });
        }
        if self.protocol != other.protocol {
            return Err(NetworkError::PoolIncompatible {
                reason: Arc::from("protocol mismatch"),
            });
        }
        if self.tls_context_fingerprint != other.tls_context_fingerprint {
            return Err(NetworkError::PoolIncompatible {
                reason: Arc::from("TLS security context fingerprint mismatch"),
            });
        }
        if !allow_cross_generation && self.generation != other.generation {
            return Err(NetworkError::PoolIncompatible {
                reason: Arc::from("cross-generation connection reuse forbidden"),
            });
        }
        Ok(())
    }
}

/// Engine-neutral connection pool policy mapped to Pingora `PeerOptions` inside the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionPoolPolicy {
    /// Enables upstream connection reuse.
    pub enabled: bool,
    /// Maximum idle duration before an unused connection is evicted.
    pub idle_timeout: Duration,
    /// Soft cap on maximum pooled idle connections per backend identity.
    pub max_idle_per_backend: NonZeroUsize,
    /// Maximum concurrent HTTP/2 streams per pooled upstream connection.
    pub max_h2_streams: NonZeroUsize,
    /// Whether unchanged TLS/endpoint keys may reuse connections across runtime generations.
    /// Defaults to `false` (strict generation isolation) until verified identical.
    pub allow_cross_generation_reuse: bool,
}

impl ConnectionPoolPolicy {
    /// Validates non-zero idle timeout when pooling is enabled.
    pub fn validate(&self) -> Result<(), NetworkError> {
        if self.enabled && self.idle_timeout.is_zero() {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("pool idle_timeout must be non-zero when pooling is enabled"),
            });
        }
        Ok(())
    }
}

impl Default for ConnectionPoolPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_timeout: Duration::from_secs(60),
            max_idle_per_backend: NonZeroUsize::new(32).unwrap_or(NonZeroUsize::MIN),
            max_h2_streams: NonZeroUsize::new(100).unwrap_or(NonZeroUsize::MIN),
            allow_cross_generation_reuse: false,
        }
    }
}
