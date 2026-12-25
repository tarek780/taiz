//! Injectable monotonic clock, deterministic jitter, and observability telemetry adapters.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::{
    BreakerLabel, CorrelationContext, HealthLabel, NoopTelemetrySink as ObsNoopSink,
    OperationScope, TelemetryEvent, TelemetrySink, TraceId,
};

/// Injectable monotonic clock returning elapsed monotonic time as a [`Duration`].
///
/// Using [`Duration`] keeps arithmetic saturating and allows deterministic manual clocks in tests.
pub trait ResilienceClock: Send + Sync {
    /// Returns current monotonic timestamp relative to clock epoch.
    fn now(&self) -> Duration;
}

/// Production monotonic clock backed by [`std::time::Instant`].
#[derive(Debug)]
pub struct MonotonicClock {
    origin: Instant,
}

impl MonotonicClock {
    /// Creates a monotonic clock anchored at creation time.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ResilienceClock for MonotonicClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }
}

/// Deterministic manual clock for race-free tests of windows, cooldowns, budgets, and deadlines.
#[derive(Debug, Default)]
pub struct ManualClock {
    nanos: AtomicU64,
}

impl ManualClock {
    /// Creates a manual clock starting at `initial`.
    #[must_use]
    pub fn at(initial: Duration) -> Self {
        let clamped = u64::try_from(initial.as_nanos()).unwrap_or(u64::MAX);
        Self {
            nanos: AtomicU64::new(clamped),
        }
    }

    /// Advances the manual clock deterministically by `delta` (saturating at `u64::MAX` ns).
    pub fn advance(&self, delta: Duration) {
        let delta_ns = u64::try_from(delta.as_nanos()).unwrap_or(u64::MAX);
        let _ = self
            .nanos
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                Some(cur.saturating_add(delta_ns))
            });
    }
}

impl ResilienceClock for ManualClock {
    fn now(&self) -> Duration {
        Duration::from_nanos(self.nanos.load(Ordering::Acquire))
    }
}

/// Injectable bounded jitter source for active probe schedules and retry backoff.
pub trait JitterSource: Send + Sync {
    /// Returns a bounded jitter duration `<= max_jitter`.
    fn next_jitter(&self, max_jitter: Duration) -> Duration;
}

/// Deterministic zero-jitter implementation.
#[derive(Debug, Clone, Copy, Default)]
pub struct ZeroJitter;

impl JitterSource for ZeroJitter {
    fn next_jitter(&self, _max_jitter: Duration) -> Duration {
        Duration::ZERO
    }
}

/// Deterministic jitter returning a configured fraction (`0..=100` percent) of `max_jitter`.
#[derive(Debug)]
pub struct FixedPercentJitter {
    percent: u32,
}

impl FixedPercentJitter {
    /// Creates deterministic jitter clamped to `0..=100` percent of `max_jitter`.
    #[must_use]
    pub const fn new(percent: u32) -> Self {
        Self {
            percent: if percent > 100 { 100 } else { percent },
        }
    }
}

impl JitterSource for FixedPercentJitter {
    fn next_jitter(&self, max_jitter: Duration) -> Duration {
        if max_jitter.is_zero() || self.percent == 0 {
            return Duration::ZERO;
        }
        let max_ns = u64::try_from(max_jitter.as_nanos()).unwrap_or(u64::MAX);
        let scaled = max_ns.saturating_mul(u64::from(self.percent)) / 100;
        Duration::from_nanos(scaled)
    }
}

/// Bounded diagnostic/metric event emitted by resilience components.
///
/// Never contains headers, bodies, credentials, or raw errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResilienceEvent {
    /// Backend health transitioned between `Unknown`, `Healthy`, and `Unhealthy`.
    HealthTransition {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Target backend identifier.
        backend_id: BackendId,
        /// Generation at which transition occurred.
        generation: RuntimeGeneration,
        /// Previous state label (`"unknown"`, `"healthy"`, `"unhealthy"`).
        from: &'static str,
        /// New state label (`"unknown"`, `"healthy"`, `"unhealthy"`).
        to: &'static str,
    },
    /// Circuit breaker transitioned between `Closed`, `Open`, and `HalfOpen`.
    CircuitTransition {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Target backend identifier.
        backend_id: BackendId,
        /// Epoch of the new state.
        epoch: u64,
        /// Previous breaker state label.
        from: &'static str,
        /// New breaker state label.
        to: &'static str,
    },
    /// Retry/failover decision evaluated.
    RetryEvaluated {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Attempt number reached (`1`-based).
        attempt: u32,
        /// Whether another attempt was approved.
        approved: bool,
    },
}

