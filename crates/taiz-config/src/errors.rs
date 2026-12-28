//! Typed configuration, validation, reload, and rollback errors (`WP-011`).

use std::fmt;
use std::sync::Arc;

use taiz_domain::RuntimeGeneration;
use taiz_observability::{ErrorCategory, ErrorKindClass, SharedErrorSource, TaizErrorMetadata};
use thiserror::Error;

use crate::diagnostics::ValidationReport;

/// Stable machine-readable error codes for `taiz-config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConfigErrorCode {
    /// Failed to read a configuration source (file I/O, missing source, unsafe path).
    LoadFailed,
    /// Invalid TOML syntax or unsupported field type.
    ParseFailed,
    /// Unsupported configuration schema version.
    UnsupportedVersion,
    /// Structural, semantic, or cross-component validation failed.
    ValidationFailed,
    /// Secret reference could not be resolved safely.
    SecretResolutionFailed,
    /// Optimistic concurrency conflict during publication (expected generation mismatch).
    GenerationConflict,
    /// Resource preparation or compatibility check failed before publication.
    PreparationFailed,
    /// Requested rollback target generation is unavailable or ineligible.
    RollbackUnavailable,
    /// File watcher setup or polling error.
    WatcherFailed,
    /// Internal synchronization or invariant failure.
    InternalFailure,
}

impl ConfigErrorCode {
    /// Returns the stable machine-readable code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LoadFailed => "CONFIG_LOAD_FAILED",
            Self::ParseFailed => "CONFIG_PARSE_FAILED",
            Self::UnsupportedVersion => "CONFIG_UNSUPPORTED_VERSION",
            Self::ValidationFailed => "CONFIG_VALIDATION_FAILED",
            Self::SecretResolutionFailed => "CONFIG_SECRET_RESOLUTION_FAILED",
            Self::GenerationConflict => "CONFIG_GENERATION_CONFLICT",
            Self::PreparationFailed => "CONFIG_PREPARATION_FAILED",
            Self::RollbackUnavailable => "CONFIG_ROLLBACK_UNAVAILABLE",
            Self::WatcherFailed => "CONFIG_WATCHER_FAILED",
            Self::InternalFailure => "CONFIG_INTERNAL_FAILURE",
        }
    }
}

impl fmt::Display for ConfigErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Product-owned configuration error preserving metadata, source chains, and diagnostics.
///
/// Never includes raw private keys, credentials, or secret values.
#[derive(Debug, Clone, Error)]
pub enum ConfigError {
    /// Source loading failure.
    #[error("failed to load configuration from '{source_name}': {reason}")]
    LoadFailed {
        /// Logical source identifier (file path or provider name).
        source_name: Arc<str>,
        /// Bounded failure reason.
        reason: Arc<str>,
        /// Optional preserved causal error source.
        #[source]
        source: Option<SharedErrorSource>,
    },
    /// TOML parse or field type error.
    #[error("failed to parse configuration from '{source_name}' at '{field_path}': {reason}")]
    ParseFailed {
        /// Source identifier.
        source_name: Arc<str>,
        /// Dotted field path or `"<document>"`.
        field_path: Arc<str>,
        /// Sanitized parser diagnostic.
        reason: Arc<str>,
    },
    /// Schema version is outside supported compatibility range.
    #[error("unsupported config schema_version {found} (supported: {min}..={max})")]
    UnsupportedVersion {
        /// Found schema version.
        found: u32,
        /// Minimum supported version.
        min: u32,
        /// Maximum supported version.
        max: u32,
    },
    /// One or more structural, semantic, or cross-component validation failures.
    #[error("configuration validation failed with {} error(s)", report.error_count())]
    ValidationFailed {
        /// Full diagnostic report with field paths and codes.
        report: ValidationReport,
    },
    /// Secret reference resolution failed (never includes secret contents).
    #[error("failed to resolve secret reference '{secret_name}': {reason}")]
    SecretResolutionFailed {
        /// Logical secret reference name.
        secret_name: Arc<str>,
        /// Sanitized reason.
        reason: Arc<str>,
    },
    /// Optimistic concurrency conflict when publishing a new generation.
    #[error("generation conflict: expected active {expected}, actual active {actual}")]
    GenerationConflict {
        /// Caller's expected active generation.
        expected: RuntimeGeneration,
        /// Actual active generation preserved.
        actual: RuntimeGeneration,
    },
    /// Resource preparation failed prior to atomic publication.
    #[error("runtime resource preparation failed: {reason}")]
    PreparationFailed {
        /// Bounded failure reason.
        reason: Arc<str>,
    },
    /// Rollback target generation was not found or cannot be safely restored.
    #[error("rollback to generation {target} unavailable: {reason}")]
    RollbackUnavailable {
        /// Requested target generation.
        target: RuntimeGeneration,
        /// Bounded reason.
        reason: Arc<str>,
    },
    /// File watcher failure.
    #[error("configuration watcher failed: {reason}")]
    WatcherFailed {
        /// Bounded reason.
        reason: Arc<str>,
    },
    /// Unexpected internal synchronization failure.
    #[error("internal configuration failure: {reason}")]
    InternalFailure {
        /// Bounded reason.
        reason: Arc<str>,
    },
}

impl ConfigError {
    /// Returns the stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> ConfigErrorCode {
        match self {
            Self::LoadFailed { .. } => ConfigErrorCode::LoadFailed,
            Self::ParseFailed { .. } => ConfigErrorCode::ParseFailed,
            Self::UnsupportedVersion { .. } => ConfigErrorCode::UnsupportedVersion,
            Self::ValidationFailed { .. } => ConfigErrorCode::ValidationFailed,
            Self::SecretResolutionFailed { .. } => ConfigErrorCode::SecretResolutionFailed,
            Self::GenerationConflict { .. } => ConfigErrorCode::GenerationConflict,
            Self::PreparationFailed { .. } => ConfigErrorCode::PreparationFailed,
            Self::RollbackUnavailable { .. } => ConfigErrorCode::RollbackUnavailable,
            Self::WatcherFailed { .. } => ConfigErrorCode::WatcherFailed,
            Self::InternalFailure { .. } => ConfigErrorCode::InternalFailure,
        }
    }
}

impl TaizErrorMetadata for ConfigError {
    fn code_str(&self) -> &'static str {
        self.code().as_str()
    }

    fn subsystem(&self) -> &'static str {
        "config"
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::LoadFailed { .. } => "load",
            Self::ParseFailed { .. } => "parse",
            Self::UnsupportedVersion { .. } => "migrate",
            Self::ValidationFailed { .. } => "validate",
            Self::SecretResolutionFailed { .. } => "resolve_secret",
            Self::GenerationConflict { .. } => "publish_generation",
            Self::PreparationFailed { .. } => "prepare_resources",
            Self::RollbackUnavailable { .. } => "rollback",
            Self::WatcherFailed { .. } => "watch",
            Self::InternalFailure { .. } => "config_internal",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::InternalFailure { .. } => ErrorCategory::Internal,
            Self::GenerationConflict { .. } | Self::RollbackUnavailable { .. } => {
                ErrorCategory::Lifecycle
            }
            _ => ErrorCategory::Configuration,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self {
            Self::InternalFailure { .. } => ErrorKindClass::ProgrammingDefect,
            _ => ErrorKindClass::ExpectedOperational,
        }
    }
}
