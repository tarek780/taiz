//! Separated circuit breaker state machine (`Closed`, `Open`, `HalfOpen`) with epoch guards.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use taiz_domain::{BackendId, RuntimeGeneration, UpstreamGroupId};

use crate::resilience::clock::{
    MonotonicClock, NoopTelemetrySink, ResilienceClock, ResilienceEvent, ResilienceTelemetrySink,
};
use crate::resilience::error::ResilienceError;
use crate::resilience::health::{GenerationStatePolicy, PassiveOutcome};

/// Product-owned circuit-breaker state (independent from [`crate::resilience::HealthStatus`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CircuitState {
    /// Normal traffic admitted; failures are tracked within the configured window.
    Closed,
    /// Traffic blocked until `open_duration` elapses using [`ResilienceClock`].
    Open,
    /// Recovery state admitting at most `half_open_max_trials` concurrent requests.
    HalfOpen,
}

impl CircuitState {
    /// Returns a bounded label for telemetry.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Open => "open",
            Self::HalfOpen => "half_open",
        }
    }
}

/// How client cancellations or neutral errors affect circuit-breaker trial slots and failure counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CircuitCancellationPolicy {
    /// Client cancellations release any active half-open trial slot without counting as failure or success.
    #[default]
    NeutralReleaseTrial,
}

/// Configuration for per-backend circuit breakers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircuitBreakerConfig {
    /// Failures within `failure_window` required to trip `Closed -> Open`.
    pub failure_threshold: NonZeroU32,
    /// Sliding observation window for counting failures while `Closed`.
    pub failure_window: Duration,
    /// Cooldown period in `Open` before transitioning to `HalfOpen`.
    pub open_duration: Duration,
    /// Maximum concurrent trial requests allowed in `HalfOpen`.
    pub half_open_max_trials: NonZeroU32,
    /// Consecutive successful trials required to close `HalfOpen -> Closed`.
    pub half_open_success_threshold: NonZeroU32,
    /// Whether TCP/transport connect failures trip the breaker.
    pub count_connect_failures: bool,
    /// Whether upstream timeouts trip the breaker.
    pub count_upstream_timeouts: bool,
    /// Whether upstream protocol/transport failures trip the breaker.
    pub count_upstream_protocol_failures: bool,
    /// Explicitly opt-in HTTP status codes that count as breaker failures (empty by default).
    pub failure_statuses: BTreeSet<u16>,
    /// Policy for handling client cancellation / client error outcomes.
    pub cancellation_policy: CircuitCancellationPolicy,
}

impl CircuitBreakerConfig {
    /// Validates window and cooldown durations.
    pub fn validate(&self) -> Result<(), ResilienceError> {
        if self.failure_window.is_zero() {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("circuit breaker failure_window must be non-zero"),
            });
        }
        if self.open_duration.is_zero() {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("circuit breaker open_duration must be non-zero"),
            });
        }
        Ok(())
    }
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        Self {
            failure_threshold: NonZeroU32::new(5).unwrap_or(NonZeroU32::MIN),
            failure_window: Duration::from_secs(30),
            open_duration: Duration::from_secs(10),
            half_open_max_trials: NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN),
            half_open_success_threshold: NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN),
            count_connect_failures: true,
            count_upstream_timeouts: true,
            count_upstream_protocol_failures: true,
            failure_statuses: BTreeSet::new(),
            cancellation_policy: CircuitCancellationPolicy::NeutralReleaseTrial,
        }
    }
}

/// Race-safe admission permit binding an attempt to a specific breaker epoch.
///
/// Half-open trial reservations decrement when [`CircuitBreakerRegistry::record_outcome`]
/// completes or explicitly on drop cancellation if not finalized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionPermit {
    /// Upstream group identifier.
    pub group_id: UpstreamGroupId,
    /// Backend identifier.
    pub backend_id: BackendId,
    /// Runtime generation at admission time.
    pub generation: RuntimeGeneration,
    /// Breaker epoch at admission time (late outcomes from older epochs are ignored).
    pub epoch: u64,
    /// Whether this permit consumed a bounded half-open trial slot.
    pub is_half_open_trial: bool,
}

