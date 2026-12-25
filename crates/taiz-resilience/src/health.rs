//! Active & passive backend health state machines and bounded probe scheduler (`WP-009` + `WP-009-O`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use taiz_domain::{
    BackendCandidate, BackendId, RuntimeGeneration, UpstreamEndpoint, UpstreamGroupId,
};
use taiz_observability::{HealthLabel, MetricsRecorder, NoopMetricsRecorder, OutcomeLabel};

use crate::clock::{
    JitterSource, MonotonicClock, NoopTelemetrySink, ResilienceClock, ResilienceEvent,
    ResilienceTelemetrySink, ZeroJitter,
};
use crate::error::ResilienceError;

/// Product-owned backend health state (strictly separate from circuit-breaker & outlier state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealthStatus {
    /// Initial state before configured thresholds transition to Healthy or Unhealthy.
    Unknown,
    /// Backend is currently considered healthy by active/passive policy.
    Healthy,
    /// Backend is currently marked unhealthy and excluded from ordinary traffic.
    Unhealthy,
}

impl HealthStatus {
    /// Returns a bounded label for telemetry.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Healthy => "healthy",
            Self::Unhealthy => "unhealthy",
        }
    }

    /// Maps into bounded observability [`HealthLabel`].
    #[must_use]
    pub const fn as_metric_label(self) -> HealthLabel {
        match self {
            Self::Unknown => HealthLabel::Unknown,
            Self::Healthy => HealthLabel::Healthy,
            Self::Unhealthy => HealthLabel::Unhealthy,
        }
    }
}

/// Policy governing whether a backend in [`HealthStatus::Unknown`] is treated as eligible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InitialHealthPolicy {
    /// Optimistic startup: `Unknown` candidates are eligible until marked `Unhealthy`.
    #[default]
    TreatUnknownAsEligible,
    /// Strict active readiness: candidates remain ineligible until reaching `Healthy`.
    RequireHealthy,
}

/// Policy controlling active probe thresholds and scheduler resource bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveHealthConfig {
    /// Interval between probe cycles per backend.
    pub interval: Duration,
    /// Per-probe timeout passed to [`ProbeTransport`].
    pub timeout: Duration,
    /// Consecutive successful probes required to transition `Unknown`/`Unhealthy` -> `Healthy`.
    pub healthy_threshold: NonZeroU32,
    /// Consecutive failed/timed-out probes required to transition -> `Unhealthy`.
    pub unhealthy_threshold: NonZeroU32,
    /// Maximum bounded positive jitter added to probe schedules.
    pub max_jitter: Duration,
    /// Hard upper bound on concurrent probe workers/executions.
    pub max_concurrent_probes: NonZeroUsize,
    /// Hard upper bound on queued probe work items (never unbounded).
    pub max_queued_probes: NonZeroUsize,
    /// Eligibility treatment while in `HealthStatus::Unknown`.
    pub initial_policy: InitialHealthPolicy,
}

impl ActiveHealthConfig {
    /// Validates intervals, timeouts, and bounded concurrency limits.
    pub fn validate(&self) -> Result<(), ResilienceError> {
        if self.interval.is_zero() {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("active probe interval must be non-zero"),
            });
        }
        if self.timeout.is_zero() {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("active probe timeout must be non-zero"),
            });
        }
        if self.timeout > self.interval {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("active probe timeout must not exceed probe interval"),
            });
        }
        Ok(())
    }
}

impl Default for ActiveHealthConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(5),
            timeout: Duration::from_secs(1),
            healthy_threshold: NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN),
            unhealthy_threshold: NonZeroU32::new(3).unwrap_or(NonZeroU32::MIN),
            max_jitter: Duration::ZERO,
            max_concurrent_probes: NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN),
            max_queued_probes: NonZeroUsize::new(64).unwrap_or(NonZeroUsize::MIN),
            initial_policy: InitialHealthPolicy::TreatUnknownAsEligible,
        }
    }
}

