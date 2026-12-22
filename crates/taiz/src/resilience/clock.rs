//! Injectable monotonic clock, deterministic jitter, and WP-012 bounded telemetry seam.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};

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
        let _ = self.nanos.fetch_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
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

/// Deterministic cycling jitter returning a configured fraction (`0..=100` percent) of `max_jitter`.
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

/// Bounded diagnostic/metric event emitted by WP-009 for optional WP-012 telemetry sinks.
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

/// Narrow WP-009 -> WP-012 telemetry export seam.
///
/// Must be non-blocking; failures inside a sink are ignored by callers so telemetry outages
/// never break health, circuit-breaker, or retry decisions.
pub trait ResilienceTelemetrySink: Send + Sync {
    /// Emits a bounded resilience event.
    fn record_event(&self, event: &ResilienceEvent) -> Result<(), ()>;
}

/// Default no-op sink used when WP-012 is absent or disabled.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopTelemetrySink;

impl ResilienceTelemetrySink for NoopTelemetrySink {
    fn record_event(&self, _event: &ResilienceEvent) -> Result<(), ()> {
        Ok(())
    }
}
