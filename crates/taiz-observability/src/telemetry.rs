//! Bounded, failure-isolated async telemetry event pipeline (`WP-009-O`).
//!
//! Guarantees that collector outages, slow exporters, or queue saturation NEVER
//! block data-plane request processing or break health/LB/resilience guarantees.

use std::collections::VecDeque;
use std::fmt;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use taiz_domain::{BackendId, RouteId, RuntimeGeneration, UpstreamGroupId};

use crate::correlation::{RequestId, TraceId};
use crate::error::ObservabilityError;
use crate::metrics::{
    AlgorithmLabel, BreakerLabel, HealthLabel, MetricsRecorder, NoopMetricsRecorder, OutcomeLabel,
    RejectionLabel, ReloadOutcomeLabel,
};

/// Bounded operational event forwarded asynchronously to a [`TelemetryExporter`].
///
/// Never stores headers, cookies, credentials, payloads, or arbitrary URL strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelemetryEvent {
    /// Backend health transition.
    HealthTransition {
        /// Trace ID for correlation.
        trace_id: TraceId,
        /// Upstream group ID.
        group_id: UpstreamGroupId,
        /// Backend ID.
        backend_id: BackendId,
        /// Runtime generation.
        generation: RuntimeGeneration,
        /// Previous state.
        from: HealthLabel,
        /// New state.
        to: HealthLabel,
    },
    /// Circuit breaker state transition.
    CircuitTransition {
        /// Trace ID for correlation.
        trace_id: TraceId,
        /// Upstream group ID.
        group_id: UpstreamGroupId,
        /// Backend ID.
        backend_id: BackendId,
        /// Monotonic breaker epoch.
        epoch: u64,
        /// Previous state.
        from: BreakerLabel,
        /// New state.
        to: BreakerLabel,
    },
    /// Retry decision evaluation.
    RetryEvaluated {
        /// Optional HTTP request ID.
        request_id: Option<RequestId>,
        /// Trace ID.
        trace_id: TraceId,
        /// Upstream group ID.
        group_id: UpstreamGroupId,
        /// 1-based attempt number.
        attempt: u32,
        /// Whether retry/failover was approved.
        approved: bool,
        /// Bounded denial reason tag.
        reason: &'static str,
    },
    /// Statistical outlier ejection/recovery transition.
    OutlierTransition {
        /// Upstream group ID.
        group_id: UpstreamGroupId,
        /// Backend ID.
        backend_id: BackendId,
        /// Runtime generation.
        generation: RuntimeGeneration,
        /// `true` when ejected, `false` when recovered.
        ejected: bool,
    },
    /// Admission rejection (bulkhead, concurrency limit, load shedding).
    AdmissionRejected {
        /// Optional HTTP request ID.
        request_id: Option<RequestId>,
        /// Trace ID.
        trace_id: TraceId,
        /// Rejection reason classification.
        kind: RejectionLabel,
    },
    /// Post-selection load-balancing feedback.
    SelectionFeedback {
        /// Optional HTTP request ID.
        request_id: Option<RequestId>,
        /// Trace ID.
        trace_id: TraceId,
        /// Upstream group ID.
        group_id: UpstreamGroupId,
        /// Backend ID.
        backend_id: BackendId,
        /// Algorithm label.
        algorithm: AlgorithmLabel,
        /// Bounded outcome.
        outcome: OutcomeLabel,
        /// Execution latency in nanoseconds.
        latency_ns: u64,
    },
    /// Runtime snapshot reload outcome.
    RuntimeReload {
        /// Target generation.
        generation: RuntimeGeneration,
        /// Reload result classification.
        outcome: ReloadOutcomeLabel,
    },
    /// Route / dispatch correlation event.
    RouteMatched {
        /// Optional HTTP request ID.
        request_id: Option<RequestId>,
        /// Trace ID.
        trace_id: TraceId,
        /// Matched route ID.
        route_id: RouteId,
        /// Target upstream group ID.
        group_id: UpstreamGroupId,
        /// Pinned generation.
        generation: RuntimeGeneration,
    },
}

