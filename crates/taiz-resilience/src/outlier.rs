//! Statistical outlier detection for abnormal upstream backend behavior (`WP-009` §4.4).
//!
//! Strictly separate from Active/Passive Health Checks (`health.rs`) and Circuit Breakers
//! (`breaker.rs`): detects statistical degradation such as elevated 5xx error rates or
//! extreme latency deviation relative to group peers, enforces minimum sample volume,
//! protects against ejecting all backends via `max_ejection_percent`, guards against stale
//! epochs/generations, and performs exponential ejection cooldown & recovery.

use std::collections::{BTreeMap, VecDeque};
use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::{
    MetricsRecorder, NoopMetricsRecorder, NoopTelemetrySink, TelemetryEvent, TelemetrySink,
};

use crate::clock::{MonotonicClock, ResilienceClock};
use crate::error::ResilienceError;
use crate::health::GenerationStatePolicy;

/// Configuration for [`OutlierDetector`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlierDetectionConfig {
    /// Enables or disables statistical outlier detection.
    pub enabled: bool,
    /// Minimum completed samples required in a backend's window before evaluating ejection.
    pub min_samples: NonZeroUsize,
    /// Sliding sample window size per backend.
    pub window_samples: NonZeroUsize,
    /// 5xx error ratio threshold in percent (`1..=100`) triggering outlier ejection.
    pub max_5xx_percent: u8,
    /// Optional latency threshold multiplier over group peer median latency (in permille, e.g. `3000` = 3.0x).
    /// Set `None` to disable latency outlier ejection.
    pub latency_deviation_permille: Option<NonZeroU32>,
    /// Minimum absolute latency before latency outlier ejection applies (prevents microsecond jitter noise).
    pub min_latency_floor: Duration,
    /// Base ejection duration on first ejection (scales by number of ejections up to `max_ejection_duration`).
    pub base_ejection_duration: Duration,
    /// Maximum capped ejection duration.
    pub max_ejection_duration: Duration,
    /// Maximum percentage (`0..=100`, strictly < 100 recommended; e.g. `50`) of group backends that may be simultaneously ejected.
    /// Prevents ejecting all candidates in a group during upstream-wide brownouts.
    pub max_ejection_percent: u8,
    /// Generation transition handling for statistical windows and ejection state.
    pub generation_policy: GenerationStatePolicy,
}

impl OutlierDetectionConfig {
    /// Validates sample counts, percentages, and ejection durations.
    pub fn validate(&self) -> Result<(), ResilienceError> {
        if self.min_samples > self.window_samples {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("outlier min_samples must not exceed window_samples"),
            });
        }
        if self.max_5xx_percent == 0 || self.max_5xx_percent > 100 {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("outlier max_5xx_percent must be in 1..=100"),
            });
        }
        if self.max_ejection_percent > 100 {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("outlier max_ejection_percent must be <= 100"),
            });
        }
        if self.base_ejection_duration.is_zero()
            || self.max_ejection_duration < self.base_ejection_duration
        {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("outlier ejection durations must be non-zero with max >= base"),
            });
        }
        Ok(())
    }
}

impl Default for OutlierDetectionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_samples: NonZeroUsize::new(10).unwrap_or(NonZeroUsize::MIN),
            window_samples: NonZeroUsize::new(50).unwrap_or(NonZeroUsize::MIN),
            max_5xx_percent: 50,
            latency_deviation_permille: NonZeroU32::new(3_000),
            min_latency_floor: Duration::from_millis(50),
            base_ejection_duration: Duration::from_secs(10),
            max_ejection_duration: Duration::from_secs(60),
            max_ejection_percent: 50,
            generation_policy: GenerationStatePolicy::RetainCompatibleBumpEpoch,
        }
    }
}

