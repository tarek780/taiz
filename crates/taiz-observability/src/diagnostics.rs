//! Separated internal operational health diagnostics (`WP-012` §13).
//!
//! Strictly separates process **liveness**, traffic **readiness**, and **telemetry exporter**
//! health so collector outages NEVER mark the proxy unready.

/// Process liveness verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivenessStatus {
    /// Process event loop and runtime state are alive.
    Alive,
    /// Process is critically impaired and should be restarted.
    Unhealthy,
}

/// Traffic readiness verdict (independent from telemetry exporter status!).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadinessStatus {
    /// Ready to accept proxy traffic.
    Ready,
    /// Not ready (e.g. draining, bootstrapping, or missing active runtime generation).
    NotReady,
}

/// Telemetry exporter pipeline health (informational only; never blocks Data Plane).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExporterHealthStatus {
    /// Running locally without a remote collector.
    LocalOnly,
    /// Remote exporter healthy with headroom.
    Healthy,
    /// Exporter experiencing drops, saturation, or collector errors.
    Degraded,
}

/// Consolidated internal operational health snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationalDiagnostics {
    /// Process liveness.
    pub liveness: LivenessStatus,
    /// Traffic readiness (unaffected by `exporter_health`).
    pub readiness: ReadinessStatus,
    /// Exporter health status.
    pub exporter_health: ExporterHealthStatus,
    /// Total telemetry events dropped since start.
    pub dropped_telemetry_events: u64,
    /// Active runtime generation ID.
    pub active_generation: u64,
}

impl OperationalDiagnostics {
    /// Returns `true` when the proxy can accept traffic regardless of exporter outages.
    #[must_use]
    pub const fn accepts_traffic(&self) -> bool {
        matches!(self.liveness, LivenessStatus::Alive)
            && matches!(self.readiness, ReadinessStatus::Ready)
    }
}