/// Queue overflow policy when bounded telemetry buffer is saturated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackpressurePolicy {
    /// Drop the incoming newest event without blocking caller threads (default).
    #[default]
    DropNewest,
    /// Evict the oldest queued event to retain fresher events without blocking.
    DropOldest,
}

/// Bounded telemetry dispatcher configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TelemetryPipelineConfig {
    /// Maximum buffered events before [`BackpressurePolicy`] drops events.
    pub max_queue_capacity: NonZeroUsize,
    /// Maximum events sent in a single `export_batch` call.
    pub max_batch_size: NonZeroUsize,
    /// Overflow behavior when saturated.
    pub backpressure: BackpressurePolicy,
}

impl Default for TelemetryPipelineConfig {
    fn default() -> Self {
        Self {
            max_queue_capacity: NonZeroUsize::new(1024).unwrap_or(NonZeroUsize::MIN),
            max_batch_size: NonZeroUsize::new(64).unwrap_or(NonZeroUsize::MIN),
            backpressure: BackpressurePolicy::DropNewest,
        }
    }
}

/// Failure-isolated telemetry exporter trait implemented by WP-012 OTLP or test exporters.
pub trait TelemetryExporter: Send + Sync {
    /// Exports a bounded slice of events. Returning `Err` isolates the failure cleanly.
    fn export_batch(&self, events: &[TelemetryEvent]) -> Result<(), ObservabilityError>;

    /// Flushes any exporter-side buffers during graceful shutdown.
    fn flush(&self) -> Result<(), ObservabilityError> {
        Ok(())
    }
}

/// Test exporter capturing all delivered batches in memory safely.
#[derive(Debug, Default)]
pub struct InMemoryTelemetryExporter {
    events: Mutex<Vec<TelemetryEvent>>,
    flushed: AtomicBool,
}

impl InMemoryTelemetryExporter {
    /// Creates an empty in-memory exporter.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a cloned snapshot of all exported events so far.
    #[must_use]
    pub fn exported_events(&self) -> Vec<TelemetryEvent> {
        self.events.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Returns whether `flush` has been invoked cleanly.
    #[must_use]
    pub fn was_flushed(&self) -> bool {
        self.flushed.load(Ordering::Acquire)
    }
}

impl TelemetryExporter for InMemoryTelemetryExporter {
    fn export_batch(&self, events: &[TelemetryEvent]) -> Result<(), ObservabilityError> {
        if let Ok(mut guard) = self.events.lock() {
            guard.extend_from_slice(events);
        }
        Ok(())
    }

    fn flush(&self) -> Result<(), ObservabilityError> {
        self.flushed.store(true, Ordering::Release);
        Ok(())
    }
}

/// Non-blocking sink interface consumed by `taiz-lb`, `taiz-resilience`, and `taiz`.
pub trait TelemetrySink: Send + Sync {
    /// Attempts to submit an event non-blockingly. Never blocks caller threads.
    fn try_emit(&self, event: TelemetryEvent) -> Result<(), ObservabilityError>;
}

/// No-op sink for local operation without telemetry export.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopTelemetrySink;

impl TelemetrySink for NoopTelemetrySink {
    fn try_emit(&self, _event: TelemetryEvent) -> Result<(), ObservabilityError> {
        Ok(())
    }
}

#[derive(Debug)]
struct QueueState {
    queue: VecDeque<TelemetryEvent>,
    stopped: bool,
    flushed_generation: u64,
    flush_requested_generation: u64,
}

/// Bounded asynchronous telemetry dispatcher running a dedicated background drain thread.
///
/// Guarantees:
/// - `try_emit` is non-blocking (never awaits a collector or exporter I/O).
/// - Saturated queues drop according to `BackpressurePolicy` and increment drop metrics.
/// - Exporter panics or `Err` results increment failure counters and never break callers.
/// - `shutdown(timeout)` drains queued events cleanly within bounded time.
pub struct BoundedTelemetryDispatcher {
    cfg: TelemetryPipelineConfig,
    state: Arc<(Mutex<QueueState>, Condvar, Condvar)>,
    metrics: Arc<dyn MetricsRecorder>,
    dropped_count: AtomicU64,
    export_failures: AtomicU64,
    stop_flag: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for BoundedTelemetryDispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoundedTelemetryDispatcher")
            .field("max_queue_capacity", &self.cfg.max_queue_capacity)
            .field("dropped_count", &self.dropped_count.load(Ordering::Relaxed))
            .field(
                "export_failures",
                &self.export_failures.load(Ordering::Relaxed),
            )
            .finish_non_exhaustive()
    }
}

