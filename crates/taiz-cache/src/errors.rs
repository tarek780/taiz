//! Typed cache errors with stable error codes and failure classifications (`WP-014`, `WP-015`).

use std::fmt;

use taiz_observability::{ErrorCategory, ErrorKindClass, SharedErrorSource, TaizErrorMetadata};
use thiserror::Error;

/// Stable machine-readable cache error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CacheErrorCode {
    /// Cache key construction or normalization failed.
    InvalidKey,
    /// Cache policy or configuration was invalid.
    InvalidPolicy,
    /// Entry exceeded configured maximum object or cache byte limit.
    CapacityExceeded,
    /// Operation timed out (e.g. single-flight wait or provider call).
    Timeout,
    /// Provider is temporarily unavailable or disconnected.
    Unavailable,
    /// Stored entry was corrupted or failed integrity validation.
    Corruption,
    /// Transient backend failure suitable for fail-open bypass.
    Transient,
    /// Permanent backend failure.
    Permanent,
    /// Single-flight waiter limit was exhausted.
    WaiterLimitExceeded,
    /// Operation cancelled.
    Cancelled,
    /// Cache provider is already shut down.
    Shutdown,
    /// Requested purge or invalidation target is invalid or exceeds bulk bounds.
    InvalidPurge,
    /// I/O error inside persistent provider.
    Io,
}

impl CacheErrorCode {
    /// Returns the stable uppercase identifier for this code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidKey => "CACHE_INVALID_KEY",
            Self::InvalidPolicy => "CACHE_INVALID_POLICY",
            Self::CapacityExceeded => "CACHE_CAPACITY_EXCEEDED",
            Self::Timeout => "CACHE_TIMEOUT",
            Self::Unavailable => "CACHE_UNAVAILABLE",
            Self::Corruption => "CACHE_CORRUPTION",
            Self::Transient => "CACHE_TRANSIENT",
            Self::Permanent => "CACHE_PERMANENT",
            Self::WaiterLimitExceeded => "CACHE_WAITER_LIMIT_EXCEEDED",
            Self::Cancelled => "CACHE_CANCELLED",
            Self::Shutdown => "CACHE_SHUTDOWN",
            Self::InvalidPurge => "CACHE_INVALID_PURGE",
            Self::Io => "CACHE_IO",
        }
    }
}

impl fmt::Display for CacheErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed cache error preserving source chains and observability metadata.
#[derive(Debug, Clone, Error)]
#[error("{code}: {message}")]
pub struct CacheError {
    /// Stable error code.
    pub code: CacheErrorCode,
    /// Redacted human-readable diagnostic (never contains secrets or raw cache keys).
    pub message: String,
    /// Optional underlying error source.
    #[source]
    pub source: Option<SharedErrorSource>,
}

impl CacheError {
    /// Creates a new [`CacheError`] with no underlying source.
    #[must_use]
    pub fn new(code: CacheErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            source: None,
        }
    }

    /// Attaches a type-erased underlying error source preserving its chain.
    #[must_use]
    pub fn with_source(mut self, source: impl std::error::Error + Send + Sync + 'static) -> Self {
        self.source = Some(SharedErrorSource::new(source));
        self
    }

    /// Returns `true` if this failure is transient/retriable.
    #[must_use]
    pub const fn is_transient(&self) -> bool {
        matches!(
            self.code,
            CacheErrorCode::Transient | CacheErrorCode::Timeout | CacheErrorCode::Unavailable
        )
    }
}

impl TaizErrorMetadata for CacheError {
    fn code_str(&self) -> &'static str {
        self.code.as_str()
    }

    fn subsystem(&self) -> &'static str {
        "cache"
    }

    fn operation(&self) -> &'static str {
        match self.code {
            CacheErrorCode::InvalidKey => "key_build",
            CacheErrorCode::InvalidPolicy => "policy_validate",
            CacheErrorCode::CapacityExceeded => "store",
            CacheErrorCode::Timeout => "wait",
            CacheErrorCode::Unavailable => "provider_call",
            CacheErrorCode::Corruption => "decode",
            CacheErrorCode::Transient | CacheErrorCode::Permanent => "provider_call",
            CacheErrorCode::WaiterLimitExceeded => "singleflight_acquire",
            CacheErrorCode::Cancelled => "cancel",
            CacheErrorCode::Shutdown => "shutdown",
            CacheErrorCode::InvalidPurge => "purge",
            CacheErrorCode::Io => "disk_io",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self.code {
            CacheErrorCode::InvalidKey | CacheErrorCode::InvalidPurge => ErrorCategory::Validation,
            CacheErrorCode::InvalidPolicy => ErrorCategory::Configuration,
            CacheErrorCode::CapacityExceeded | CacheErrorCode::WaiterLimitExceeded => {
                ErrorCategory::Resilience
            }
            CacheErrorCode::Timeout
            | CacheErrorCode::Unavailable
            | CacheErrorCode::Transient
            | CacheErrorCode::Io => ErrorCategory::Transport,
            CacheErrorCode::Corruption => ErrorCategory::Internal,
            CacheErrorCode::Permanent => ErrorCategory::Internal,
            CacheErrorCode::Cancelled | CacheErrorCode::Shutdown => ErrorCategory::Lifecycle,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self.code {
            CacheErrorCode::InvalidKey
            | CacheErrorCode::InvalidPolicy
            | CacheErrorCode::InvalidPurge => ErrorKindClass::ClientCaused,
            CacheErrorCode::Corruption => ErrorKindClass::ProgrammingDefect,
            _ => ErrorKindClass::ExpectedOperational,
        }
    }

    fn is_retryable(&self) -> bool {
        self.is_transient()
    }
}