/// Explicit passive health classification rules.
///
/// Never penalizes client cancellations and never treats all 4xx/5xx status codes
/// as unhealthy by default; status codes are opt-in via `unhealthy_statuses`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassiveHealthConfig {
    /// Consecutive backend failures required to transition to [`HealthStatus::Unhealthy`].
    pub unhealthy_failure_threshold: NonZeroU32,
    /// Whether TCP/transport connect failures count as backend failures.
    pub count_connect_failures: bool,
    /// Whether upstream request timeouts count as backend failures.
    pub count_upstream_timeouts: bool,
    /// Whether upstream transport/protocol failures count as backend failures.
    pub count_upstream_protocol_failures: bool,
    /// Explicitly configured HTTP status codes counted as backend failures (empty by default).
    pub unhealthy_statuses: BTreeSet<u16>,
    /// Whether a non-failing upstream response resets consecutive passive failures and heals.
    pub heal_on_success: bool,
    /// Eligibility treatment while in `HealthStatus::Unknown`.
    pub initial_policy: InitialHealthPolicy,
}

impl Default for PassiveHealthConfig {
    fn default() -> Self {
        Self {
            unhealthy_failure_threshold: NonZeroU32::new(3).unwrap_or(NonZeroU32::MIN),
            count_connect_failures: true,
            count_upstream_timeouts: true,
            count_upstream_protocol_failures: true,
            unhealthy_statuses: BTreeSet::new(),
            heal_on_success: true,
            initial_policy: InitialHealthPolicy::TreatUnknownAsEligible,
        }
    }
}

/// Engine-neutral request outcome input to passive health & circuit breakers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PassiveOutcome {
    /// Upstream TCP/transport connect failed.
    ConnectFailed,
    /// Upstream timed out before completion.
    UpstreamTimeout,
    /// Upstream protocol or I/O failed mid-stream.
    UpstreamProtocolFailure,
    /// Upstream returned an HTTP response status code.
    ResponseStatus(u16),
    /// Downstream client cancelled or disconnected (neutral; never degrades backend).
    ClientCancelled,
    /// Downstream client sent malformed/unsupported input (neutral; never degrades backend).
    ClientError,
}

/// Explicit outcome returned by transport-layer [`ProbeTransport`] implementations.
///
/// Strictly distinguishes probe timeout from probe infrastructure failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProbeOutcome {
    /// Probe reached the backend and passed health criteria.
    Success,
    /// Backend responded, violating health criteria (e.g., unhealthy status code).
    FailedStatus(u16),
    /// Probe attempt timed out waiting for the backend.
    Timeout,
    /// Local probe execution infrastructure failed (does not silently count as healthy).
    InfrastructureError,
}

impl ProbeOutcome {
    /// Maps probe outcome to bounded metrics label.
    #[must_use]
    pub const fn as_metric_outcome(self) -> OutcomeLabel {
        match self {
            Self::Success => OutcomeLabel::Success,
            Self::FailedStatus(_) | Self::InfrastructureError => OutcomeLabel::UpstreamError,
            Self::Timeout => OutcomeLabel::TimedOut,
        }
    }
}

/// Input target passed from [`ActiveProbeScheduler`] into [`ProbeTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeTarget {
    /// Logical upstream group containing the backend.
    pub group_id: UpstreamGroupId,
    /// Target backend identifier.
    pub backend_id: BackendId,
    /// Destination endpoint configured in the snapshot.
    pub endpoint: UpstreamEndpoint,
    /// Per-probe timeout configured in policy.
    pub timeout: Duration,
    /// Pinned runtime generation at scheduling time.
    pub generation: RuntimeGeneration,
}

/// Narrow active health-probe transport seam.
///
/// `taiz-resilience` owns scheduling bounds and health state transitions; the transport
/// adapter (or mock tests) owns socket/TLS/DNS execution.
pub trait ProbeTransport: Send + Sync {
    /// Executes one bounded health probe against `target`.
    fn probe(&self, target: &ProbeTarget) -> ProbeOutcome;
}

/// Token binding a scheduled active probe to the exact state epoch & generation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProbeToken {
    /// Upstream group identifier.
    pub group_id: UpstreamGroupId,
    /// Backend identifier.
    pub backend_id: BackendId,
    /// Runtime generation of the snapshot at dispatch time.
    pub generation: RuntimeGeneration,
    /// Monotonic backend state epoch at dispatch time.
    pub epoch: u64,
}