impl BoundedTelemetryDispatcher {
    /// Starts a bounded dispatcher draining batches to `exporter` with isolated error accounting.
    pub fn start(
        cfg: TelemetryPipelineConfig,
        exporter: Arc<dyn TelemetryExporter>,
        metrics: Arc<dyn MetricsRecorder>,
    ) -> Result<Arc<Self>, ObservabilityError> {
        let state = Arc::new((
            Mutex::new(QueueState {
                queue: VecDeque::with_capacity(cfg.max_queue_capacity.get().min(256)),
                stopped: false,
                flushed_generation: 0,
                flush_requested_generation: 0,
            }),
            Condvar::new(),
            Condvar::new(),
        ));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let dropped_counter = Arc::new(AtomicU64::new(0));
        let failure_counter = Arc::new(AtomicU64::new(0));

        let st = Arc::clone(&state);
        let exp = Arc::clone(&exporter);
        let met = Arc::clone(&metrics);
        let stop = Arc::clone(&stop_flag);
        let fc = Arc::clone(&failure_counter);
        let batch_cap = cfg.max_batch_size.get();

        let join = thread::Builder::new()
            .name("taiz-telemetry-drain".to_string())
            .spawn(move || Self::worker_loop(st, exp, met, stop, fc, batch_cap))
            .map_err(|err| ObservabilityError::SubscriberInitFailed {
                reason: Arc::from(format!("failed to spawn telemetry worker: {err}")),
            })?;

        let _ = dropped_counter;
        Ok(Arc::new(Self {
            cfg,
            state,
            metrics,
            dropped_count: AtomicU64::new(0),
            export_failures: AtomicU64::new(0),
            stop_flag,
            worker: Mutex::new(Some(join)),
        }))
    }

    /// Starts a bounded dispatcher with a no-op metrics recorder.
    pub fn start_with_exporter(
        cfg: TelemetryPipelineConfig,
        exporter: Arc<dyn TelemetryExporter>,
    ) -> Result<Arc<Self>, ObservabilityError> {
        Self::start(cfg, exporter, Arc::new(NoopMetricsRecorder))
    }

    /// Returns total number of dropped events due to saturation or shutdown.
    #[must_use]
    pub fn dropped_events(&self) -> u64 {
        self.dropped_count.load(Ordering::Acquire)
    }

    /// Returns total number of isolated exporter failures (observed either by worker or shutdown).
    #[must_use]
    pub fn export_failures(&self) -> u64 {
        self.export_failures.load(Ordering::Acquire)
    }

    /// Flushes queued events and stops the worker within `timeout`.
    /// Returns `Ok(true)` if cleanly drained and joined, `Ok(false)` if timed out.
    pub fn shutdown(&self, timeout: Duration) -> Result<bool, ObservabilityError> {
        self.stop_flag.store(true, Ordering::Release);
        let (lock, work_cv, done_cv) = &*self.state;
        let deadline = Instant::now() + timeout;

        {
            let mut guard = lock
                .lock()
                .map_err(|_| ObservabilityError::ExporterFailed {
                    operation: "shutdown",
                    reason: Arc::from("telemetry queue mutex poisoned"),
                    source: None,
                })?;
            guard.stopped = true;
            guard.flush_requested_generation = guard.flush_requested_generation.saturating_add(1);
            let target_gen = guard.flush_requested_generation;
            work_cv.notify_all();

            while guard.flushed_generation < target_gen {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Ok(false);
                }
                let (next_guard, wait_res) =
                    done_cv.wait_timeout(guard, remaining).map_err(|_| {
                        ObservabilityError::ExporterFailed {
                            operation: "shutdown",
                            reason: Arc::from("telemetry shutdown condvar wait failed"),
                            source: None,
                        }
                    })?;
                guard = next_guard;
                if wait_res.timed_out() && guard.flushed_generation < target_gen {
                    return Ok(false);
                }
            }
        }

