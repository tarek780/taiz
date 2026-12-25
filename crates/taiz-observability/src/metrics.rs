//! Bounded-cardinality operational metrics foundation (`WP-009-O`).
//!
//! All metric labels are strongly-typed finite enumerations (`OutcomeLabel`,
//! `SubsystemLabel`, `AlgorithmLabel`, etc.). Unbounded dimensions such as
//! `RequestId`, `TraceId`, raw URLs, or arbitrary strings cannot be emitted as labels.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

/// Bounded subsystem label for metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubsystemLabel {
    /// HTTP pipeline admission & relay.
    HttpPipeline,
    /// Routing & upstream group resolution.
    Routing,
    /// Load balancing & selection leases.
    LoadBalancing,
    /// Health & resilience policies.
    Resilience,
    /// Runtime snapshot publication & reloads.
    Runtime,
    /// Pingora adapter lifecycle.
    Adapter,
    /// Observability internal dispatcher.
    Observability,
}

impl SubsystemLabel {
    /// Returns the bounded lowercase label string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HttpPipeline => "http_pipeline",
            Self::Routing => "routing",
            Self::LoadBalancing => "load_balancing",
            Self::Resilience => "resilience",
            Self::Runtime => "runtime",
            Self::Adapter => "adapter",
            Self::Observability => "observability",
        }
    }
}

/// Bounded request / attempt / selection outcome label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeLabel {
    /// Operation completed successfully.
    Success,
    /// Client-side error (4xx or malformed input).
    ClientError,
    /// Downstream client cancelled or disconnected.
    Cancelled,
    /// Upstream error or connection failure.
    UpstreamError,
    /// Rejected by resilience/admission control (circuit open, bulkhead, load shed).
    Rejected,
    /// Selection lease dropped before request execution started.
    NotExecuted,
    /// Timed out waiting on upstream.
    TimedOut,
}

impl OutcomeLabel {
    /// Returns the bounded lowercase label string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::ClientError => "client_error",
            Self::Cancelled => "cancelled",
            Self::UpstreamError => "upstream_error",
            Self::Rejected => "rejected",
            Self::NotExecuted => "not_executed",
            Self::TimedOut => "timed_out",
        }
    }
}

/// Bounded HTTP status class (prevents arbitrary numeric status cardinality creep).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StatusClassLabel {
    /// `1xx` informational.
    Info1xx,
    /// `2xx` success.
    Success2xx,
    /// `3xx` redirection.
    Redirect3xx,
    /// `4xx` client error.
    ClientError4xx,
    /// `5xx` server error.
    ServerError5xx,
    /// Status unknown / connection error before headers.
    None,
}

impl StatusClassLabel {
    /// Maps a numeric HTTP status code into one of 6 bounded status classes.
    #[must_use]
    pub const fn from_status(status: Option<u16>) -> Self {
        match status {
            Some(100..=199) => Self::Info1xx,
            Some(200..=299) => Self::Success2xx,
            Some(300..=399) => Self::Redirect3xx,
            Some(400..=499) => Self::ClientError4xx,
            Some(500..=599) => Self::ServerError5xx,
            _ => Self::None,
        }
    }
}

/// Bounded load-balancing algorithm label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlgorithmLabel {
    /// Cyclic round-robin.
    RoundRobin,
    /// Smooth weighted round-robin.
    WeightedRoundRobin,
    /// Unbiased random.
    Random,
    /// Registered custom extension algorithm (aggregated under one bounded label).
    Custom,
}

impl AlgorithmLabel {
    /// Maps a validated algorithm identifier string to a bounded label.
    #[must_use]
    pub fn from_id(id: &str) -> Self {
        match id {
            "round-robin" => Self::RoundRobin,
            "weighted-round-robin" => Self::WeightedRoundRobin,
            "random" => Self::Random,
            _ => Self::Custom,
        }
    }
}

/// Bounded health state label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HealthLabel {
    /// Initial / unprobed.
    Unknown,
    /// Healthy.
    Healthy,
    /// Unhealthy.
    Unhealthy,
}

/// Bounded circuit-breaker state label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BreakerLabel {
    /// Closed (normal admission).
    Closed,
    /// Open (cooldown rejection).
    Open,
    /// Half-open (bounded trials).
    HalfOpen,
}

/// Bounded rejection reason label across bulkhead, concurrency limiting, and load shedding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RejectionLabel {
    /// Bulkhead saturation.
    BulkheadFull,
    /// Concurrency limit reached.
    ConcurrencyLimit,
    /// Load shedding triggered (priority or deadline).
    LoadShedding,
    /// Circuit breaker open / half-open saturated.
    CircuitOpen,
    /// Unhealthy or outlier-ejected backends left none eligible.
    NoEligibleBackends,
    /// Rate limit gate rejected admission.
    RateLimited,
}