/// Single observed upstream attempt input to [`OutlierDetector`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutlierObservation {
    /// Upstream HTTP status code (5xx indicates server failure; `None` on pre-status connect/timeout).
    pub status: Option<u16>,
    /// Whether this observation should count as an abnormal server failure (e.g., 5xx or upstream fault).
    /// Client cancellations and malformed client 4xx inputs MUST set `is_server_failure = false` or be skipped.
    pub is_server_failure: bool,
    /// Observed upstream attempt latency.
    pub latency: Duration,
    /// Pinned generation at observation start.
    pub generation: RuntimeGeneration,
    /// Outlier epoch issued when the request started (stale/incomplete epochs are rejected).
    pub epoch: u64,
}

/// Current statistical outlier state for a backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlierStatus {
    /// Backend is statistically nominal / eligible.
    Active,
    /// Backend is temporarily ejected until monotonic timestamp `until`.
    Ejected {
        /// Monotonic expiry timestamp relative to [`ResilienceClock`].
        until: Duration,
    },
}

#[derive(Debug, Clone, Copy)]
struct SamplePoint {
    is_failure: bool,
    latency: Duration,
}

#[derive(Debug)]
struct BackendOutlierEntry {
    generation: RuntimeGeneration,
    epoch: u64,
    samples: VecDeque<SamplePoint>,
    ejected_until: Option<Duration>,
    ejection_multiplier: u32,
}

impl BackendOutlierEntry {
    fn new(generation: RuntimeGeneration) -> Self {
        Self {
            generation,
            epoch: 1,
            samples: VecDeque::new(),
            ejected_until: None,
            ejection_multiplier: 0,
        }
    }

    fn median_latency(&self) -> Option<Duration> {
        if self.samples.is_empty() {
            return None;
        }
        let mut latencies: Vec<Duration> = self.samples.iter().map(|s| s.latency).collect();
        latencies.sort_unstable();
        Some(latencies[latencies.len() / 2])
    }

    fn failure_percent(&self) -> u8 {
        if self.samples.is_empty() {
            return 0;
        }
        let failures = self.samples.iter().filter(|s| s.is_failure).count();
        let pct = failures.saturating_mul(100) / self.samples.len();
        u8::try_from(pct).unwrap_or(100)
    }

    fn recover_if_expired(&mut self, now: Duration) -> bool {
        if let Some(until) = self.ejected_until
            && now >= until
        {
            self.ejected_until = None;
            self.samples.clear();
            return true;
        }
        false
    }
}

type BackendKey = (UpstreamGroupId, BackendId);

/// Thread-safe statistical outlier detector protecting upstream pools from degraded backends
/// while guarding against ejecting all backends.
pub struct OutlierDetector {
    cfg: OutlierDetectionConfig,
    entries: Mutex<BTreeMap<BackendKey, BackendOutlierEntry>>,
    clock: Arc<dyn ResilienceClock>,
    metrics: Arc<dyn MetricsRecorder>,
    telemetry: Arc<dyn TelemetrySink>,
}