/// Bounded non-fatal error returned when a [`ResilienceTelemetrySink`] cannot accept an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TelemetryDeliveryError;

impl std::fmt::Display for TelemetryDeliveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("resilience telemetry sink unavailable")
    }
}

impl std::error::Error for TelemetryDeliveryError {}

/// Narrow resilience -> telemetry export seam.
///
/// Must be non-blocking; failures inside a sink are ignored by callers so telemetry outages
/// never break health, circuit-breaker, bulkhead, or retry decisions.
pub trait ResilienceTelemetrySink: Send + Sync {
    /// Emits a bounded resilience event.
    fn record_event(&self, event: &ResilienceEvent) -> Result<(), TelemetryDeliveryError>;
}

/// Default no-op sink used when telemetry is disabled.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopTelemetrySink;

impl ResilienceTelemetrySink for NoopTelemetrySink {
    fn record_event(&self, _event: &ResilienceEvent) -> Result<(), TelemetryDeliveryError> {
        Ok(())
    }
}

/// Bridges `taiz_resilience` events to a failure-isolated `taiz_observability` [`TelemetrySink`].
#[derive(Clone)]
pub struct ObservabilityTelemetryAdapter {
    sink: Arc<dyn TelemetrySink>,
}

impl std::fmt::Debug for ObservabilityTelemetryAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObservabilityTelemetryAdapter")
            .finish_non_exhaustive()
    }
}

impl ObservabilityTelemetryAdapter {
    /// Wraps a bounded [`TelemetrySink`].
    #[must_use]
    pub fn new(sink: Arc<dyn TelemetrySink>) -> Self {
        Self { sink }
    }

    /// Creates an adapter backed by the zero-overhead no-op observability sink.
    #[must_use]
    pub fn noop() -> Self {
        Self {
            sink: Arc::new(ObsNoopSink),
        }
    }

    /// Exposes the underlying [`TelemetrySink`] for additional WP-009 subsystems (outlier/shed/bulkhead).
    #[must_use]
    pub fn sink(&self) -> &Arc<dyn TelemetrySink> {
        &self.sink
    }
}

impl ResilienceTelemetrySink for ObservabilityTelemetryAdapter {
    fn record_event(&self, event: &ResilienceEvent) -> Result<(), TelemetryDeliveryError> {
        let trace_id =
            CorrelationContext::for_background(OperationScope::Resilience, None).trace_id();
        let mapped = map_resilience_event(trace_id, event);
        self.sink
            .try_emit(mapped)
            .map_err(|_| TelemetryDeliveryError)
    }
}

fn map_resilience_event(trace_id: TraceId, event: &ResilienceEvent) -> TelemetryEvent {
    match event {
        ResilienceEvent::HealthTransition {
            group_id,
            backend_id,
            generation,
            from,
            to,
        } => TelemetryEvent::HealthTransition {
            trace_id,
            group_id: group_id.clone(),
            backend_id: backend_id.clone(),
            generation: *generation,
            from: parse_health_label(from),
            to: parse_health_label(to),
        },
        ResilienceEvent::CircuitTransition {
            group_id,
            backend_id,
            epoch,
            from,
            to,
        } => TelemetryEvent::CircuitTransition {
            trace_id,
            group_id: group_id.clone(),
            backend_id: backend_id.clone(),
            epoch: *epoch,
            from: parse_breaker_label(from),
            to: parse_breaker_label(to),
        },
        ResilienceEvent::RetryEvaluated {
            group_id,
            attempt,
            approved,
        } => TelemetryEvent::RetryEvaluated {
            request_id: None,
            trace_id,
            group_id: group_id.clone(),
            attempt: *attempt,
            approved: *approved,
            reason: if *approved { "approved" } else { "denied" },
        },
    }
}

fn parse_health_label(raw: &str) -> HealthLabel {
    match raw {
        "healthy" => HealthLabel::Healthy,
        "unhealthy" => HealthLabel::Unhealthy,
        _ => HealthLabel::Unknown,
    }
}

fn parse_breaker_label(raw: &str) -> BreakerLabel {
    match raw {
        "open" => BreakerLabel::Open,
        "half_open" => BreakerLabel::HalfOpen,
        _ => BreakerLabel::Closed,
    }
}