type BackendKey = (UpstreamGroupId, BackendId);

#[derive(Debug, Clone)]
struct HealthEntry {
    status: HealthStatus,
    epoch: u64,
    generation: RuntimeGeneration,
    consecutive_active_successes: u32,
    consecutive_active_failures: u32,
    consecutive_passive_failures: u32,
    last_probe_at: Option<Duration>,
    last_probe_outcome: Option<ProbeOutcome>,
}

impl HealthEntry {
    fn new(generation: RuntimeGeneration) -> Self {
        Self {
            status: HealthStatus::Unknown,
            epoch: 1,
            generation,
            consecutive_active_successes: 0,
            consecutive_active_failures: 0,
            consecutive_passive_failures: 0,
            last_probe_at: None,
            last_probe_outcome: None,
        }
    }
}

/// Policy option controlling whether health states carry across runtime generations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GenerationStatePolicy {
    /// Preserve existing state for retained backends while bumping generation/pruning removed ones.
    #[default]
    RetainCompatibleBumpEpoch,
    /// Reset all backend health states to `Unknown` on every new generation.
    ResetOnNewGeneration,
}

/// Thread-safe, epoch-checked health registry across backends.
pub struct HealthRegistry {
    active_cfg: ActiveHealthConfig,
    passive_cfg: PassiveHealthConfig,
    gen_policy: GenerationStatePolicy,
    entries: Mutex<BTreeMap<BackendKey, Arc<Mutex<HealthEntry>>>>,
    clock: Arc<dyn ResilienceClock>,
    telemetry: Arc<dyn ResilienceTelemetrySink>,
    metrics: Arc<dyn MetricsRecorder>,
}

impl std::fmt::Debug for HealthRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HealthRegistry")
            .field("active_cfg", &self.active_cfg)
            .field("passive_cfg", &self.passive_cfg)
            .field("gen_policy", &self.gen_policy)
            .finish_non_exhaustive()
    }
}

impl HealthRegistry {
    /// Validates configs and builds an empty [`HealthRegistry`].
    pub fn try_new(
        active_cfg: ActiveHealthConfig,
        passive_cfg: PassiveHealthConfig,
        gen_policy: GenerationStatePolicy,
        clock: Arc<dyn ResilienceClock>,
        telemetry: Arc<dyn ResilienceTelemetrySink>,
    ) -> Result<Self, ResilienceError> {
        Self::with_metrics(
            active_cfg,
            passive_cfg,
            gen_policy,
            clock,
            telemetry,
            Arc::new(NoopMetricsRecorder),
        )
    }

    /// Validates configs and builds a [`HealthRegistry`] wired to a bounded [`MetricsRecorder`].
    pub fn with_metrics(
        active_cfg: ActiveHealthConfig,
        passive_cfg: PassiveHealthConfig,
        gen_policy: GenerationStatePolicy,
        clock: Arc<dyn ResilienceClock>,
        telemetry: Arc<dyn ResilienceTelemetrySink>,
        metrics: Arc<dyn MetricsRecorder>,
    ) -> Result<Self, ResilienceError> {
        active_cfg.validate()?;
        Ok(Self {
            active_cfg,
            passive_cfg,
            gen_policy,
            entries: Mutex::new(BTreeMap::new()),
            clock,
            telemetry,
            metrics,
        })
    }

    /// Creates a registry with default production monotonic clock and no-op telemetry.
    pub fn with_defaults(
        active_cfg: ActiveHealthConfig,
        passive_cfg: PassiveHealthConfig,
    ) -> Result<Self, ResilienceError> {
        Self::try_new(
            active_cfg,
            passive_cfg,
            GenerationStatePolicy::RetainCompatibleBumpEpoch,
            Arc::new(MonotonicClock::new()),
            Arc::new(NoopTelemetrySink),
        )
    }

    /// Returns the active probe configuration.
    #[must_use]
    pub const fn active_config(&self) -> &ActiveHealthConfig {
        &self.active_cfg
    }

