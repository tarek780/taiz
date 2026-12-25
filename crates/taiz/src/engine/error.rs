//! Typed engine abstraction errors (`proxy-engine-v1`).

use std::fmt;
use std::sync::Arc;

use crate::engine::capability::{Capability, CapabilityCondition};
use crate::engine::descriptor::EngineId;
use crate::engine::lifecycle::{EngineAction, EngineState};
use taiz_observability::{ErrorCategory, ErrorKindClass, TaizErrorMetadata};

/// Reason an engine descriptor or identifier was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DescriptorErrorKind {
    /// Engine identifier is empty.
    EmptyId,
    /// Engine identifier exceeds 64 bytes.
    IdTooLong,
    /// Engine identifier must start with an ASCII alphanumeric character.
    InvalidIdStart,
    /// Engine identifier contains disallowed characters (must not include `:` or whitespace).
    InvalidIdCharacter,
    /// Engine identifier contains consecutive dots (`..`).
    ConsecutiveDotsInId,
    /// Display name is empty or whitespace-only.
    EmptyDisplayName,
    /// Provided version string is empty or whitespace-only.
    EmptyVersionString,
}

impl fmt::Display for DescriptorErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyId => f.write_str("engine identifier must not be empty"),
            Self::IdTooLong => f.write_str("engine identifier exceeds 64 bytes"),
            Self::InvalidIdStart => {
                f.write_str("engine identifier must start with an ASCII alphanumeric character")
            }
            Self::InvalidIdCharacter => f.write_str(
                "engine identifier allows only ASCII alphanumeric, '.', '_', or '-' (must not contain ':')",
            ),
            Self::ConsecutiveDotsInId => {
                f.write_str("engine identifier must not contain consecutive dots '..'")
            }
            Self::EmptyDisplayName => f.write_str("engine display name must not be empty"),
            Self::EmptyVersionString => {
                f.write_str("engine or adapter version must not be empty when present")
            }
        }
    }
}

/// Reason a required capability failed compatibility validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityFailureReason {
    /// The engine reports the capability as unsupported.
    Unsupported,
    /// The engine reports conditional support, but the typed condition is not met.
    UnmetCondition {
        /// Typed condition required by the engine.
        condition: CapabilityCondition,
        /// Optional diagnostic note from the engine.
        note: Option<Arc<str>>,
    },
}

impl fmt::Display for CapabilityFailureReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("capability is unsupported by this engine"),
            Self::UnmetCondition {
                condition,
                note: Some(note),
            } => write!(f, "conditional requirement not met ({condition}): {note}"),
            Self::UnmetCondition {
                condition,
                note: None,
            } => write!(f, "conditional requirement not met ({condition})"),
        }
    }
}

/// Single unmet required capability recorded during deterministic negotiation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityMismatch {
    capability: Capability,
    reason: CapabilityFailureReason,
}

impl CapabilityMismatch {
    /// Creates a capability mismatch entry.
    #[must_use]
    pub const fn new(capability: Capability, reason: CapabilityFailureReason) -> Self {
        Self { capability, reason }
    }

    /// Returns the capability that failed validation.
    #[must_use]
    pub const fn capability(&self) -> Capability {
        self.capability
    }

    /// Returns the machine-readable failure reason.
    #[must_use]
    pub const fn reason(&self) -> &CapabilityFailureReason {
        &self.reason
    }
}

impl fmt::Display for CapabilityMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.capability, self.reason)
    }
}

/// Stable programmatic error codes for engine abstraction failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EngineErrorCode {
    /// Invalid engine descriptor or identifier.
    InvalidDescriptor,
    /// One or more required capabilities are unsupported.
    MissingRequiredCapability,
    /// One or more required conditional capabilities have unmet conditions.
    UnmetConditionalCapability,
    /// Combination of unsupported and unmet conditional required capabilities.
    IncompatibleCapabilities,
    /// Lifecycle operation attempted from a disallowed state.
    InvalidLifecycleTransition,
    /// Engine failed during preparation.
    PreparationFailed,
    /// Engine failed during startup.
    StartFailed,
    /// Engine failed during graceful shutdown request.
    ShutdownFailed,
    /// Engine-reported runtime/adapter failure outside lifecycle transition buckets.
    EngineReported,
}

impl EngineErrorCode {
    /// Returns a stable machine-readable code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidDescriptor => "ENGINE_INVALID_DESCRIPTOR",
            Self::MissingRequiredCapability => "ENGINE_MISSING_REQUIRED_CAPABILITY",
            Self::UnmetConditionalCapability => "ENGINE_UNMET_CONDITIONAL_CAPABILITY",
            Self::IncompatibleCapabilities => "ENGINE_INCOMPATIBLE_CAPABILITIES",
            Self::InvalidLifecycleTransition => "ENGINE_INVALID_LIFECYCLE_TRANSITION",
            Self::PreparationFailed => "ENGINE_PREPARATION_FAILED",
            Self::StartFailed => "ENGINE_START_FAILED",
            Self::ShutdownFailed => "ENGINE_SHUTDOWN_FAILED",
            Self::EngineReported => "ENGINE_REPORTED_FAILURE",
        }
    }
}

