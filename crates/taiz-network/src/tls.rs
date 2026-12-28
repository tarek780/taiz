//! Engine-neutral TLS & mTLS policy, redacted material handling, and expiry monitoring (`WP-010` §3.5).
//!
//! Enforces secure defaults (`verify_cert = true`, `verify_hostname = true`,
//! `allow_insecure_skip_verify = false`, minimum TLS 1.2; TLS 1.3 required for HTTP/3)
//! and guarantees private key material never leaks into `Debug`, logs, errors, or telemetry.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::errors::NetworkError;

/// Supported TLS protocol versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TlsVersion {
    /// TLS 1.2.
    Tls12,
    /// TLS 1.3 (required for HTTP/3 / QUIC).
    Tls13,
}

impl TlsVersion {
    /// Returns a bounded label safe for metrics and logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tls12 => "tls1.2",
            Self::Tls13 => "tls1.3",
        }
    }
}

/// Redacted wrapper for sensitive TLS private key bytes/PEM.
///
/// `Debug` output NEVER prints key contents.
#[derive(Clone, PartialEq, Eq)]
pub struct RedactedPrivateKey(Arc<[u8]>);

impl RedactedPrivateKey {
    /// Wraps private key material validating it is non-empty.
    pub fn try_new(bytes: impl Into<Arc<[u8]>>) -> Result<Self, NetworkError> {
        let arc: Arc<[u8]> = bytes.into();
        if arc.is_empty() {
            return Err(NetworkError::TlsFailed {
                operation: "load_private_key",
                reason: Arc::from("private key material must not be empty"),
            });
        }
        Ok(Self(arc))
    }

    /// Exposes raw bytes strictly for passing into a TLS provider adapter.
    #[must_use]
    pub fn expose_for_adapter(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for RedactedPrivateKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RedactedPrivateKey(<redacted>)")
    }
}

/// Certificate metadata used for rotation and expiration monitoring without exposing secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateMetadata {
    /// Canonical SHA-256 fingerprint label (safe for pool keying & diagnostics).
    pub fingerprint: Arc<str>,
    /// Optional SNI/DNS names covered by the certificate.
    pub dns_names: Vec<Arc<str>>,
    /// Expiration timestamp (`notAfter`).
    pub expires_at: SystemTime,
}

impl CertificateMetadata {
    /// Returns remaining validity duration relative to `now`, or `Duration::ZERO` if expired.
    #[must_use]
    pub fn remaining_validity(&self, now: SystemTime) -> Duration {
        self.expires_at
            .duration_since(now)
            .unwrap_or(Duration::ZERO)
    }

    /// Returns `true` if certificate is expired at `now`.
    #[must_use]
    pub fn is_expired(&self, now: SystemTime) -> bool {
        now >= self.expires_at
    }

    /// Returns `true` if certificate expires within `warning_window` from `now`.
    #[must_use]
    pub fn is_expiring_within(&self, now: SystemTime, warning_window: Duration) -> bool {
        self.remaining_validity(now) <= warning_window
    }
}

/// Complete validated TLS material bundle (cert chain + redacted key + optional custom CA/mTLS).
#[derive(Clone, PartialEq, Eq)]
pub struct TlsMaterial {
    /// Public certificate chain bytes (PEM/DER).
    pub cert_chain_pem: Arc<[u8]>,
    /// Redacted private key bytes (never logged or debug-printed).
    pub private_key: RedactedPrivateKey,
    /// Optional custom CA trust bundle bytes (PEM).
    pub custom_ca_pem: Option<Arc<[u8]>>,
    /// Public expiration & fingerprint metadata.
    pub metadata: CertificateMetadata,
}

impl fmt::Debug for TlsMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsMaterial")
            .field("fingerprint", &self.metadata.fingerprint)
            .field("expires_at", &self.metadata.expires_at)
            .field("has_custom_ca", &self.custom_ca_pem.is_some())
            .field("private_key", &self.private_key)
            .finish()
    }
}

/// Engine-neutral TLS & mTLS policy with secure-by-default verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsPolicy {
    /// Minimum accepted TLS version (default: TLS 1.2).
    pub min_version: TlsVersion,
    /// Maximum accepted TLS version (default: TLS 1.3).
    pub max_version: TlsVersion,
    /// Verify peer certificate chain (default: `true`; never disable by default).
    pub verify_cert: bool,
    /// Verify peer hostname against SNI/SAN (default: `true`).
    pub verify_hostname: bool,
    /// Optional explicit SNI override for upstream connections.
    pub sni_override: Option<Arc<str>>,
    /// Ordered ALPN protocol list (e.g. `["h2", "http/1.1"]` or `["h3"]`).
    pub alpn_protocols: Vec<Arc<str>>,
    /// Require client certificate verification (mTLS).
    pub require_client_cert: bool,
    /// Explicit warning horizon for certificate expiration monitoring.
    pub expiry_warning_window: Duration,
    /// Optional identity/context fingerprint distinguishing custom CA / mTLS trust stores for pool reuse.
    pub context_fingerprint: Option<Arc<str>>,
}

