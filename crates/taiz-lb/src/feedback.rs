//! Post-selection feedback loop and RAII reservation leases (`WP-008` §3.2–3.3).
//!
//! Strictly distinguishes **active request reservations** (in-flight logical request
//! executions tracked here) from **open transport connections** (owned by WP-010).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::{
    AlgorithmLabel, CorrelationContext, MetricsRecorder, OutcomeLabel, TelemetryEvent,
    TelemetrySink,
};

use crate::algorithms::LoadBalancingAlgorithm;
use crate::error::LoadBalancerError;
use crate::model::{AlgorithmId, SelectionOutcome};

/// Failure classification carried inside [`SelectionFeedback`] for future adaptive algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelectionFailureClass {
    /// Connecting to selected backend failed before sending request bytes.
    ConnectFailed,
    /// Upstream attempt timed out.
    TimedOut,
    /// Upstream protocol/transport failed mid-flight.
    ProtocolFailure,
    /// Upstream returned a failure status code.
    UpstreamStatus,
    /// Downstream client cancelled or disconnected.
    ClientCancelled,
    /// Execution never started after selection (for example lease dropped early).
    RejectedBeforeExecution,
}

/// Terminal execution lifecycle distinction required by WP-008 §3.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelectionOutcomeKind {
    /// Upstream execution completed and produced a response.
    Completed,
    /// Execution failed due to upstream/transport error.
    Failed,
    /// Execution exceeded timeout budget.
    TimedOut,
    /// Downstream cancelled or aborted execution.
    Cancelled,
    /// Backend was selected and reserved, but upstream execution never started.
    NotExecuted,
}

impl SelectionOutcomeKind {
    /// Maps outcome kind into bounded [`OutcomeLabel`] for metrics.
    #[must_use]
    pub const fn as_metric_label(self) -> OutcomeLabel {
        match self {
            Self::Completed => OutcomeLabel::Success,
            Self::Failed => OutcomeLabel::UpstreamError,
            Self::TimedOut => OutcomeLabel::TimedOut,
            Self::Cancelled => OutcomeLabel::Cancelled,
            Self::NotExecuted => OutcomeLabel::NotExecuted,
        }
    }
}

/// Structured post-selection execution feedback delivered back to algorithms and observability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionFeedback {
    /// Target upstream group identifier.
    pub group_id: UpstreamGroupId,
    /// Selected backend identifier.
    pub backend_id: BackendId,
    /// Algorithm that performed the selection.
    pub algorithm_id: AlgorithmId,
    /// Pinned runtime generation.
    pub generation: RuntimeGeneration,
    /// Outcome classification.
    pub outcome: SelectionOutcomeKind,
    /// Observed execution duration from reservation acquisition until completion/release.
    pub latency: Duration,
    /// Failure classification when `outcome != Completed`.
    pub failure_class: Option<SelectionFailureClass>,
    /// Upstream HTTP status code, if headers were received.
    pub status_code: Option<u16>,
}

type BackendKey = (UpstreamGroupId, BackendId);

/// Concurrent tracker of active request reservations per `(UpstreamGroupId, BackendId)`.
///
/// Tracks logical request leases (`active_requests`), distinct from transport TCP/TLS connections.
#[derive(Debug, Default)]
pub struct ActiveRequestTracker {
    counters: Mutex<BTreeMap<BackendKey, Arc<AtomicU64>>>,
}

impl ActiveRequestTracker {
    /// Creates an empty reservation tracker.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns or initializes the atomic counter for `(group_id, backend_id)`.
    pub(crate) fn counter_for(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
    ) -> Result<Arc<AtomicU64>, LoadBalancerError> {
        let mut guard = self
            .counters
            .lock()
            .map_err(|_| LoadBalancerError::InternalFailure {
                reason: Arc::from("active request tracker mutex poisoned"),
                source: None,
            })?;
        Ok(Arc::clone(
            guard
                .entry((group_id.clone(), backend_id.clone()))
                .or_insert_with(|| Arc::new(AtomicU64::new(0))),
        ))
    }

    /// Returns current active request reservations count for `(group_id, backend_id)`.
    #[must_use]
    pub fn active_count(&self, group_id: &UpstreamGroupId, backend_id: &BackendId) -> u64 {
        self.counters
            .lock()
            .ok()
            .and_then(|g| {
                g.get(&(group_id.clone(), backend_id.clone()))
                    .map(|c| c.load(Ordering::Acquire))
            })
            .unwrap_or(0)
    }
}

/// RAII selection reservation lease guaranteeing atomic release and feedback delivery.
///
/// Prevents double-release and counter leaks across completion, failure, timeout,
/// cancellation, panic unwind, or drop before execution begins (`SelectionOutcomeKind::NotExecuted`).
pub struct SelectionLease {
    outcome: SelectionOutcome,
    started_at: Instant,
    active_counter: Option<Arc<AtomicU64>>,
    algorithm: Option<Arc<dyn LoadBalancingAlgorithm>>,
    metrics: Arc<dyn MetricsRecorder>,
    telemetry: Arc<dyn TelemetrySink>,
    correlation: Option<CorrelationContext>,
    finalized: AtomicBool,
}

