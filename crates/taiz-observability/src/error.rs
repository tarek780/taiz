//! Shared error conventions, metadata classification, and causal source preservation (`WP-009-O`).

use std::fmt;
use std::sync::Arc;

use thiserror::Error;

/// Top-level product error categories shared across all `taiz` crates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ErrorCategory {
    /// Syntax, domain invariant, or input validation error.
    Validation,
    /// Configuration or policy definition error.
    Configuration,
    /// Route resolution or snapshot consistency error.
    Routing,
    /// Load-balancing selection or reservation lease error.
    Selection,
    /// Health, circuit-breaker, bulkhead, shedding, or retry/budget error.
    Resilience,
    /// Downstream or upstream HTTP/transport failure.
    Transport,
    /// Engine preparation, startup, or shutdown lifecycle error.
    Lifecycle,
    /// Non-fatal telemetry/exporter pipeline error.
    Telemetry,
    /// Unexpected internal invariant or poisoned synchronization error.
    Internal,
}

impl ErrorCategory {
    /// Returns a stable lowercase label safe for logs and bounded dimensions.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Validation => "validation",
            Self::Configuration => "configuration",
            Self::Routing => "routing",
            Self::Selection => "selection",
            Self::Resilience => "resilience",
            Self::Transport => "transport",
            Self::Lifecycle => "lifecycle",
            Self::Telemetry => "telemetry",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Distinguishes expected operational outcomes from client errors and internal defects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKindClass {
    /// Expected runtime condition (circuit open, upstream connect refused, budget exhausted).
    ExpectedOperational,
    /// Triggered by invalid client input or client disconnection.
    ClientCaused,
    /// Unexpected invariant or poisoned synchronization lock.
    ProgrammingDefect,
}

/// Common metadata contract implemented by typed errors across `taiz` crates.
pub trait TaizErrorMetadata: std::error::Error {
    /// Returns the stable machine-readable error code (for example `"DOMAIN_INVALID_HOST"`).
    fn code_str(&self) -> &'static str;

    /// Returns the owning subsystem name (for example `"routing"`, `"lb"`, `"resilience"`).
    fn subsystem(&self) -> &'static str;

    /// Returns the operation context where this failure arose.
    fn operation(&self) -> &'static str;

    /// Returns the semantic error category.
    fn category(&self) -> ErrorCategory;

    /// Distinguishes operational outcomes, client failures, and internal defects.
    fn error_class(&self) -> ErrorKindClass;

    /// Indicates whether the failure is potentially safe to retry/fail over (subject to policy).
    fn is_retryable(&self) -> bool {
        false
    }
}

/// Cloneable, equality-comparable wrapper preserving a typed [`std::error::Error`] causal chain
/// across `Arc`-shared boundary errors without flattening causes into bare strings.
#[derive(Clone)]
pub struct SharedErrorSource(Arc<dyn std::error::Error + Send + Sync>);

impl SharedErrorSource {
    /// Wraps an owned concrete error into a cloneable causal source chain.
    #[must_use]
    pub fn new<E>(err: E) -> Self
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        Self(Arc::new(err))
    }

    /// Returns the underlying error trait object.
    #[must_use]
    pub fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
        self.0.as_ref()
    }
}

impl fmt::Debug for SharedErrorSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SharedErrorSource")
            .field(&self.0.to_string())
            .finish()
    }
}

impl fmt::Display for SharedErrorSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.0.as_ref(), f)
    }
}

impl std::error::Error for SharedErrorSource {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

impl PartialEq for SharedErrorSource {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.to_string() == other.to_string()
    }
}

impl Eq for SharedErrorSource {}

/// Typed errors produced by observability configuration, telemetry pipelines, and OTel boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ObservabilityError {
    /// Telemetry configuration parameters failed validation.
    #[error("invalid observability configuration: {reason}")]
    InvalidConfiguration {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Bounded telemetry queue saturated; event dropped without blocking caller.
    #[error("bounded telemetry queue saturated (capacity {capacity})")]
    QueueSaturated {
        /// Configured bounded capacity.
        capacity: usize,
    },
    /// Telemetry dispatcher is already shut down.
    #[error("telemetry dispatcher is shut down")]
    DispatcherStopped,
    /// Downstream telemetry exporter failed or timed out during export/flush.
    #[error("telemetry exporter failure during {operation}: {reason}")]
    ExporterFailed {
        /// Operation (`"export"`, `"flush"`, `"shutdown"`).
        operation: &'static str,
        /// Sanitized reason.
        reason: Arc<str>,
        /// Optional causal error preserved across boundary.
        #[source]
        source: Option<SharedErrorSource>,
    },
    /// Subscriber or provider initialization failed at the composition root.
    #[error("failed to initialize observability subscriber: {reason}")]
    SubscriberInitFailed {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
}

impl ObservabilityError {
    /// Returns a stable machine-readable code for [`ObservabilityError`].
    #[must_use]
    pub const fn code_str(&self) -> &'static str {
        match self {
            Self::InvalidConfiguration { .. } => "OBS_INVALID_CONFIGURATION",
            Self::QueueSaturated { .. } => "OBS_QUEUE_SATURATED",
            Self::DispatcherStopped => "OBS_DISPATCHER_STOPPED",
            Self::ExporterFailed { .. } => "OBS_EXPORTER_FAILED",
            Self::SubscriberInitFailed { .. } => "OBS_SUBSCRIBER_INIT_FAILED",
        }
    }
}

impl TaizErrorMetadata for ObservabilityError {
    fn code_str(&self) -> &'static str {
        ObservabilityError::code_str(self)
    }

    fn subsystem(&self) -> &'static str {
        "observability"
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::InvalidConfiguration { .. } => "configure",
            Self::QueueSaturated { .. } => "emit",
            Self::DispatcherStopped => "emit",
            Self::ExporterFailed { operation, .. } => operation,
            Self::SubscriberInitFailed { .. } => "init_subscriber",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidConfiguration { .. } => ErrorCategory::Configuration,
            Self::QueueSaturated { .. }
            | Self::DispatcherStopped
            | Self::ExporterFailed { .. }
            | Self::SubscriberInitFailed { .. } => ErrorCategory::Telemetry,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self {
            Self::InvalidConfiguration { .. } | Self::SubscriberInitFailed { .. } => {
                ErrorKindClass::ExpectedOperational
            }
            Self::QueueSaturated { .. } | Self::DispatcherStopped | Self::ExporterFailed { .. } => {
                ErrorKindClass::ExpectedOperational
            }
        }
    }
}