type BackendKey = (UpstreamGroupId, BackendId);

#[derive(Debug)]
struct BreakerEntry {
    state: CircuitState,
    epoch: u64,
    generation: RuntimeGeneration,
    recent_failures: VecDeque<Duration>,
    opened_at: Duration,
    half_open_active_trials: u32,
    half_open_successes: u32,
}

impl BreakerEntry {
    fn new(generation: RuntimeGeneration) -> Self {
        Self {
            state: CircuitState::Closed,
            epoch: 1,
            generation,
            recent_failures: VecDeque::new(),
            opened_at: Duration::ZERO,
            half_open_active_trials: 0,
            half_open_successes: 0,
        }
    }

    fn advance_open_if_elapsed(&mut self, cfg: &CircuitBreakerConfig, now: Duration) -> Option<(&'static str, u64)> {
        if self.state == CircuitState::Open
            && now >= self.opened_at.saturating_add(cfg.open_duration)
        {
            self.state = CircuitState::HalfOpen;
            self.epoch = self.epoch.saturating_add(1);
            self.half_open_active_trials = 0;
            self.half_open_successes = 0;
            self.recent_failures.clear();
            return Some(("open", self.epoch));
        }
        None
    }

    fn prune_window(&mut self, window: Duration, now: Duration) {
        let cutoff = now.saturating_sub(window);
        while let Some(&front) = self.recent_failures.front() {
            if front < cutoff {
                self.recent_failures.pop_front();
            } else {
                break;
            }
        }
    }
}

/// Thread-safe, per-backend isolated circuit-breaker registry with epoch guards.
pub struct CircuitBreakerRegistry {
    cfg: CircuitBreakerConfig,
    gen_policy: GenerationStatePolicy,
    entries: Mutex<BTreeMap<BackendKey, Arc<Mutex<BreakerEntry>>>>,
    clock: Arc<dyn ResilienceClock>,
    telemetry: Arc<dyn ResilienceTelemetrySink>,
}