impl std::fmt::Debug for SelectionLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectionLease")
            .field("outcome", &self.outcome)
            .field("finalized", &self.finalized.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl SelectionLease {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn acquire(
        outcome: SelectionOutcome,
        active_counter: Arc<AtomicU64>,
        algorithm: Arc<dyn LoadBalancingAlgorithm>,
        metrics: Arc<dyn MetricsRecorder>,
        telemetry: Arc<dyn TelemetrySink>,
        correlation: Option<CorrelationContext>,
    ) -> Self {
        active_counter.fetch_add(1, Ordering::AcqRel);
        metrics.add_active_reservations(1);
        tracing::debug!(
            subsystem = "load_balancing",
            op = "acquire_lease",
            group_id = %outcome.group_id(),
            backend_id = %outcome.backend_id(),
            algorithm = %outcome.algorithm_id(),
            generation = outcome.generation().value(),
            "acquired selection reservation lease"
        );
        Self {
            outcome,
            started_at: Instant::now(),
            active_counter: Some(active_counter),
            algorithm: Some(algorithm),
            metrics,
            telemetry,
            correlation,
            finalized: AtomicBool::new(false),
        }
    }

    /// Returns the underlying [`SelectionOutcome`].
    #[must_use]
    pub const fn selection(&self) -> &SelectionOutcome {
        &self.outcome
    }

    /// Returns the selected [`BackendId`].
    #[must_use]
    pub const fn backend_id(&self) -> &BackendId {
        self.outcome.backend_id()
    }

    /// Returns the current active reservation count on the bound backend counter.
    #[must_use]
    pub fn backend_active_reservations(&self) -> u64 {
        self.active_counter
            .as_ref()
            .map_or(0, |c| c.load(Ordering::Acquire))
    }

    /// Finalizes the lease after a completed upstream execution and returns [`SelectionFeedback`].
    pub fn complete(self, status_code: u16) -> Result<SelectionFeedback, LoadBalancerError> {
        self.finish_with(SelectionOutcomeKind::Completed, None, Some(status_code))
    }

    /// Finalizes the lease after a failed upstream execution.
    pub fn fail(
        self,
        failure_class: SelectionFailureClass,
        status_code: Option<u16>,
    ) -> Result<SelectionFeedback, LoadBalancerError> {
        self.finish_with(
            SelectionOutcomeKind::Failed,
            Some(failure_class),
            status_code,
        )
    }

    /// Finalizes the lease after an upstream timeout.
    pub fn timeout(self) -> Result<SelectionFeedback, LoadBalancerError> {
        self.finish_with(
            SelectionOutcomeKind::TimedOut,
            Some(SelectionFailureClass::TimedOut),
            None,
        )
    }

    /// Finalizes the lease after downstream cancellation.
    pub fn cancel(self) -> Result<SelectionFeedback, LoadBalancerError> {
        self.finish_with(
            SelectionOutcomeKind::Cancelled,
            Some(SelectionFailureClass::ClientCancelled),
            None,
        )
    }

    /// Explicitly marks that upstream execution never began after selection (`NotExecuted`).
    pub fn abort_unexecuted(self) -> Result<SelectionFeedback, LoadBalancerError> {
        self.finish_with(
            SelectionOutcomeKind::NotExecuted,
            Some(SelectionFailureClass::RejectedBeforeExecution),
            None,
        )
    }

    fn finish_with(
        self,
        kind: SelectionOutcomeKind,
        failure_class: Option<SelectionFailureClass>,
        status_code: Option<u16>,
    ) -> Result<SelectionFeedback, LoadBalancerError> {
        self.release_once(kind, failure_class, status_code)
    }

    fn release_once(
        &self,
        kind: SelectionOutcomeKind,
        failure_class: Option<SelectionFailureClass>,
        status_code: Option<u16>,
    ) -> Result<SelectionFeedback, LoadBalancerError> {
        if self.finalized.swap(true, Ordering::AcqRel) {
            return Err(LoadBalancerError::LeaseAlreadyFinalized {
                backend_id: self.outcome.backend_id().clone(),
            });
        }

        // Decrement reservation counter safely even if downstream telemetry fails.
        if let Some(counter) = &self.active_counter {
            counter.fetch_sub(1, Ordering::AcqRel);
        }
        self.metrics.add_active_reservations(-1);

        let latency = self.started_at.elapsed();
        let feedback = SelectionFeedback {
            group_id: self.outcome.group_id().clone(),
            backend_id: self.outcome.backend_id().clone(),
            algorithm_id: self.outcome.algorithm_id().clone(),
            generation: self.outcome.generation(),
            outcome: kind,
            latency,
            failure_class,
            status_code,
        };

        let metric_outcome = kind.as_metric_label();
        let algo_label = AlgorithmLabel::from_id(self.outcome.algorithm_id().as_str());
        self.metrics
            .record_selection_feedback(algo_label, metric_outcome, latency);

        if let Some(algo) = &self.algorithm {
            algo.on_feedback(&feedback);
        }

        let latency_ns = u64::try_from(latency.as_nanos()).unwrap_or(u64::MAX);
        if let Some(corr) = &self.correlation {
            let emit_res = self.telemetry.try_emit(TelemetryEvent::SelectionFeedback {
                request_id: corr.request_id(),
                trace_id: corr.trace_id(),
                group_id: feedback.group_id.clone(),
                backend_id: feedback.backend_id.clone(),
                algorithm: algo_label,
                outcome: metric_outcome,
                latency_ns,
            });
            if let Err(err) = emit_res {
                tracing::debug!(
                    subsystem = "load_balancing",
                    op = "release_lease",
                    error_code = err.code_str(),
                    "selection feedback telemetry emission dropped (data plane unaffected)"
                );
            }
        }

        Ok(feedback)
    }
}

impl Drop for SelectionLease {
    fn drop(&mut self) {
        if !self.finalized.load(Ordering::Acquire) {
            let _ = self.release_once(
                SelectionOutcomeKind::NotExecuted,
                Some(SelectionFailureClass::RejectedBeforeExecution),
                None,
            );
        }
    }
}