    /// Returns whether `backend_id` in `group_id` is currently eligible under health policy.
    pub fn is_eligible(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<bool, ResilienceError> {
        let entry_arc = self.get_or_create_entry(group_id, backend_id, generation)?;
        let guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("backend health entry lock poisoned"),
            })?;
        Ok(match guard.status {
            HealthStatus::Healthy => true,
            HealthStatus::Unhealthy => false,
            HealthStatus::Unknown => {
                let initial = self.active_cfg.initial_policy;
                let passive_initial = self.passive_cfg.initial_policy;
                initial == InitialHealthPolicy::TreatUnknownAsEligible
                    && passive_initial == InitialHealthPolicy::TreatUnknownAsEligible
            }
        })
    }

    /// Inspects current [`HealthStatus`] and epoch for `(group_id, backend_id)`.
    pub fn inspect(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<(HealthStatus, u64, Option<ProbeOutcome>), ResilienceError> {
        let entry_arc = self.get_or_create_entry(group_id, backend_id, generation)?;
        let guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("backend health entry lock poisoned"),
            })?;
        Ok((guard.status, guard.epoch, guard.last_probe_outcome))
    }

    /// Captures a [`ProbeToken`] at dispatch time so late results with stale epochs are ignored.
    pub fn issue_probe_token(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<ProbeToken, ResilienceError> {
        let entry_arc = self.get_or_create_entry(group_id, backend_id, generation)?;
        let guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("backend health entry lock poisoned"),
            })?;
        Ok(ProbeToken {
            group_id: group_id.clone(),
            backend_id: backend_id.clone(),
            generation: guard.generation,
            epoch: guard.epoch,
        })
    }

    /// Applies an active probe outcome only if `token.epoch` matches the backend's current epoch.
    pub fn record_probe_outcome(
        &self,
        token: &ProbeToken,
        outcome: ProbeOutcome,
    ) -> Result<HealthStatus, ResilienceError> {
        let now = self.clock.now();
        let entry_arc =
            self.get_or_create_entry(&token.group_id, &token.backend_id, token.generation)?;
        let mut guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("backend health entry lock poisoned"),
            })?;

        if guard.epoch != token.epoch {
            return Err(ResilienceError::StaleEpoch {
                current_epoch: guard.epoch,
                provided_epoch: token.epoch,
            });
        }

        self.metrics
            .record_health_probe(outcome.as_metric_outcome());
        guard.last_probe_at = Some(now);
        guard.last_probe_outcome = Some(outcome);
        let prev = guard.status;

        match outcome {
            ProbeOutcome::Success => {
                guard.consecutive_active_failures = 0;
                guard.consecutive_passive_failures = 0;
                guard.consecutive_active_successes =
                    guard.consecutive_active_successes.saturating_add(1);
                if guard.consecutive_active_successes >= self.active_cfg.healthy_threshold.get() {
                    guard.status = HealthStatus::Healthy;
                }
            }
            ProbeOutcome::FailedStatus(_)
            | ProbeOutcome::Timeout
            | ProbeOutcome::InfrastructureError => {
                guard.consecutive_active_successes = 0;
                guard.consecutive_active_failures =
                    guard.consecutive_active_failures.saturating_add(1);
                if guard.consecutive_active_failures >= self.active_cfg.unhealthy_threshold.get() {
                    guard.status = HealthStatus::Unhealthy;
                }
            }
        }

        let next = guard.status;
        let genn = guard.generation;
        drop(guard);

        if prev != next {
            self.emit_transition(&token.group_id, &token.backend_id, genn, prev, next);
        }
        Ok(next)
    }

    /// Feeds passive request outcome telemetry into the health state machine.
    ///
    /// Client cancellations and client 4xx-style failures NEVER count against backend health.
    pub fn record_passive_outcome(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
        outcome: PassiveOutcome,
    ) -> Result<HealthStatus, ResilienceError> {
        let entry_arc = self.get_or_create_entry(group_id, backend_id, generation)?;
        let mut guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("backend health entry lock poisoned"),
            })?;

        if matches!(
            outcome,
            PassiveOutcome::ClientCancelled | PassiveOutcome::ClientError
        ) {
            return Ok(guard.status);
        }

        let prev = guard.status;
        let is_failure = match outcome {
            PassiveOutcome::ConnectFailed => self.passive_cfg.count_connect_failures,
            PassiveOutcome::UpstreamTimeout => self.passive_cfg.count_upstream_timeouts,
            PassiveOutcome::UpstreamProtocolFailure => {
                self.passive_cfg.count_upstream_protocol_failures
            }
            PassiveOutcome::ResponseStatus(code) => {
                self.passive_cfg.unhealthy_statuses.contains(&code)
            }
            PassiveOutcome::ClientCancelled | PassiveOutcome::ClientError => false,
        };

        if is_failure {
            guard.consecutive_passive_failures =
                guard.consecutive_passive_failures.saturating_add(1);
            if guard.consecutive_passive_failures
                >= self.passive_cfg.unhealthy_failure_threshold.get()
            {
                guard.status = HealthStatus::Unhealthy;
            }
        } else {
            guard.consecutive_passive_failures = 0;
            if self.passive_cfg.heal_on_success && prev == HealthStatus::Unhealthy {
                guard.status = HealthStatus::Healthy;
            }
        }

        let next = guard.status;
        let genn = guard.generation;
        drop(guard);

        if prev != next {
            self.emit_transition(group_id, backend_id, genn, prev, next);
        }
        Ok(next)
    }

    /// Reconciles active backend set for a new snapshot generation, pruning removed backends
    /// and bumping epochs so late old-generation probes cannot mutate state.
    pub fn reconcile_backends(
        &self,
        generation: RuntimeGeneration,
        active_keys: &BTreeSet<BackendKey>,
    ) -> Result<usize, ResilienceError> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("health registry map lock poisoned"),
            })?;
        let before = map.len();
        map.retain(|key, _| active_keys.contains(key));
        let removed = before.saturating_sub(map.len());

        for entry_arc in map.values() {
            if let Ok(mut guard) = entry_arc.lock()
                && guard.generation < generation
            {
                match self.gen_policy {
                    GenerationStatePolicy::ResetOnNewGeneration => {
                        let next_epoch = guard.epoch.saturating_add(1);
                        *guard = HealthEntry::new(generation);
                        guard.epoch = next_epoch;
                    }
                    GenerationStatePolicy::RetainCompatibleBumpEpoch => {
                        guard.generation = generation;
                        guard.epoch = guard.epoch.saturating_add(1);
                    }
                }
            }
        }

        for key in active_keys {
            map.entry(key.clone())
                .or_insert_with(|| Arc::new(Mutex::new(HealthEntry::new(generation))));
        }

        Ok(removed)
    }

    /// Returns the count of tracked backend entries (verifies bounded cleanup).
    pub fn tracked_backend_count(&self) -> Result<usize, ResilienceError> {
        let map = self
            .entries
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("health registry map lock poisoned"),
            })?;
        Ok(map.len())
    }

    fn emit_transition(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
        from: HealthStatus,
        to: HealthStatus,
    ) {
        self.metrics
            .record_health_transition(from.as_metric_label(), to.as_metric_label());
        tracing::info!(
            subsystem = "resilience",
            operation = "health_transition",
            group_id = %group_id,
            backend_id = %backend_id,
            generation = generation.value(),
            from = from.as_str(),
            to = to.as_str(),
            "backend health state transitioned"
        );
        let _ = self
            .telemetry
            .record_event(&ResilienceEvent::HealthTransition {
                group_id: group_id.clone(),
                backend_id: backend_id.clone(),
                generation,
                from: from.as_str(),
                to: to.as_str(),
            });
    }

    fn get_or_create_entry(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<Arc<Mutex<HealthEntry>>, ResilienceError> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("health registry map lock poisoned"),
            })?;
        let key = (group_id.clone(), backend_id.clone());
        Ok(Arc::clone(map.entry(key).or_insert_with(|| {
            Arc::new(Mutex::new(HealthEntry::new(generation)))
        })))
    }
}

