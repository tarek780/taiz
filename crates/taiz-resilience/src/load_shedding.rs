//! Priority-aware and deadline-aware load shedding under saturation (`WP-009` §4.3).
//!
//! Strictly distinct from Rate Limiting (which enforces per-client/policy quotas in the
//! Traffic/Security Policy engine): Load Shedding protects service stability under high
//! local resource pressure by rejecting lower-priority or already-doomed work early.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use taiz_observability::{
    MetricsRecorder, NoopMetricsRecorder, NoopTelemetrySink, RejectionLabel, TelemetryEvent,
    TelemetrySink, TraceId,
};

use crate::error::ResilienceError;

/// Coarse bounded request importance tier used when shedding work under pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum RequestPriority {
    /// Background, best-effort, or speculative work shed first under mild pressure.
    BestEffort = 0,
    /// Standard request traffic (default).
    #[default]
    Normal = 1,
    /// High-priority interactive or health-critical traffic.
    High = 2,
    /// Highest-priority control/admin traffic shed only at extreme saturation or expired deadline.
    Critical = 3,
}

impl RequestPriority {
    /// Returns a bounded lowercase label for logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BestEffort => "best_effort",
            Self::Normal => "normal",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

/// Configuration for [`LoadShedder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadSheddingConfig {
    /// Whether load shedding evaluation is enabled.
    pub enabled: bool,
    /// Soft utilization percentage (`0..=100`) above which `BestEffort` traffic is shed.
    pub best_effort_shed_percent: u8,
    /// Medium utilization percentage (`0..=100`) above which `Normal` traffic is shed.
    pub normal_shed_percent: u8,
    /// High utilization percentage (`0..=100`) above which `High` traffic is shed.
    pub high_shed_percent: u8,
    /// Minimum remaining request deadline required to admit new work (`Duration::ZERO` = ignore).
    pub min_remaining_deadline: Duration,
}

impl LoadSheddingConfig {
    /// Validates threshold ordering (`best_effort <= normal <= high <= 100`).
    pub fn validate(&self) -> Result<(), ResilienceError> {
        if self.best_effort_shed_percent > 100
            || self.normal_shed_percent > 100
            || self.high_shed_percent > 100
        {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("load shedding percentages must be <= 100"),
            });
        }
        if self.best_effort_shed_percent > self.normal_shed_percent
            || self.normal_shed_percent > self.high_shed_percent
        {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from(
                    "load shedding thresholds must be ordered: best_effort <= normal <= high",
                ),
            });
        }
        Ok(())
    }
}

impl Default for LoadSheddingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            best_effort_shed_percent: 70,
            normal_shed_percent: 85,
            high_shed_percent: 95,
            min_remaining_deadline: Duration::from_millis(5),
        }
    }
}

/// Instantaneous saturation & deadline snapshot supplied by admission caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadMetricsSnapshot {
    /// Current in-flight work units across the local service or bulkhead pool.
    pub inflight: usize,
    /// Effective saturation capacity baseline.
    pub capacity: NonZeroUsize,
    /// Priority of the candidate request.
    pub priority: RequestPriority,
    /// Optional remaining end-to-end request deadline budget.
    pub remaining_deadline: Option<Duration>,
}

impl LoadMetricsSnapshot {
    /// Computes clamped utilization percentage (`0..=100+`, capped at `u8::MAX`).
    #[must_use]
    pub fn utilization_percent(&self) -> u16 {
        let scaled = self.inflight.saturating_mul(100) / self.capacity;
        u16::try_from(scaled).unwrap_or(u16::MAX)
    }
}

/// Load shedding outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadShedDecision {
    /// Work is admitted for downstream resilience/routing stages.
    Admit,
    /// Work was shed early to protect service stability.
    Shed {
        /// Bounded reason classification.
        reason: &'static str,
    },
}

/// Stateless, lock-free saturation + priority + deadline load shedder.
pub struct LoadShedder {
    cfg: LoadSheddingConfig,
    metrics: Arc<dyn MetricsRecorder>,
    telemetry: Arc<dyn TelemetrySink>,
}

impl std::fmt::Debug for LoadShedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadShedder")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl LoadShedder {
    /// Validates `cfg` and constructs a [`LoadShedder`].
    pub fn try_new(cfg: LoadSheddingConfig) -> Result<Self, ResilienceError> {
        Self::with_observability(
            cfg,
            Arc::new(NoopMetricsRecorder),
            Arc::new(NoopTelemetrySink),
        )
    }

    /// Validates `cfg` and constructs a [`LoadShedder`] wired to bounded observability.
    pub fn with_observability(
        cfg: LoadSheddingConfig,
        metrics: Arc<dyn MetricsRecorder>,
        telemetry: Arc<dyn TelemetrySink>,
    ) -> Result<Self, ResilienceError> {
        cfg.validate()?;
        Ok(Self {
            cfg,
            metrics,
            telemetry,
        })
    }

    /// Evaluates whether a request should be admitted or shed based on priority,
    /// saturation ratio, and remaining deadline budget.
    pub fn evaluate(&self, snapshot: LoadMetricsSnapshot, trace_id: TraceId) -> LoadShedDecision {
        if !self.cfg.enabled {
            return LoadShedDecision::Admit;
        }

        if let Some(remaining) = snapshot.remaining_deadline
            && !self.cfg.min_remaining_deadline.is_zero()
            && remaining < self.cfg.min_remaining_deadline
        {
            self.record_shed(snapshot.priority, "deadline_too_short", trace_id);
            return LoadShedDecision::Shed {
                reason: "deadline_too_short",
            };
        }

        let util = snapshot.utilization_percent();
        let threshold = match snapshot.priority {
            RequestPriority::BestEffort => u16::from(self.cfg.best_effort_shed_percent),
            RequestPriority::Normal => u16::from(self.cfg.normal_shed_percent),
            RequestPriority::High => u16::from(self.cfg.high_shed_percent),
            RequestPriority::Critical => 101,
        };

        if util >= threshold {
            self.record_shed(snapshot.priority, "priority_utilization_exceeded", trace_id);
            return LoadShedDecision::Shed {
                reason: "priority_utilization_exceeded",
            };
        }

        LoadShedDecision::Admit
    }

    /// Evaluates load shedding and returns [`ResilienceError::LoadShed`] if rejected.
    pub fn check_or_err(
        &self,
        snapshot: LoadMetricsSnapshot,
        trace_id: TraceId,
    ) -> Result<(), ResilienceError> {
        match self.evaluate(snapshot, trace_id) {
            LoadShedDecision::Admit => Ok(()),
            LoadShedDecision::Shed { reason } => Err(ResilienceError::LoadShed {
                reason: Arc::from(reason),
            }),
        }
    }

    fn record_shed(&self, priority: RequestPriority, reason: &'static str, trace_id: TraceId) {
        self.metrics.record_rejection(RejectionLabel::LoadShedding);
        tracing::warn!(
            subsystem = "resilience",
            operation = "load_shedding",
            priority = priority.as_str(),
            reason = reason,
            "request shed due to load or deadline pressure"
        );
        let _ = self.telemetry.try_emit(TelemetryEvent::AdmissionRejected {
            request_id: None,
            trace_id,
            kind: RejectionLabel::LoadShedding,
        });
    }
}
