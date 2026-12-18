//! Engine lifecycle states, actions, and shutdown receipt (`proxy-engine-v1`).

use std::fmt;

/// Explicit lifecycle states of a [`crate::engine::ProxyEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineState {
    /// Engine instance created, not yet prepared with a `RuntimeHandle`.
    Created,
    /// Engine prepared against a `RuntimeHandle` and ready to start.
    Prepared,
    /// Engine is running.
    Running,
    /// Graceful shutdown has been requested; in-flight connections may still be draining.
    ShutdownRequested,
    /// Engine has stopped cleanly.
    Stopped,
    /// Engine encountered a preparation, startup, or shutdown failure.
    Failed,
}

impl EngineState {
    /// Returns a stable string representation for diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Prepared => "prepared",
            Self::Running => "running",
            Self::ShutdownRequested => "shutdown-requested",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

impl fmt::Display for EngineState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lifecycle operation attempted on a [`crate::engine::ProxyEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineAction {
    /// Prepare engine against a runtime snapshot handle.
    Prepare,
    /// Start a prepared engine.
    Start,
    /// Request graceful shutdown.
    RequestShutdown,
}

impl EngineAction {
    /// Returns a stable action name for diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Start => "start",
            Self::RequestShutdown => "request-shutdown",
        }
    }
}

impl fmt::Display for EngineAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Result returned by [`crate::engine::ProxyEngine::request_shutdown`].
///
/// Explicitly separates issuing a shutdown request from whether connections have finished
/// draining (`connections_drained()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShutdownReceipt {
    state: EngineState,
    connections_drained: bool,
    already_requested: bool,
}

impl ShutdownReceipt {
    /// Creates a shutdown receipt.
    #[must_use]
    pub const fn new(
        state: EngineState,
        connections_drained: bool,
        already_requested: bool,
    ) -> Self {
        Self {
            state,
            connections_drained,
            already_requested,
        }
    }

    /// Returns the engine lifecycle state after handling the shutdown request.
    #[must_use]
    pub const fn state(&self) -> EngineState {
        self.state
    }

    /// Returns `true` only if the engine verified all connections finished draining.
    ///
    /// A graceful shutdown request typically sets this to `false`.
    #[must_use]
    pub const fn connections_drained(&self) -> bool {
        self.connections_drained
    }

    /// Returns `true` when shutdown had already been requested or completed earlier.
    #[must_use]
    pub const fn already_requested(&self) -> bool {
        self.already_requested
    }
}