#[derive(Debug)]
struct ProbeJob {
    token: ProbeToken,
    endpoint: UpstreamEndpoint,
    timeout: Duration,
}

#[derive(Debug)]
struct SchedulerQueue {
    pending: VecDeque<ProbeJob>,
    stopped: bool,
    active_workers: usize,
}

/// Bounded active health-probe executor isolated from request processing.
pub struct ActiveProbeScheduler {
    registry: Arc<HealthRegistry>,
    clock: Arc<dyn ResilienceClock>,
    jitter: Arc<dyn JitterSource>,
    queue: Arc<(Mutex<SchedulerQueue>, Condvar)>,
    max_queued: usize,
    stop_flag: Arc<AtomicBool>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl std::fmt::Debug for ActiveProbeScheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveProbeScheduler")
            .field("max_queued", &self.max_queued)
            .finish_non_exhaustive()
    }
}

impl ActiveProbeScheduler {
    /// Spawns a bounded worker pool executing probes via [`ProbeTransport`].
    pub fn start(
        registry: Arc<HealthRegistry>,
        transport: Arc<dyn ProbeTransport>,
        clock: Arc<dyn ResilienceClock>,
        jitter: Arc<dyn JitterSource>,
    ) -> Result<Self, ResilienceError> {
        let cfg = registry.active_config().clone();
        cfg.validate()?;

        let max_workers = cfg.max_concurrent_probes.get();
        let max_queued = cfg.max_queued_probes.get();
        let queue = Arc::new((
            Mutex::new(SchedulerQueue {
                pending: VecDeque::with_capacity(max_queued.min(64)),
                stopped: false,
                active_workers: 0,
            }),
            Condvar::new(),
        ));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let mut joins = Vec::with_capacity(max_workers);
        for idx in 0..max_workers {
            let q = Arc::clone(&queue);
            let t = Arc::clone(&transport);
            let reg = Arc::clone(&registry);
            let stop = Arc::clone(&stop_flag);
            let builder = thread::Builder::new().name(format!("taiz-probe-{idx}"));
            let join = builder
                .spawn(move || Self::worker_loop(q, t, reg, stop))
                .map_err(|_| ResilienceError::InternalFailure {
                    reason: Arc::from("failed to spawn bounded probe worker thread"),
                })?;
            joins.push(join);
        }

        Ok(Self {
            registry,
            clock,
            jitter,
            queue,
            max_queued,
            stop_flag,
            workers: Mutex::new(joins),
        })
    }

