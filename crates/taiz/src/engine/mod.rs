//! Product-owned, engine-neutral proxy engine abstraction (`proxy-engine-v1`).
//!
//! Concrete engine adapters (such as the planned Pingora adapter in WP-005) implement
//! [`ProxyEngine`] while keeping engine-specific types, async runtimes, and socket/OS
//! details encapsulated behind the adapter boundary.
//!
//! Snapshot publication remains exclusively owned by [`crate::runtime::RuntimeStore`].
//! [`ProxyEngine::prepare`] receives an immutable [`RuntimeHandle`] and must never
//! mutate or republish snapshots.

pub mod capability;
pub mod descriptor;
pub mod error;
pub mod lifecycle;
pub mod pingora;

pub use capability::{
    Capability, CapabilityCondition, CapabilityContext, CapabilityNegotiationStatus,
    CapabilityRequirement, CapabilitySet, CapabilitySupport, NegotiatedCapabilities,
    RequirementLevel, negotiate_capabilities,
};
pub use descriptor::{EngineDescriptor, EngineId};
pub use error::{
    CapabilityFailureReason, CapabilityMismatch, DescriptorErrorKind, EngineError, EngineErrorCode,
};
pub use lifecycle::{EngineAction, EngineState, ShutdownReceipt};
pub use pingora::{PingoraConfig, PingoraEngine};

use crate::runtime::RuntimeHandle;

/// Product-owned contract implemented by concrete proxy engine adapters.
///
/// # Lifecycle invariants
///
/// - Initial state is [`EngineState::Created`].
/// - [`ProxyEngine::prepare`] transitions `Created -> Prepared` on success, or to
///   [`EngineState::Failed`] on failure. Repeated `prepare` calls outside `Created`
///   must return [`EngineError::InvalidLifecycleTransition`].
/// - [`ProxyEngine::start`] is valid only in [`EngineState::Prepared`], transitioning
///   to [`EngineState::Running`] on success or [`EngineState::Failed`] on failure.
/// - [`ProxyEngine::request_shutdown`] is valid in [`EngineState::Running`] (transitioning
///   to [`EngineState::ShutdownRequested`] or [`EngineState::Stopped`]) and is idempotent
///   in [`EngineState::ShutdownRequested`] / [`EngineState::Stopped`] (`already_requested = true`).
///   Calling `request_shutdown` in unstarted or failed states (`Created`, `Prepared`,
///   `Failed`) must return [`EngineError::InvalidLifecycleTransition`].
/// - A shutdown request must not set `connections_drained = true` unless the adapter
///   actually verified draining completed.
pub trait ProxyEngine {
    /// Returns the adapter's validated engine descriptor.
    fn descriptor(&self) -> &EngineDescriptor;

    /// Returns the actual capabilities supported by this engine build and configuration.
    fn capabilities(&self) -> &CapabilitySet;

    /// Returns the current lifecycle state of this engine instance.
    fn state(&self) -> EngineState;

    /// Validates requested startup capabilities deterministically against [`Self::capabilities`].
    fn validate_capabilities(
        &self,
        requirements: &[CapabilityRequirement],
        context: &CapabilityContext,
    ) -> Result<NegotiatedCapabilities, EngineError> {
        negotiate_capabilities(self.capabilities(), requirements, context)
    }

    /// Prepares the engine using an immutable WP-003 [`RuntimeHandle`].
    ///
    /// Adapters must not mutate the handle or create a second snapshot store.
    fn prepare(&mut self, handle: RuntimeHandle) -> Result<(), EngineError>;

    /// Starts a prepared engine.
    fn start(&mut self) -> Result<(), EngineError>;

    /// Requests graceful shutdown of a running engine.
    fn request_shutdown(&mut self) -> Result<ShutdownReceipt, EngineError>;
}