/// Bounded runtime reload outcome label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReloadOutcomeLabel {
    /// Candidate snapshot published atomically.
    Published,
    /// Candidate generation was equal/older than active (LKG preserved).
    RejectedNotNewer,
    /// Generation counter exhausted (`u64::MAX`).
    RejectedExhausted,
    /// Writer lock poisoned or snapshot validation failed (LKG preserved).
    FailedPreservedLkg,
}

/// Thin internal metrics abstraction shared across data-plane crates without coupling to OTLP SDKs.
pub trait MetricsRecorder: Send + Sync {
    /// Records a completed or failed downstream HTTP request with latency and status class.
    fn record_request(&self, outcome: OutcomeLabel, status: StatusClassLabel, latency: Duration);

    /// Records an upstream attempt result with latency.
    fn record_upstream_attempt(
        &self,
        outcome: OutcomeLabel,
        status: StatusClassLabel,
        latency: Duration,
    );

    /// Records a backend selection decision for an algorithm.
    fn record_backend_selection(&self, algorithm: AlgorithmLabel, outcome: OutcomeLabel);

    /// Records post-selection feedback & execution latency.
    fn record_selection_feedback(
        &self,
        algorithm: AlgorithmLabel,
        outcome: OutcomeLabel,
        latency: Duration,
    );

    /// Updates active request reservation gauge (`+1` acquire, `-1` release).
    fn add_active_reservations(&self, delta: i64);