        if let Ok(mut worker_guard) = self.worker.lock()
            && let Some(join) = worker_guard.take()
        {
            let _ = join.join();
        }
        Ok(true)
    }

    fn worker_loop(
        state: Arc<(Mutex<QueueState>, Condvar, Condvar)>,
        exporter: Arc<dyn TelemetryExporter>,
        metrics: Arc<dyn MetricsRecorder>,
        stop: Arc<AtomicBool>,
        failure_counter: Arc<AtomicU64>,
        batch_cap: usize,
    ) {
        let (lock, work_cv, done_cv) = &*state;
        let mut batch = Vec::with_capacity(batch_cap);

        loop {
            batch.clear();
            let (should_stop, flush_gen) = {
                let Ok(mut guard) = lock.lock() else {
                    return;
                };
                while guard.queue.is_empty() && !guard.stopped && !stop.load(Ordering::Acquire) {
                    let Ok(next) = work_cv.wait(guard) else {
                        return;
                    };
                    guard = next;
                }
                for _ in 0..batch_cap {
                    let Some(ev) = guard.queue.pop_front() else {
                        break;
                    };
                    batch.push(ev);
                }
                (
                    guard.stopped && guard.queue.is_empty(),
                    guard.flush_requested_generation,
                )
            };

            if !batch.is_empty() {
                let export_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    exporter.export_batch(&batch)
                }));
                let failed = match export_res {
                    Ok(Ok(())) => false,
                    Ok(Err(_)) | Err(_) => true,
                };
                if failed {
                    let dropped = u64::try_from(batch.len()).unwrap_or(u64::MAX);
                    failure_counter.fetch_add(1, Ordering::Relaxed);
                    metrics.record_telemetry_drop(dropped);
                }
            }

            if should_stop {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| exporter.flush()));
                if let Ok(mut guard) = lock.lock() {
                    guard.flushed_generation = flush_gen;
                    done_cv.notify_all();
                }
                return;
            }
        }
    }
}

impl Drop for BoundedTelemetryDispatcher {
    fn drop(&mut self) {
        let _ = self.shutdown(Duration::from_millis(250));
    }
}

impl TelemetrySink for BoundedTelemetryDispatcher {
    fn try_emit(&self, event: TelemetryEvent) -> Result<(), ObservabilityError> {
        if self.stop_flag.load(Ordering::Acquire) {
            self.dropped_count.fetch_add(1, Ordering::Relaxed);
            self.metrics.record_telemetry_drop(1);
            return Err(ObservabilityError::DispatcherStopped);
        }

        let (lock, work_cv, _) = &*self.state;
        let Ok(mut guard) = lock.lock() else {
            self.dropped_count.fetch_add(1, Ordering::Relaxed);
            self.metrics.record_telemetry_drop(1);
            return Err(ObservabilityError::ExporterFailed {
                operation: "emit",
                reason: Arc::from("telemetry queue mutex poisoned"),
                source: None,
            });
        };

        if guard.stopped {
            self.dropped_count.fetch_add(1, Ordering::Relaxed);
            self.metrics.record_telemetry_drop(1);
            return Err(ObservabilityError::DispatcherStopped);
        }

        let cap = self.cfg.max_queue_capacity.get();
        if guard.queue.len() >= cap {
            match self.cfg.backpressure {
                BackpressurePolicy::DropNewest => {
                    self.dropped_count.fetch_add(1, Ordering::Relaxed);
                    self.metrics.record_telemetry_drop(1);
                    return Err(ObservabilityError::QueueSaturated { capacity: cap });
                }
                BackpressurePolicy::DropOldest => {
                    let _ = guard.queue.pop_front();
                    self.dropped_count.fetch_add(1, Ordering::Relaxed);
                    self.metrics.record_telemetry_drop(1);
                }
            }
        }

        guard.queue.push_back(event);
        work_cv.notify_one();
        Ok(())
    }
}
