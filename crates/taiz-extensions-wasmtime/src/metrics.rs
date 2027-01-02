//! Bounded, low-cardinality atomic metrics for Wasmtime extension execution (`WP-018`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Atomic counters tracking extension lifecycle and sandbox enforcement outcomes.
#[derive(Debug, Default)]
pub struct ExtensionMetrics {
    loads: AtomicU64,
    invocations: AtomicU64,
    traps: AtomicU64,
    fuel_exhausted: AtomicU64,
    deadlines: AtomicU64,
    capability_denials: AtomicU64,
    concurrency_rejected: AtomicU64,
    malformed_outputs: AtomicU64,
}

/// Point-in-time snapshot of [`ExtensionMetrics`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExtensionMetricsSnapshot {
    /// Successful extension loads/reloads.
    pub loads: u64,
    /// Total guest invocations attempted.
    pub invocations: u64,
    /// Guest traps isolated safely.
    pub traps: u64,
    /// Invocations stopped by instruction fuel exhaustion.
    pub fuel_exhausted: u64,
    /// Invocations interrupted by epoch deadline timer.
    pub deadlines: u64,
    /// Calls denied by default-deny capability enforcement.
    pub capability_denials: u64,
    /// Calls rejected because `max_concurrent_invocations` was reached.
    pub concurrency_rejected: u64,
    /// Outputs rejected due to invalid/forbidden header or status codes.
    pub malformed_outputs: u64,
}

impl ExtensionMetrics {
    /// Allocates a new shared [`ExtensionMetrics`] instance.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub(crate) fn inc_loads(&self) {
        self.loads.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn inc_invocations(&self) {
        self.invocations.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn inc_traps(&self) {
        self.traps.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn inc_fuel_exhausted(&self) {
        self.fuel_exhausted.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn inc_deadlines(&self) {
        self.deadlines.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn inc_capability_denials(&self) {
        self.capability_denials.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn inc_concurrency_rejected(&self) {
        self.concurrency_rejected.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn inc_malformed_outputs(&self) {
        self.malformed_outputs.fetch_add(1, Ordering::Relaxed);
    }

    /// Returns a point-in-time snapshot of extension metrics.
    #[must_use]
    pub fn snapshot(&self) -> ExtensionMetricsSnapshot {
        ExtensionMetricsSnapshot {
            loads: self.loads.load(Ordering::Relaxed),
            invocations: self.invocations.load(Ordering::Relaxed),
            traps: self.traps.load(Ordering::Relaxed),
            fuel_exhausted: self.fuel_exhausted.load(Ordering::Relaxed),
            deadlines: self.deadlines.load(Ordering::Relaxed),
            capability_denials: self.capability_denials.load(Ordering::Relaxed),
            concurrency_rejected: self.concurrency_rejected.load(Ordering::Relaxed),
            malformed_outputs: self.malformed_outputs.load(Ordering::Relaxed),
        }
    }
}