impl TlsPolicy {
    /// Validates TLS policy invariants.
    pub fn validate(&self) -> Result<(), NetworkError> {
        if self.min_version > self.max_version {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("tls min_version must not exceed max_version"),
            });
        }
        if !self.verify_cert && self.verify_hostname {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from(
                    "verify_hostname cannot be enabled while verify_cert is disabled",
                ),
            });
        }
        if let Some(sni) = self.sni_override.as_deref()
            && sni.trim().is_empty()
        {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("tls sni_override must not be empty"),
            });
        }
        Ok(())
    }

    /// Returns a strict TLS 1.3-only policy suitable for HTTP/3 / QUIC (`ALPN: h3`).
    #[must_use]
    pub fn http3_default() -> Self {
        Self {
            min_version: TlsVersion::Tls13,
            max_version: TlsVersion::Tls13,
            verify_cert: true,
            verify_hostname: true,
            sni_override: None,
            alpn_protocols: vec![Arc::from("h3")],
            require_client_cert: false,
            expiry_warning_window: Duration::from_secs(7 * 24 * 3600),
            context_fingerprint: None,
        }
    }
}

impl Default for TlsPolicy {
    fn default() -> Self {
        Self {
            min_version: TlsVersion::Tls12,
            max_version: TlsVersion::Tls13,
            verify_cert: true,
            verify_hostname: true,
            sni_override: None,
            alpn_protocols: vec![Arc::from("h2"), Arc::from("http/1.1")],
            require_client_cert: false,
            expiry_warning_window: Duration::from_secs(7 * 24 * 3600),
            context_fingerprint: None,
        }
    }
}

/// Engine-neutral TLS provider abstraction supporting validation, certificate rotation,
/// and expiration inspection without leaking `rustls`/`openssl`/`boringssl` types.
pub trait TlsProvider: Send + Sync {
    /// Returns the provider identifier (e.g. `"rustls"`).
    fn provider_name(&self) -> &'static str;

    /// Validates a [`TlsPolicy`] and optional [`TlsMaterial`] before activating it.
    fn validate_policy(
        &self,
        policy: &TlsPolicy,
        material: Option<&TlsMaterial>,
    ) -> Result<(), NetworkError>;

    /// Rotates active certificate material atomically without dropping existing connections.
    fn rotate_material(&self, next: TlsMaterial) -> Result<(), NetworkError>;
}

/// Default policy validator & expiration monitor enforcing secure defaults and redaction.
#[derive(Debug, Default)]
pub struct PolicyTlsValidator {
    active_fingerprint: std::sync::Mutex<Option<Arc<str>>>,
}

impl PolicyTlsValidator {
    /// Creates a new [`PolicyTlsValidator`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the currently installed certificate fingerprint (non-sensitive).
    #[must_use]
    pub fn active_fingerprint(&self) -> Option<Arc<str>> {
        self.active_fingerprint.lock().ok().and_then(|g| g.clone())
    }
}

impl TlsProvider for PolicyTlsValidator {
    fn provider_name(&self) -> &'static str {
        "policy-validator"
    }

    fn validate_policy(
        &self,
        policy: &TlsPolicy,
        material: Option<&TlsMaterial>,
    ) -> Result<(), NetworkError> {
        policy.validate()?;
        if let Some(mat) = material {
            if mat.cert_chain_pem.is_empty() {
                return Err(NetworkError::TlsFailed {
                    operation: "validate_material",
                    reason: Arc::from("certificate chain must not be empty"),
                });
            }
            if mat.metadata.is_expired(SystemTime::now()) {
                return Err(NetworkError::TlsFailed {
                    operation: "validate_material",
                    reason: Arc::from("certificate is expired"),
                });
            }
        }
        if policy.require_client_cert && material.and_then(|m| m.custom_ca_pem.as_ref()).is_none() {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("mTLS requires a configured client CA bundle"),
            });
        }
        Ok(())
    }

    fn rotate_material(&self, next: TlsMaterial) -> Result<(), NetworkError> {
        if next.metadata.is_expired(SystemTime::now()) {
            return Err(NetworkError::TlsFailed {
                operation: "rotate_material",
                reason: Arc::from("refusing to rotate to an expired certificate"),
            });
        }
        let mut guard =
            self.active_fingerprint
                .lock()
                .map_err(|_| NetworkError::InternalFailure {
                    reason: Arc::from("tls validator lock poisoned"),
                })?;
        tracing::info!(
            subsystem = "network",
            operation = "tls_rotate",
            fingerprint = %next.metadata.fingerprint,
            "rotated active TLS certificate metadata"
        );
        *guard = Some(next.metadata.fingerprint);
        Ok(())
    }
}
