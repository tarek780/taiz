//! Typed extension runtime errors with stable codes and `TaizErrorMetadata` (`WP-018`).

use std::fmt;

use taiz_observability::{ErrorCategory, ErrorKindClass, SharedErrorSource, TaizErrorMetadata};
use thiserror::Error;

/// Stable machine-readable error codes emitted by `taiz-extensions-wasmtime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExtensionErrorCode {
    /// Manifest failed TOML parsing or schema validation.
    InvalidManifest,
    /// Duplicate extension identifier detected.
    DuplicateExtensionId,
    /// Declared ABI version is not supported by this runtime.
    UnsupportedAbi,
    /// Artifact SHA-256 digest mismatch.
    DigestMismatch,
    /// Wasm compilation failed.
    CompileFailed,
    /// Host import linking failed.
    LinkFailed,
    /// Wasm instantiation failed.
    InstantiateFailed,
    /// Guest execution trapped (e.g. unreachable, out-of-bounds, div-by-zero).
    GuestTrap,
    /// Guest exhausted its configured instruction fuel budget.
    FuelExhausted,
    /// Guest exceeded wall-clock deadline and was interrupted by epoch timer.
    DeadlineExceeded,
    /// Guest exceeded its configured linear memory limit.
    MemoryLimitExceeded,
    /// Guest attempted to invoke a host capability not granted in its manifest.
    CapabilityDenied,
    /// Extension exceeded `max_concurrent_invocations`.
    ConcurrencyLimitExceeded,
    /// Guest returned malformed output or violated header injection/hop-by-hop rules.
    MalformedOutput,
    /// Extension is disabled, draining, or not found.
    Unavailable,
}

impl ExtensionErrorCode {
    /// Returns the stable uppercase error identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidManifest => "EXT_INVALID_MANIFEST",
            Self::DuplicateExtensionId => "EXT_DUPLICATE_ID",
            Self::UnsupportedAbi => "EXT_UNSUPPORTED_ABI",
            Self::DigestMismatch => "EXT_DIGEST_MISMATCH",
            Self::CompileFailed => "EXT_COMPILE_FAILED",
            Self::LinkFailed => "EXT_LINK_FAILED",
            Self::InstantiateFailed => "EXT_INSTANTIATE_FAILED",
            Self::GuestTrap => "EXT_GUEST_TRAP",
            Self::FuelExhausted => "EXT_FUEL_EXHAUSTED",
            Self::DeadlineExceeded => "EXT_DEADLINE_EXCEEDED",
            Self::MemoryLimitExceeded => "EXT_MEMORY_LIMIT_EXCEEDED",
            Self::CapabilityDenied => "EXT_CAPABILITY_DENIED",
            Self::ConcurrencyLimitExceeded => "EXT_CONCURRENCY_LIMIT_EXCEEDED",
            Self::MalformedOutput => "EXT_MALFORMED_OUTPUT",
            Self::Unavailable => "EXT_UNAVAILABLE",
        }
    }
}

impl fmt::Display for ExtensionErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed extension runtime error preserving optional source chains.
#[derive(Debug, Clone, Error)]
#[error("{code}: {message}")]
pub struct ExtensionError {
    /// Stable error code.
    pub code: ExtensionErrorCode,
    /// Redacted human-readable diagnostic (never contains secrets or raw payloads).
    pub message: String,
    /// Optional underlying source error.
    #[source]
    pub source: Option<SharedErrorSource>,
}

impl ExtensionError {
    /// Creates a new [`ExtensionError`].
    #[must_use]
    pub fn new(code: ExtensionErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            source: None,
        }
    }

    /// Attaches a type-erased underlying source error.
    #[must_use]
    pub fn with_source(mut self, source: impl std::error::Error + Send + Sync + 'static) -> Self {
        self.source = Some(SharedErrorSource::new(source));
        self
    }
}

impl TaizErrorMetadata for ExtensionError {
    fn code_str(&self) -> &'static str {
        self.code.as_str()
    }

    fn subsystem(&self) -> &'static str {
        "extensions"
    }

    fn operation(&self) -> &'static str {
        match self.code {
            ExtensionErrorCode::InvalidManifest
            | ExtensionErrorCode::DuplicateExtensionId
            | ExtensionErrorCode::UnsupportedAbi
            | ExtensionErrorCode::DigestMismatch => "manifest_validate",
            ExtensionErrorCode::CompileFailed => "compile",
            ExtensionErrorCode::LinkFailed => "link",
            ExtensionErrorCode::InstantiateFailed => "instantiate",
            ExtensionErrorCode::GuestTrap
            | ExtensionErrorCode::FuelExhausted
            | ExtensionErrorCode::DeadlineExceeded
            | ExtensionErrorCode::MemoryLimitExceeded
            | ExtensionErrorCode::CapabilityDenied
            | ExtensionErrorCode::MalformedOutput => "invoke",
            ExtensionErrorCode::ConcurrencyLimitExceeded => "acquire_slot",
            ExtensionErrorCode::Unavailable => "lookup",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self.code {
            ExtensionErrorCode::InvalidManifest
            | ExtensionErrorCode::DuplicateExtensionId
            | ExtensionErrorCode::UnsupportedAbi
            | ExtensionErrorCode::DigestMismatch => ErrorCategory::Configuration,
            ExtensionErrorCode::ConcurrencyLimitExceeded
            | ExtensionErrorCode::FuelExhausted
            | ExtensionErrorCode::DeadlineExceeded
            | ExtensionErrorCode::MemoryLimitExceeded => ErrorCategory::Resilience,
            ExtensionErrorCode::CapabilityDenied | ExtensionErrorCode::MalformedOutput => {
                ErrorCategory::Validation
            }
            ExtensionErrorCode::Unavailable => ErrorCategory::Lifecycle,
            _ => ErrorCategory::Internal,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self.code {
            ExtensionErrorCode::InvalidManifest
            | ExtensionErrorCode::DuplicateExtensionId
            | ExtensionErrorCode::UnsupportedAbi
            | ExtensionErrorCode::DigestMismatch
            | ExtensionErrorCode::CapabilityDenied
            | ExtensionErrorCode::MalformedOutput => ErrorKindClass::ClientCaused,
            _ => ErrorKindClass::ExpectedOperational,
        }
    }
}