impl std::fmt::Debug for OutlierDetector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutlierDetector")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl OutlierDetector {
    /// Validates config and builds an [`OutlierDetector`].
    pub fn try_new(
        cfg: OutlierDetectionConfig,
        clock: Arc<dyn ResilienceClock>,
    ) -> Result<Self, ResilienceError> {
        Self::with_observability(
            cfg,
            clock,
            Arc::new(NoopMetricsRecorder),
            Arc::new(NoopTelemetrySink),
        )
    }

    /// Validates config and builds an [`OutlierDetector`] wired to metrics and telemetry.
    pub fn with_observability(
        cfg: OutlierDetectionConfig,
        clock: Arc<dyn ResilienceClock>,
        metrics: Arc<dyn MetricsRecorder>,
        telemetry: Arc<dyn TelemetrySink>,
    ) -> Result<Self, ResilienceError> {
        cfg.validate()?;
        Ok(Self {
            cfg,
            entries: Mutex::new(BTreeMap::new()),
            clock,
            metrics,
            telemetry,
        })
    }

    /// Builds an [`OutlierDetector`] with production [`MonotonicClock`].
    pub fn with_defaults(cfg: OutlierDetectionConfig) -> Result<Self, ResilienceError> {
        Self::try_new(cfg, Arc::new(MonotonicClock::new()))
    }

    /// Issues the current epoch for `(group_id, backend_id)` so in-flight observations
    /// can guard against stale/generation-mismatched completion.
    pub fn issue_epoch(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<u64, ResilienceError> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("outlier detector map lock poisoned"),
            })?;
        let entry = map
            .entry((group_id.clone(), backend_id.clone()))
            .or_insert_with(|| BackendOutlierEntry::new(generation));
        Ok(entry.epoch)
    }

    /// Returns whether `(group_id, backend_id)` is currently NOT outlier-ejected.
    pub fn is_eligible(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<bool, ResilienceError> {
        Ok(matches!(
            self.inspect(group_id, backend_id, generation)?,
            OutlierStatus::Active
        ))
    }

    /// Inspects current [`OutlierStatus`], transitioning expired ejections back to [`OutlierStatus::Active`].
    pub fn inspect(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<OutlierStatus, ResilienceError> {
        if !self.cfg.enabled {
            return Ok(OutlierStatus::Active);
        }
        let now = self.clock.now();
        let recovered: bool;
        let status = {
            let mut map = self
                .entries
                .lock()
                .map_err(|_| ResilienceError::InternalFailure {
                    reason: Arc::from("outlier detector map lock poisoned"),
                })?;
            let entry = map
                .entry((group_id.clone(), backend_id.clone()))
                .or_insert_with(|| BackendOutlierEntry::new(generation));
            recovered = entry.recover_if_expired(now);
            match entry.ejected_until {
                Some(until) => OutlierStatus::Ejected { until },
                None => OutlierStatus::Active,
            }
        };

        if recovered {
            self.emit_outlier_transition(group_id, backend_id, generation, false);
        }
        Ok(status)
    }

    /// Records a completed attempt observation and evaluates outlier ejection within `group_id`.
    ///
    /// Rejects stale epochs (`ResilienceError::StaleEpoch`) and enforces `max_ejection_percent`
    /// across all tracked backends in `group_id` so all backends are never simultaneously ejected.
    pub fn record_observation(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        obs: OutlierObservation,
    ) -> Result<OutlierStatus, ResilienceError> {
        if !self.cfg.enabled {
            return Ok(OutlierStatus::Active);
        }

        let now = self.clock.now();
        let key = (group_id.clone(), backend_id.clone());
        let mut transitioned_ejected: Option<bool> = None;

        let result_status = {
            let mut map = self
                .entries
                .lock()
                .map_err(|_| ResilienceError::InternalFailure {
                    reason: Arc::from("outlier detector map lock poisoned"),
                })?;

            // First recover any expired ejections in this group for accurate ejected counts.
            let mut group_total = 0_usize;
            let mut group_ejected = 0_usize;
            for ((gid, _), entry) in map.iter_mut() {
                if gid == group_id {
                    let _ = entry.recover_if_expired(now);
                    group_total += 1;
                    if entry.ejected_until.is_some() {
                        group_ejected += 1;
                    }
                }
            }

            // Compute peer median latency among active backends in the same group with sufficient samples.
            let mut peer_medians: Vec<Duration> = map
                .iter()
                .filter(|((gid, bid), entry)| {
                    gid == group_id
                        && bid != backend_id
                        && entry.ejected_until.is_none()
                        && entry.samples.len() >= self.cfg.min_samples.get()
                })
                .filter_map(|(_, entry)| entry.median_latency())
                .collect();
            peer_medians.sort_unstable();
            let group_baseline_median = if peer_medians.is_empty() {
                None
            } else {
                Some(peer_medians[peer_medians.len() / 2])
            };

            let entry = map.entry(key).or_insert_with(|| {
                group_total += 1;
                BackendOutlierEntry::new(obs.generation)
            });

            if entry.epoch != obs.epoch {
                return Err(ResilienceError::StaleEpoch {
                    current_epoch: entry.epoch,
                    provided_epoch: obs.epoch,
                });
            }
            if obs.generation < entry.generation {
                return Err(ResilienceError::GenerationMismatch {
                    expected: entry.generation,
                    actual: obs.generation,
                });
            }

            if entry.ejected_until.is_none() {
                let is_5xx = obs.status.is_some_and(|code| (500..=599).contains(&code));
                let is_failure = obs.is_server_failure || is_5xx;
                if entry.samples.len() >= self.cfg.window_samples.get() {
                    let _ = entry.samples.pop_front();
                }
                entry.samples.push_back(SamplePoint {
                    is_failure,
                    latency: obs.latency,
                });

                if entry.samples.len() >= self.cfg.min_samples.get() {
                    let err_rate_tripped = entry.failure_percent() >= self.cfg.max_5xx_percent;
                    let latency_tripped = self
                        .cfg
                        .latency_deviation_permille
                        .zip(group_baseline_median)
                        .zip(entry.median_latency())
                        .is_some_and(|((mult_permille, peer_med), own_med)| {
                            own_med >= self.cfg.min_latency_floor
                                && !peer_med.is_zero()
                                && own_med.as_nanos()
                                    >= peer_med
                                        .as_nanos()
                                        .saturating_mul(u128::from(mult_permille.get()))
                                        / 1_000
                        });

                    if err_rate_tripped || latency_tripped {
                        // Guard against ejecting all backends in the group.
                        let max_allowed = (group_total
                            .saturating_mul(usize::from(self.cfg.max_ejection_percent)))
                            / 100;
                        let effective_max = if group_total > 1 && self.cfg.max_ejection_percent > 0
                        {
                            max_allowed.min(group_total - 1)
                        } else {
                            max_allowed
                        };

                        if group_ejected < effective_max {
                            entry.ejection_multiplier =
                                entry.ejection_multiplier.saturating_add(1).min(8);
                            let dur = self
                                .cfg
                                .base_ejection_duration
                                .saturating_mul(entry.ejection_multiplier)
                                .min(self.cfg.max_ejection_duration);
                            entry.ejected_until = Some(now.saturating_add(dur));
                            transitioned_ejected = Some(true);
                        }
                    }
                }
            }

            match entry.ejected_until {
                Some(until) => OutlierStatus::Ejected { until },
                None => OutlierStatus::Active,
            }
        };

        if let Some(ejected) = transitioned_ejected {
            self.emit_outlier_transition(group_id, backend_id, obs.generation, ejected);
        }
        Ok(result_status)
    }

    /// Reconciles active backend set across runtime generations.
    pub fn reconcile_backends(
        &self,
        generation: RuntimeGeneration,
        active_keys: &std::collections::BTreeSet<BackendKey>,
    ) -> Result<usize, ResilienceError> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("outlier detector map lock poisoned"),
            })?;
        let before = map.len();
        map.retain(|k, _| active_keys.contains(k));
        let removed = before.saturating_sub(map.len());

        for entry in map.values_mut() {
            if entry.generation < generation {
                match self.cfg.generation_policy {
                    GenerationStatePolicy::ResetOnNewGeneration => {
                        let next_epoch = entry.epoch.saturating_add(1);
                        *entry = BackendOutlierEntry::new(generation);
                        entry.epoch = next_epoch;
                    }
                    GenerationStatePolicy::RetainCompatibleBumpEpoch => {
                        entry.generation = generation;
                        entry.epoch = entry.epoch.saturating_add(1);
                    }
                }
            }
        }
        for key in active_keys {
            map.entry(key.clone())
                .or_insert_with(|| BackendOutlierEntry::new(generation));
        }
        Ok(removed)
    }

    fn emit_outlier_transition(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
        ejected: bool,
    ) {
        self.metrics.record_outlier_event(ejected);
        tracing::warn!(
            subsystem = "resilience",
            operation = "outlier_transition",
            group_id = %group_id,
            backend_id = %backend_id,
            generation = generation.value(),
            ejected = ejected,
            "statistical outlier status changed"
        );
        let _ = self.telemetry.try_emit(TelemetryEvent::OutlierTransition {
            group_id: group_id.clone(),
            backend_id: backend_id.clone(),
            generation,
            ejected,
        });
    }
}