    /// Records a retry decision outcome.
    fn record_retry(&self, approved: bool, reason_tag: &'static str);

    /// Records a failover re-selection to another backend.
    fn record_failover(&self, succeeded: bool);

    /// Records a circuit-breaker state transition.
    fn record_circuit_transition(&self, from: BreakerLabel, to: BreakerLabel);

    /// Records a backend health state transition.
    fn record_health_transition(&self, from: HealthLabel, to: HealthLabel);

    /// Records an active health probe outcome.
    fn record_health_probe(&self, outcome: OutcomeLabel);

    /// Updates bulkhead in-flight count (`+1` acquire, `-1` release).
    fn add_bulkhead_inflight(&self, delta: i64);

    /// Records admission rejection (bulkhead, concurrency limit, load shedding, circuit open).
    fn record_rejection(&self, kind: RejectionLabel);

    /// Records a statistical outlier ejection or recovery transition.
    fn record_outlier_event(&self, ejected: bool);

    /// Records a fallback execution outcome.
    fn record_fallback(&self, served: bool);

    /// Records a runtime snapshot publication / reload outcome.
    fn record_runtime_reload(&self, outcome: ReloadOutcomeLabel);

    /// Records a non-fatal telemetry drop or exporter failure.
    fn record_telemetry_drop(&self, count: u64);
}

/// Zero-overhead no-op recorder used when metrics are disabled.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopMetricsRecorder;

impl MetricsRecorder for NoopMetricsRecorder {
    fn record_request(&self, _: OutcomeLabel, _: StatusClassLabel, _: Duration) {}
    fn record_upstream_attempt(&self, _: OutcomeLabel, _: StatusClassLabel, _: Duration) {}
    fn record_backend_selection(&self, _: AlgorithmLabel, _: OutcomeLabel) {}
    fn record_selection_feedback(&self, _: AlgorithmLabel, _: OutcomeLabel, _: Duration) {}
    fn add_active_reservations(&self, _: i64) {}
    fn record_retry(&self, _: bool, _: &'static str) {}
    fn record_failover(&self, _: bool) {}
    fn record_circuit_transition(&self, _: BreakerLabel, _: BreakerLabel) {}
    fn record_health_transition(&self, _: HealthLabel, _: HealthLabel) {}
    fn record_health_probe(&self, _: OutcomeLabel) {}
    fn add_bulkhead_inflight(&self, _: i64) {}
    fn record_rejection(&self, _: RejectionLabel) {}
    fn record_outlier_event(&self, _: bool) {}
    fn record_fallback(&self, _: bool) {}
    fn record_runtime_reload(&self, _: ReloadOutcomeLabel) {}
    fn record_telemetry_drop(&self, _: u64) {}
}

/// Point-in-time bounded snapshot returned by [`AtomicMetricsRegistry::snapshot`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MetricsSnapshot {
    /// Total downstream requests by `(outcome, status_class)`.
    pub requests: BTreeMap<(OutcomeLabel, StatusClassLabel), u64>,
    /// Total upstream attempts by `(outcome, status_class)`.
    pub upstream_attempts: BTreeMap<(OutcomeLabel, StatusClassLabel), u64>,
    /// Request latency sum in nanoseconds and count.
    pub request_latency_count: u64,
    /// Total accumulated request latency nanoseconds.
    pub request_latency_sum_ns: u64,
    /// Backend selections by `(algorithm, outcome)`.
    pub backend_selections: BTreeMap<(AlgorithmLabel, OutcomeLabel), u64>,
    /// Selection feedback count by `(algorithm, outcome)`.
    pub selection_feedback: BTreeMap<(AlgorithmLabel, OutcomeLabel), u64>,
    /// Current active request reservations gauge.
    pub active_request_reservations: i64,
    /// Total approved retries.
    pub retries_approved: u64,
    /// Retries denied by bounded reason string.
    pub retries_denied: BTreeMap<&'static str, u64>,
    /// Failovers attempted (`(succeeded, failed)`).
    pub failovers_succeeded: u64,
    /// Failovers attempted where no failover succeeded.
    pub failovers_failed: u64,
    /// Circuit breaker transitions by `(from, to)`.
    pub circuit_transitions: BTreeMap<(BreakerLabel, BreakerLabel), u64>,
    /// Health transitions by `(from, to)`.
    pub health_transitions: BTreeMap<(HealthLabel, HealthLabel), u64>,
    /// Health probes by bounded outcome.
    pub health_probes: BTreeMap<OutcomeLabel, u64>,
    /// Current active bulkhead in-flight gauge.
    pub bulkhead_inflight: i64,
    /// Admission rejections by bounded kind.
    pub rejections: BTreeMap<RejectionLabel, u64>,
    /// Outlier ejections count.
    pub outlier_ejections: u64,
    /// Outlier recoveries count.
    pub outlier_recoveries: u64,
    /// Fallbacks served vs unserved.
    pub fallbacks_served: u64,
    /// Runtime reloads by bounded outcome.
    pub runtime_reloads: BTreeMap<ReloadOutcomeLabel, u64>,
    /// Telemetry drops due to queue saturation or exporter outages.
    pub telemetry_dropped_events: u64,
}

/// Lock-free hot-path gauge + bounded dimension registry for unit tests and local telemetry.
#[derive(Debug, Default)]
pub struct AtomicMetricsRegistry {
    active_reservations: AtomicI64,
    bulkhead_inflight: AtomicI64,
    request_latency_count: AtomicU64,
    request_latency_sum_ns: AtomicU64,
    retries_approved: AtomicU64,
    failovers_succeeded: AtomicU64,
    failovers_failed: AtomicU64,
    outlier_ejections: AtomicU64,
    outlier_recoveries: AtomicU64,
    fallbacks_served: AtomicU64,
    telemetry_dropped_events: AtomicU64,
    maps: Mutex<MapsState>,
}

#[derive(Debug, Default)]
struct MapsState {
    requests: BTreeMap<(OutcomeLabel, StatusClassLabel), u64>,
    upstream_attempts: BTreeMap<(OutcomeLabel, StatusClassLabel), u64>,
    backend_selections: BTreeMap<(AlgorithmLabel, OutcomeLabel), u64>,
    selection_feedback: BTreeMap<(AlgorithmLabel, OutcomeLabel), u64>,
    retries_denied: BTreeMap<&'static str, u64>,
    circuit_transitions: BTreeMap<(BreakerLabel, BreakerLabel), u64>,
    health_transitions: BTreeMap<(HealthLabel, HealthLabel), u64>,
    health_probes: BTreeMap<OutcomeLabel, u64>,
    rejections: BTreeMap<RejectionLabel, u64>,
    runtime_reloads: BTreeMap<ReloadOutcomeLabel, u64>,
}

impl AtomicMetricsRegistry {
    /// Creates an empty [`AtomicMetricsRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Captures an immutable snapshot of all current metric counters and gauges.
    #[must_use]
    pub fn snapshot(&self) -> MetricsSnapshot {
        let mut out = MetricsSnapshot {
            active_request_reservations: self.active_reservations.load(Ordering::Acquire),
            bulkhead_inflight: self.bulkhead_inflight.load(Ordering::Acquire),
            request_latency_count: self.request_latency_count.load(Ordering::Acquire),
            request_latency_sum_ns: self.request_latency_sum_ns.load(Ordering::Acquire),
            retries_approved: self.retries_approved.load(Ordering::Acquire),
            failovers_succeeded: self.failovers_succeeded.load(Ordering::Acquire),
            failovers_failed: self.failovers_failed.load(Ordering::Acquire),
            outlier_ejections: self.outlier_ejections.load(Ordering::Acquire),
            outlier_recoveries: self.outlier_recoveries.load(Ordering::Acquire),
            fallbacks_served: self.fallbacks_served.load(Ordering::Acquire),
            telemetry_dropped_events: self.telemetry_dropped_events.load(Ordering::Acquire),
            ..MetricsSnapshot::default()
        };
        if let Ok(guard) = self.maps.lock() {
            out.requests = guard.requests.clone();
            out.upstream_attempts = guard.upstream_attempts.clone();
            out.backend_selections = guard.backend_selections.clone();
            out.selection_feedback = guard.selection_feedback.clone();
            out.retries_denied = guard.retries_denied.clone();
            out.circuit_transitions = guard.circuit_transitions.clone();
            out.health_transitions = guard.health_transitions.clone();
            out.health_probes = guard.health_probes.clone();
            out.rejections = guard.rejections.clone();
            out.runtime_reloads = guard.runtime_reloads.clone();
        }
        out
    }