    /// Creates a bounded probe scheduler with default monotonic clock and zero jitter.
    pub fn start_default(
        registry: Arc<HealthRegistry>,
        transport: Arc<dyn ProbeTransport>,
    ) -> Result<Self, ResilienceError> {
        Self::start(
            registry,
            transport,
            Arc::new(MonotonicClock::new()),
            Arc::new(ZeroJitter),
        )
    }

    /// Returns whether a backend is due for a probe at current [`ResilienceClock::now()`]
    /// including bounded jitter (`<= config.max_jitter`).
    pub fn is_probe_due(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<bool, ResilienceError> {
        let entry_arc = self
            .registry
            .get_or_create_entry(group_id, backend_id, generation)?;
        let guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("backend health entry lock poisoned"),
            })?;
        let Some(last) = guard.last_probe_at else {
            return Ok(true);
        };
        let cfg = self.registry.active_config();
        let jit = self.jitter.next_jitter(cfg.max_jitter);
        let due_at = last.saturating_add(cfg.interval).saturating_add(jit);
        Ok(self.clock.now() >= due_at)
    }

    /// Enqueues a single bounded probe for `candidate` without blocking if the queue is full.
    pub fn schedule_candidate(
        &self,
        group_id: &UpstreamGroupId,
        generation: RuntimeGeneration,
        candidate: &BackendCandidate,
    ) -> Result<ProbeToken, ResilienceError> {
        if self.stop_flag.load(Ordering::Acquire) {
            return Err(ResilienceError::ProbeSchedulerRejected {
                reason: Arc::from("probe scheduler is shutting down"),
            });
        }

        let token = self
            .registry
            .issue_probe_token(group_id, candidate.id(), generation)?;
        let job = ProbeJob {
            token: token.clone(),
            endpoint: candidate.endpoint().clone(),
            timeout: self.registry.active_config().timeout,
        };

        let (lock, cv) = &*self.queue;
        let mut guard = lock.lock().map_err(|_| ResilienceError::InternalFailure {
            reason: Arc::from("probe scheduler queue lock poisoned"),
        })?;
        if guard.stopped {
            return Err(ResilienceError::ProbeSchedulerRejected {
                reason: Arc::from("probe scheduler is stopped"),
            });
        }
        if guard.pending.len() >= self.max_queued {
            return Err(ResilienceError::ProbeSchedulerRejected {
                reason: Arc::from("bounded active probe queue is full"),
            });
        }
        guard.pending.push_back(job);
        cv.notify_one();
        Ok(token)
    }

    /// Returns currently pending queued + active worker probe counts.
    pub fn queue_depth(&self) -> Result<(usize, usize), ResilienceError> {
        let (lock, _) = &*self.queue;
        let guard = lock.lock().map_err(|_| ResilienceError::InternalFailure {
            reason: Arc::from("probe scheduler queue lock poisoned"),
        })?;
        Ok((guard.pending.len(), guard.active_workers))
    }

    /// Cancels queued unstarted probes and waits up to `timeout` for in-flight workers to idle.
    pub fn shutdown(&self, timeout: Duration) -> Result<bool, ResilienceError> {
        self.stop_flag.store(true, Ordering::Release);
        let (lock, cv) = &*self.queue;
        let deadline = std::time::Instant::now() + timeout;
        {
            let mut guard = lock.lock().map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("probe scheduler queue lock poisoned"),
            })?;
            guard.stopped = true;
            guard.pending.clear();
            cv.notify_all();

            while guard.active_workers > 0 {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    return Ok(false);
                }
                let (next_guard, wait_res) = cv.wait_timeout(guard, remaining).map_err(|_| {
                    ResilienceError::InternalFailure {
                        reason: Arc::from("probe scheduler condvar wait failed"),
                    }
                })?;
                guard = next_guard;
                if wait_res.timed_out() && guard.active_workers > 0 {
                    return Ok(false);
                }
            }
        }

        if let Ok(mut workers) = self.workers.lock() {
            for handle in workers.drain(..) {
                let _ = handle.join();
            }
        }
        Ok(true)
    }

    fn worker_loop(
        queue: Arc<(Mutex<SchedulerQueue>, Condvar)>,
        transport: Arc<dyn ProbeTransport>,
        registry: Arc<HealthRegistry>,
        stop: Arc<AtomicBool>,
    ) {
        let (lock, cv) = &*queue;
        loop {
            let job = {
                let Ok(mut guard) = lock.lock() else {
                    return;
                };
                while guard.pending.is_empty() && !guard.stopped && !stop.load(Ordering::Acquire) {
                    let Ok(next) = cv.wait(guard) else {
                        return;
                    };
                    guard = next;
                }
                if guard.stopped || stop.load(Ordering::Acquire) {
                    return;
                }
                let Some(next_job) = guard.pending.pop_front() else {
                    continue;
                };
                guard.active_workers += 1;
                next_job
            };

            let span = tracing::debug_span!(
                "resilience.active_probe",
                group_id = %job.token.group_id,
                backend_id = %job.token.backend_id,
                generation = job.token.generation.value(),
                epoch = job.token.epoch
            );
            let _entered = span.enter();
            let target = ProbeTarget {
                group_id: job.token.group_id.clone(),
                backend_id: job.token.backend_id.clone(),
                endpoint: job.endpoint,
                timeout: job.timeout,
                generation: job.token.generation,
            };
            let outcome = transport.probe(&target);
            if let Err(err) = registry.record_probe_outcome(&job.token, outcome) {
                tracing::debug!(
                    subsystem = "resilience",
                    operation = "active_probe",
                    group_id = %job.token.group_id,
                    backend_id = %job.token.backend_id,
                    epoch = job.token.epoch,
                    error_code = %err.code(),
                    "active probe outcome not applied"
                );
            }

            if let Ok(mut guard) = lock.lock() {
                guard.active_workers = guard.active_workers.saturating_sub(1);
                if guard.active_workers == 0 {
                    cv.notify_all();
                }
            }
        }
    }
}

impl Drop for ActiveProbeScheduler {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let (lock, cv) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.stopped = true;
            guard.pending.clear();
            cv.notify_all();
        }
        if let Ok(mut workers) = self.workers.lock() {
            for handle in workers.drain(..) {
                let _ = handle.join();
            }
        }
    }
}