impl std::fmt::Debug for CircuitBreakerRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CircuitBreakerRegistry")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl CircuitBreakerRegistry {
    /// Validates config and builds an empty [`CircuitBreakerRegistry`].
    pub fn try_new(
        cfg: CircuitBreakerConfig,
        gen_policy: GenerationStatePolicy,
        clock: Arc<dyn ResilienceClock>,
        telemetry: Arc<dyn ResilienceTelemetrySink>,
    ) -> Result<Self, ResilienceError> {
        cfg.validate()?;
        Ok(Self {
            cfg,
            gen_policy,
            entries: Mutex::new(BTreeMap::new()),
            clock,
            telemetry,
        })
    }

    /// Creates a registry with default production monotonic clock and no-op telemetry.
    pub fn with_defaults(cfg: CircuitBreakerConfig) -> Result<Self, ResilienceError> {
        Self::try_new(
            cfg,
            GenerationStatePolicy::RetainCompatibleBumpEpoch,
            Arc::new(MonotonicClock::new()),
            Arc::new(NoopTelemetrySink),
        )
    }

    /// Checks whether a backend is currently selectable by WP-008 eligibility filtering.
    ///
    /// - `Closed` -> eligible.
    /// - `Open` -> ineligible until `open_duration` elapses (transitions lazily to `HalfOpen`).
    /// - `HalfOpen` -> eligible ONLY when active half-open trials are strictly below `half_open_max_trials`.
    pub fn is_eligible_for_routing(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<bool, ResilienceError> {
        let now = self.clock.now();
        let entry_arc = self.get_or_create_entry(group_id, backend_id, generation)?;
        let mut guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("circuit breaker entry lock poisoned"),
            })?;
        let transition = guard.advance_open_if_elapsed(&self.cfg, now);
        let eligible = match guard.state {
            CircuitState::Closed => true,
            CircuitState::Open => false,
            CircuitState::HalfOpen => {
                guard.half_open_active_trials < self.cfg.half_open_max_trials.get()
            }
        };
        drop(guard);

        if let Some((from, epoch)) = transition {
            self.emit_transition(group_id, backend_id, epoch, from, "half_open");
        }
        Ok(eligible)
    }

    /// Atomically attempts to admit a single request attempt for `(group_id, backend_id)`.
    ///
    /// Enforces `half_open_max_trials` strictly under concurrency so ordinary filtering cannot bypass it.
    pub fn try_acquire_permit(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<AdmissionPermit, ResilienceError> {
        let now = self.clock.now();
        let entry_arc = self.get_or_create_entry(group_id, backend_id, generation)?;
        let mut guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("circuit breaker entry lock poisoned"),
            })?;
        let transition = guard.advance_open_if_elapsed(&self.cfg, now);

        let result = match guard.state {
            CircuitState::Closed => Ok(AdmissionPermit {
                group_id: group_id.clone(),
                backend_id: backend_id.clone(),
                generation,
                epoch: guard.epoch,
                is_half_open_trial: false,
            }),
            CircuitState::Open => Err(ResilienceError::CircuitOpen {
                group_id: group_id.clone(),
                backend_id: backend_id.clone(),
                half_open_saturated: false,
            }),
            CircuitState::HalfOpen => {
                if guard.half_open_active_trials >= self.cfg.half_open_max_trials.get() {
                    Err(ResilienceError::CircuitOpen {
                        group_id: group_id.clone(),
                        backend_id: backend_id.clone(),
                        half_open_saturated: true,
                    })
                } else {
                    guard.half_open_active_trials += 1;
                    Ok(AdmissionPermit {
                        group_id: group_id.clone(),
                        backend_id: backend_id.clone(),
                        generation,
                        epoch: guard.epoch,
                        is_half_open_trial: true,
                    })
                }
            }
        };
        drop(guard);

        if let Some((from, epoch)) = transition {
            self.emit_transition(group_id, backend_id, epoch, from, "half_open");
        }
        result
    }

    /// Records the result of an admitted attempt, validating `permit.epoch` so late old-epoch
    /// outcomes cannot corrupt newer circuit state.
    pub fn record_outcome(
        &self,
        permit: &AdmissionPermit,
        outcome: PassiveOutcome,
    ) -> Result<CircuitState, ResilienceError> {
        let now = self.clock.now();
        let entry_arc =
            self.get_or_create_entry(&permit.group_id, &permit.backend_id, permit.generation)?;
        let mut guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("circuit breaker entry lock poisoned"),
            })?;

        if guard.epoch != permit.epoch {
            return Err(ResilienceError::StaleEpoch {
                current_epoch: guard.epoch,
                provided_epoch: permit.epoch,
            });
        }

        if permit.is_half_open_trial {
            guard.half_open_active_trials = guard.half_open_active_trials.saturating_sub(1);
        }

        if matches!(
            outcome,
            PassiveOutcome::ClientCancelled | PassiveOutcome::ClientError
        ) {
            return Ok(guard.state);
        }

        let is_failure = self.is_breaker_failure(outcome);
        let prev = guard.state;
        let mut transition_to: Option<(&'static str, &'static str, u64)> = None;

        match guard.state {
            CircuitState::Closed => {
                if is_failure {
                    guard.prune_window(self.cfg.failure_window, now);
                    guard.recent_failures.push_back(now);
                    if guard.recent_failures.len() >= self.cfg.failure_threshold.get() as usize {
                        guard.state = CircuitState::Open;
                        guard.opened_at = now;
                        guard.recent_failures.clear();
                        guard.epoch = guard.epoch.saturating_add(1);
                        transition_to = Some((prev.as_str(), "open", guard.epoch));
                    }
                }
            }
            CircuitState::Open => {
                // Late outcomes for Open epoch cannot alter state further (epoch guard above handles normal races).
            }
            CircuitState::HalfOpen => {
                if is_failure {
                    guard.state = CircuitState::Open;
                    guard.opened_at = now;
                    guard.half_open_active_trials = 0;
                    guard.half_open_successes = 0;
                    guard.epoch = guard.epoch.saturating_add(1);
                    transition_to = Some((prev.as_str(), "open", guard.epoch));
                } else {
                    guard.half_open_successes = guard.half_open_successes.saturating_add(1);
                    if guard.half_open_successes >= self.cfg.half_open_success_threshold.get() {
                        guard.state = CircuitState::Closed;
                        guard.half_open_active_trials = 0;
                        guard.half_open_successes = 0;
                        guard.recent_failures.clear();
                        guard.epoch = guard.epoch.saturating_add(1);
                        transition_to = Some((prev.as_str(), "closed", guard.epoch));
                    }
                }
            }
        }

        let final_state = guard.state;
        drop(guard);

        if let Some((from, to, epoch)) = transition_to {
            self.emit_transition(&permit.group_id, &permit.backend_id, epoch, from, to);
        }
        Ok(final_state)
    }

    /// Inspects current [`CircuitState`], epoch, and active half-open trials.
    pub fn inspect(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<(CircuitState, u64, u32), ResilienceError> {
        let now = self.clock.now();
        let entry_arc = self.get_or_create_entry(group_id, backend_id, generation)?;
        let mut guard = entry_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("circuit breaker entry lock poisoned"),
            })?;
        let transition = guard.advance_open_if_elapsed(&self.cfg, now);
        let res = (guard.state, guard.epoch, guard.half_open_active_trials);
        drop(guard);

        if let Some((from, epoch)) = transition {
            self.emit_transition(group_id, backend_id, epoch, from, "half_open");
        }
        Ok(res)
    }

    /// Prunes removed backends and bumps epochs / resets state for new runtime generations.
    pub fn reconcile_backends(
        &self,
        generation: RuntimeGeneration,
        active_keys: &BTreeSet<BackendKey>,
    ) -> Result<usize, ResilienceError> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("circuit breaker map lock poisoned"),
            })?;
        let before = map.len();
        map.retain(|k, _| active_keys.contains(k));
        let removed = before.saturating_sub(map.len());

        for entry_arc in map.values() {
            if let Ok(mut guard) = entry_arc.lock()
                && guard.generation < generation
            {
                match self.gen_policy {
                    GenerationStatePolicy::ResetOnNewGeneration => {
                        let next_epoch = guard.epoch.saturating_add(1);
                        *guard = BreakerEntry::new(generation);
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
                .or_insert_with(|| Arc::new(Mutex::new(BreakerEntry::new(generation))));
        }

        Ok(removed)
    }

    fn is_breaker_failure(&self, outcome: PassiveOutcome) -> bool {
        match outcome {
            PassiveOutcome::ConnectFailed => self.cfg.count_connect_failures,
            PassiveOutcome::UpstreamTimeout => self.cfg.count_upstream_timeouts,
            PassiveOutcome::UpstreamProtocolFailure => self.cfg.count_upstream_protocol_failures,
            PassiveOutcome::ResponseStatus(code) => self.cfg.failure_statuses.contains(&code),
            PassiveOutcome::ClientCancelled | PassiveOutcome::ClientError => false,
        }
    }

    fn emit_transition(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        epoch: u64,
        from: &'static str,
        to: &'static str,
    ) {
        let _ = self
            .telemetry
            .record_event(&ResilienceEvent::CircuitTransition {
                group_id: group_id.clone(),
                backend_id: backend_id.clone(),
                epoch,
                from,
                to,
            });
    }

    fn get_or_create_entry(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: &BackendId,
        generation: RuntimeGeneration,
    ) -> Result<Arc<Mutex<BreakerEntry>>, ResilienceError> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("circuit breaker map lock poisoned"),
            })?;
        let key = (group_id.clone(), backend_id.clone());
        Ok(Arc::clone(
            map.entry(key)
                .or_insert_with(|| Arc::new(Mutex::new(BreakerEntry::new(generation)))),
        ))
    }
}