    /// Returns the current active request reservation gauge directly without locking.
    #[must_use]
    pub fn active_reservations(&self) -> i64 {
        self.active_reservations.load(Ordering::Acquire)
    }

    /// Returns the current bulkhead in-flight gauge directly without locking.
    #[must_use]
    pub fn bulkhead_inflight(&self) -> i64 {
        self.bulkhead_inflight.load(Ordering::Acquire)
    }
}

impl MetricsRecorder for AtomicMetricsRegistry {
    fn record_request(&self, outcome: OutcomeLabel, status: StatusClassLabel, latency: Duration) {
        let ns = u64::try_from(latency.as_nanos()).unwrap_or(u64::MAX);
        self.request_latency_count.fetch_add(1, Ordering::Relaxed);
        self.request_latency_sum_ns.fetch_add(ns, Ordering::Relaxed);
        if let Ok(mut guard) = self.maps.lock() {
            *guard.requests.entry((outcome, status)).or_insert(0) += 1;
        }
    }

    fn record_upstream_attempt(
        &self,
        outcome: OutcomeLabel,
        status: StatusClassLabel,
        _latency: Duration,
    ) {
        if let Ok(mut guard) = self.maps.lock() {
            *guard
                .upstream_attempts
                .entry((outcome, status))
                .or_insert(0) += 1;
        }
    }

    fn record_backend_selection(&self, algorithm: AlgorithmLabel, outcome: OutcomeLabel) {
        if let Ok(mut guard) = self.maps.lock() {
            *guard
                .backend_selections
                .entry((algorithm, outcome))
                .or_insert(0) += 1;
        }
    }

    fn record_selection_feedback(
        &self,
        algorithm: AlgorithmLabel,
        outcome: OutcomeLabel,
        _latency: Duration,
    ) {
        if let Ok(mut guard) = self.maps.lock() {
            *guard
                .selection_feedback
                .entry((algorithm, outcome))
                .or_insert(0) += 1;
        }
    }

    fn add_active_reservations(&self, delta: i64) {
        self.active_reservations.fetch_add(delta, Ordering::AcqRel);
    }

    fn record_retry(&self, approved: bool, reason_tag: &'static str) {
        if approved {
            self.retries_approved.fetch_add(1, Ordering::Relaxed);
        } else if let Ok(mut guard) = self.maps.lock() {
            *guard.retries_denied.entry(reason_tag).or_insert(0) += 1;
        }
    }

    fn record_failover(&self, succeeded: bool) {
        if succeeded {
            self.failovers_succeeded.fetch_add(1, Ordering::Relaxed);
        } else {
            self.failovers_failed.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn record_circuit_transition(&self, from: BreakerLabel, to: BreakerLabel) {
        if let Ok(mut guard) = self.maps.lock() {
            *guard.circuit_transitions.entry((from, to)).or_insert(0) += 1;
        }
    }

    fn record_health_transition(&self, from: HealthLabel, to: HealthLabel) {
        if let Ok(mut guard) = self.maps.lock() {
            *guard.health_transitions.entry((from, to)).or_insert(0) += 1;
        }
    }

    fn record_health_probe(&self, outcome: OutcomeLabel) {
        if let Ok(mut guard) = self.maps.lock() {
            *guard.health_probes.entry(outcome).or_insert(0) += 1;
        }
    }

    fn add_bulkhead_inflight(&self, delta: i64) {
        self.bulkhead_inflight.fetch_add(delta, Ordering::AcqRel);
    }

    fn record_rejection(&self, kind: RejectionLabel) {
        if let Ok(mut guard) = self.maps.lock() {
            *guard.rejections.entry(kind).or_insert(0) += 1;
        }
    }

    fn record_outlier_event(&self, ejected: bool) {
        if ejected {
            self.outlier_ejections.fetch_add(1, Ordering::Relaxed);
        } else {
            self.outlier_recoveries.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn record_fallback(&self, served: bool) {
        if served {
            self.fallbacks_served.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn record_runtime_reload(&self, outcome: ReloadOutcomeLabel) {
        if let Ok(mut guard) = self.maps.lock() {
            *guard.runtime_reloads.entry(outcome).or_insert(0) += 1;
        }
    }

    fn record_telemetry_drop(&self, count: u64) {
        self.telemetry_dropped_events
            .fetch_add(count, Ordering::Relaxed);
    }
}