impl fmt::Display for EngineErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Product-owned engine error type; never exposes concrete engine crate error types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    /// Engine descriptor or identifier failed validation.
    InvalidDescriptor {
        /// Specific descriptor violation.
        reason: DescriptorErrorKind,
    },
    /// Required capabilities were unsupported or had unmet conditions.
    IncompatibleCapabilities {
        /// Deterministically ordered list of unmet required capabilities.
        mismatches: Vec<CapabilityMismatch>,
    },
    /// Lifecycle method called in an invalid state.
    InvalidLifecycleTransition {
        /// Current state of the engine.
        from: EngineState,
        /// Attempted lifecycle action.
        action: EngineAction,
    },
    /// Adapter failed during [`crate::engine::ProxyEngine::prepare`].
    PreparationFailed {
        /// Stable identifier of the failing engine.
        engine_id: EngineId,
        /// Sanitized diagnostic message.
        message: Arc<str>,
    },
    /// Adapter failed during [`crate::engine::ProxyEngine::start`].
    StartFailed {
        /// Stable identifier of the failing engine.
        engine_id: EngineId,
        /// Sanitized diagnostic message.
        message: Arc<str>,
    },
    /// Adapter failed during [`crate::engine::ProxyEngine::request_shutdown`].
    ShutdownFailed {
        /// Stable identifier of the failing engine.
        engine_id: EngineId,
        /// Sanitized diagnostic message.
        message: Arc<str>,
    },
    /// Adapter-reported failure not tied to a single lifecycle phase.
    EngineReported {
        /// Stable identifier of the reporting engine.
        engine_id: EngineId,
        /// Sanitized diagnostic message.
        message: Arc<str>,
    },
}

impl EngineError {
    /// Returns the stable programmatic error code for this error.
    #[must_use]
    pub fn code(&self) -> EngineErrorCode {
        match self {
            Self::InvalidDescriptor { .. } => EngineErrorCode::InvalidDescriptor,
            Self::IncompatibleCapabilities { mismatches } => {
                let mut has_unsupported = false;
                let mut has_unmet_condition = false;
                for mismatch in mismatches {
                    match mismatch.reason() {
                        CapabilityFailureReason::Unsupported => has_unsupported = true,
                        CapabilityFailureReason::UnmetCondition { .. } => {
                            has_unmet_condition = true
                        }
                    }
                }
                match (has_unsupported, has_unmet_condition) {
                    (true, false) => EngineErrorCode::MissingRequiredCapability,
                    (false, true) => EngineErrorCode::UnmetConditionalCapability,
                    _ => EngineErrorCode::IncompatibleCapabilities,
                }
            }
            Self::InvalidLifecycleTransition { .. } => EngineErrorCode::InvalidLifecycleTransition,
            Self::PreparationFailed { .. } => EngineErrorCode::PreparationFailed,
            Self::StartFailed { .. } => EngineErrorCode::StartFailed,
            Self::ShutdownFailed { .. } => EngineErrorCode::ShutdownFailed,
            Self::EngineReported { .. } => EngineErrorCode::EngineReported,
        }
    }

    /// Returns capability mismatches if this error resulted from capability negotiation.
    #[must_use]
    pub fn mismatches(&self) -> &[CapabilityMismatch] {
        match self {
            Self::IncompatibleCapabilities { mismatches } => mismatches,
            _ => &[],
        }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDescriptor { reason } => write!(f, "invalid engine descriptor: {reason}"),
            Self::IncompatibleCapabilities { mismatches } => {
                write!(f, "incompatible engine capabilities: ")?;
                for (idx, mismatch) in mismatches.iter().enumerate() {
                    if idx > 0 {
                        f.write_str("; ")?;
                    }
                    write!(f, "{mismatch}")?;
                }
                Ok(())
            }
            Self::InvalidLifecycleTransition { from, action } => {
                write!(
                    f,
                    "cannot perform engine action '{action}' from state '{from}'"
                )
            }
            Self::PreparationFailed { engine_id, message } => {
                write!(f, "engine '{engine_id}' preparation failed: {message}")
            }
            Self::StartFailed { engine_id, message } => {
                write!(f, "engine '{engine_id}' start failed: {message}")
            }
            Self::ShutdownFailed { engine_id, message } => {
                write!(f, "engine '{engine_id}' shutdown failed: {message}")
            }
            Self::EngineReported { engine_id, message } => {
                write!(f, "engine '{engine_id}' reported failure: {message}")
            }
        }
    }
}

impl std::error::Error for EngineError {}

impl TaizErrorMetadata for EngineError {
    fn code_str(&self) -> &'static str {
        self.code().as_str()
    }

    fn subsystem(&self) -> &'static str {
        "engine"
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::InvalidDescriptor { .. } => "validate_descriptor",
            Self::IncompatibleCapabilities { .. } => "negotiate_capabilities",
            Self::InvalidLifecycleTransition { .. } => "transition_lifecycle",
            Self::PreparationFailed { .. } => "prepare",
            Self::StartFailed { .. } => "start",
            Self::ShutdownFailed { .. } => "shutdown",
            Self::EngineReported { .. } => "runtime_report",
        }
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidDescriptor { .. } => ErrorCategory::Validation,
            Self::IncompatibleCapabilities { .. } => ErrorCategory::Configuration,
            Self::InvalidLifecycleTransition { .. }
            | Self::PreparationFailed { .. }
            | Self::StartFailed { .. }
            | Self::ShutdownFailed { .. } => ErrorCategory::Lifecycle,
            Self::EngineReported { .. } => ErrorCategory::Transport,
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        ErrorKindClass::ExpectedOperational
    }
}
