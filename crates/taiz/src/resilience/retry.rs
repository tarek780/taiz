//! Retry/failover decision engine, bounded retry budgets, and distinct timeout policies.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use taiz_domain::{BackendId, HttpMethod, UpstreamGroupId};

use crate::pipeline::{BodyStreamState, RequestDescription, UpstreamAttemptFailure};
use crate::resilience::clock::{JitterSource, ResilienceClock};
use crate::resilience::error::ResilienceError;

/// Distinct timeout policy values applied at their respective boundaries (`SPEC.md` §9).
///
/// - `connect_timeout`: TCP/TLS connect phase (WP-010 / adapter peer).
/// - `per_try_timeout`: individual upstream attempt read/write bound (WP-006 / adapter).
/// - `overall_deadline`: end-to-end budget across initial + all retry/failover attempts.
/// - `probe_timeout`: active health-probe timeout (WP-009 scheduler -> WP-010 transport).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeoutPolicy {
    /// Upstream connect phase timeout.
    pub connect_timeout: Duration,
    /// Per-attempt upstream request/response timeout.
    pub per_try_timeout: Duration,
    /// Overall request/upstream deadline across all attempts.
    pub overall_deadline: Duration,
    /// Active health-probe execution timeout.
    pub probe_timeout: Duration,
}

impl TimeoutPolicy {
    /// Validates that all four timeout boundaries are strictly non-zero and consistent.
    pub fn validate(&self) -> Result<(), ResilienceError> {
        if self.connect_timeout.is_zero()
            || self.per_try_timeout.is_zero()
            || self.overall_deadline.is_zero()
            || self.probe_timeout.is_zero()
        {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("all timeout policy values must be strictly non-zero"),
            });
        }
        if self.per_try_timeout > self.overall_deadline {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("per_try_timeout must not exceed overall_deadline"),
            });
        }
        Ok(())
    }
}

impl Default for TimeoutPolicy {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(2),
            per_try_timeout: Duration::from_secs(10),
            overall_deadline: Duration::from_secs(30),
            probe_timeout: Duration::from_secs(1),
        }
    }
}

/// Scope at which retry budget tokens are accounted and isolated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RetryBudgetScope {
    /// Isolated budget per `(UpstreamGroupId, BackendId)`.
    PerBackend,
    /// Isolated budget per `UpstreamGroupId` (default).
    #[default]
    PerUpstreamGroup,
    /// Shared process-wide retry budget.
    Process,
}

/// Bounded token-bucket retry budget configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryBudgetConfig {
    /// Maximum accumulated retry tokens (burst limit).
    pub max_tokens: NonZeroU32,
    /// Steady-state token refill rate per second (0 disables time-based refill).
    pub refill_per_second: u32,
    /// Isolation scope for budget buckets.
    pub scope: RetryBudgetScope,
}

impl Default for RetryBudgetConfig {
    fn default() -> Self {
        Self {
            max_tokens: NonZeroU32::new(100).unwrap_or(NonZeroU32::MIN),
            refill_per_second: 20,
            scope: RetryBudgetScope::PerUpstreamGroup,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum BudgetKey {
    Process,
    Group(UpstreamGroupId),
    Backend(UpstreamGroupId, BackendId),
}

#[derive(Debug)]
struct TokenBucket {
    tokens_millis: u64,
    last_refill: Duration,
}

/// Concurrency-safe, bounded token-bucket retry budget isolated by [`RetryBudgetScope`].
pub struct RetryBudget {
    cfg: RetryBudgetConfig,
    buckets: Mutex<BTreeMap<BudgetKey, Arc<Mutex<TokenBucket>>>>,
    clock: Arc<dyn ResilienceClock>,
}

impl std::fmt::Debug for RetryBudget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RetryBudget")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl RetryBudget {
    /// Builds a bounded retry budget backed by `clock`.
    #[must_use]
    pub fn new(cfg: RetryBudgetConfig, clock: Arc<dyn ResilienceClock>) -> Self {
        Self {
            cfg,
            buckets: Mutex::new(BTreeMap::new()),
            clock,
        }
    }

    /// Attempts to consume 1 retry token for `(group_id, backend_id)`.
    pub fn try_acquire(
        &self,
        group_id: &UpstreamGroupId,
        backend_id: Option<&BackendId>,
    ) -> Result<bool, ResilienceError> {
        let now = self.clock.now();
        let key = match self.cfg.scope {
            RetryBudgetScope::Process => BudgetKey::Process,
            RetryBudgetScope::PerUpstreamGroup => BudgetKey::Group(group_id.clone()),
            RetryBudgetScope::PerBackend => match backend_id {
                Some(bid) => BudgetKey::Backend(group_id.clone(), bid.clone()),
                None => BudgetKey::Group(group_id.clone()),
            },
        };

        let bucket_arc = {
            let mut map = self
                .buckets
                .lock()
                .map_err(|_| ResilienceError::InternalFailure {
                    reason: Arc::from("retry budget map lock poisoned"),
                })?;
            Arc::clone(map.entry(key).or_insert_with(|| {
                Arc::new(Mutex::new(TokenBucket {
                    tokens_millis: u64::from(self.cfg.max_tokens.get()).saturating_mul(1_000),
                    last_refill: now,
                }))
            }))
        };

        let mut bucket = bucket_arc
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("retry budget bucket lock poisoned"),
            })?;

        let max_millis = u64::from(self.cfg.max_tokens.get()).saturating_mul(1_000);
        if self.cfg.refill_per_second > 0 && now > bucket.last_refill {
            let elapsed_ms = u64::try_from(now.saturating_sub(bucket.last_refill).as_millis())
                .unwrap_or(u64::MAX);
            let added = elapsed_ms.saturating_mul(u64::from(self.cfg.refill_per_second));
            bucket.tokens_millis = bucket.tokens_millis.saturating_add(added).min(max_millis);
            bucket.last_refill = now;
        } else if now > bucket.last_refill {
            bucket.last_refill = now;
        }

        if bucket.tokens_millis >= 1_000 {
            bucket.tokens_millis -= 1_000;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

/// Explicit retry/failover policy rules (`SPEC.md` §8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total upstream attempts permitted (`1` = no retries).
    pub max_attempts: NonZeroU32,
    /// Allow retries on pre-commit upstream connect failures.
    pub retry_on_connect_failed: bool,
    /// Allow retries on pre-commit upstream timeout failures.
    pub retry_on_timeout: bool,
    /// Allow retries on pre-commit upstream protocol failures (prior to response commit).
    pub retry_on_protocol_failure: bool,
    /// Opt-in retryable HTTP statuses (empty by default; never blanket 5xx).
    pub retryable_statuses: BTreeSet<u16>,
    /// HTTP methods safe to retry under this policy (defaults to GET, HEAD, OPTIONS, PUT, DELETE).
    pub idempotent_methods: BTreeSet<HttpMethod>,
    /// Require empty or explicitly replayable request body before allowing retry.
    pub require_replayable_body: bool,
    /// Exclude already-attempted `BackendId`s when selecting failover backend.
    pub exclude_attempted_backends: bool,
    /// Initial backoff delay before attempt 2 (doubles exponentially up to `max_backoff`).
    pub initial_backoff: Duration,
    /// Maximum bounded backoff delay before adding bounded jitter.
    pub max_backoff: Duration,
    /// Maximum additive jitter bounded on top of backoff.
    pub max_jitter: Duration,
    /// Boundary timeout policy.
    pub timeouts: TimeoutPolicy,
}

impl RetryPolicy {
    /// Validates timeout bounds and backoff configuration.
    pub fn validate(&self) -> Result<(), ResilienceError> {
        self.timeouts.validate()?;
        if self.initial_backoff > self.max_backoff {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("initial_backoff must not exceed max_backoff"),
            });
        }
        Ok(())
    }

    /// Computes bounded exponential backoff + jitter for a retry (where `retry_number` starts at `1`).
    #[must_use]
    pub fn compute_delay(&self, retry_number: u32, jitter: &dyn JitterSource) -> Duration {
        if self.initial_backoff.is_zero() && self.max_jitter.is_zero() {
            return Duration::ZERO;
        }
        let shift = retry_number.saturating_sub(1).min(16);
        let factor = 1_u32.checked_shl(shift).unwrap_or(u32::MAX);
        let base_ns = u64::try_from(self.initial_backoff.as_nanos())
            .unwrap_or(u64::MAX)
            .saturating_mul(u64::from(factor));
        let cap_ns = u64::try_from(self.max_backoff.as_nanos()).unwrap_or(u64::MAX);
        let clamped_base = Duration::from_nanos(base_ns.min(cap_ns));
        let jit = jitter.next_jitter(self.max_jitter);
        clamped_base.saturating_add(jit)
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        let mut idempotent_methods = BTreeSet::new();
        idempotent_methods.insert(HttpMethod::GET);
        idempotent_methods.insert(HttpMethod::HEAD);
        idempotent_methods.insert(HttpMethod::OPTIONS);
        idempotent_methods.insert(HttpMethod::PUT);
        idempotent_methods.insert(HttpMethod::DELETE);
        Self {
            max_attempts: NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN),
            retry_on_connect_failed: true,
            retry_on_timeout: false,
            retry_on_protocol_failure: false,
            retryable_statuses: BTreeSet::new(),
            idempotent_methods,
            require_replayable_body: true,
            exclude_attempted_backends: true,
            initial_backoff: Duration::ZERO,
            max_backoff: Duration::from_millis(250),
            max_jitter: Duration::ZERO,
            timeouts: TimeoutPolicy::default(),
        }
    }
}

/// Failure cause evaluated by the retry/failover decision engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RetryFailureKind {
    /// Upstream connect failure before sending request bytes.
    ConnectFailed,
    /// Upstream timeout.
    UpstreamTimeout,
    /// Upstream protocol/I-O error.
    UpstreamProtocolFailure,
    /// Explicit HTTP response status code (only retryable if pre-commit and opt-in listed).
    ResponseStatus(u16),
    /// Downstream client disconnected or cancelled request (never retryable).
    DownstreamCancelled,
}

impl From<UpstreamAttemptFailure> for RetryFailureKind {
    fn from(value: UpstreamAttemptFailure) -> Self {
        match value {
            UpstreamAttemptFailure::ConnectFailed => Self::ConnectFailed,
            UpstreamAttemptFailure::Timeout => Self::UpstreamTimeout,
            UpstreamAttemptFailure::ProtocolFailed => Self::UpstreamProtocolFailure,
            UpstreamAttemptFailure::DownstreamDisconnected => Self::DownstreamCancelled,
        }
    }
}

/// Reason a retry/failover attempt was denied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoRetryReason {
    /// Failure classification is not configured as retryable.
    NonRetryableFailure,
    /// Request HTTP method is not idempotent under the active retry policy.
    NonIdempotentMethod,
    /// Request body is non-empty and not replay-safe.
    BodyNotReplayable,
    /// Downstream response headers/bytes were already committed.
    ResponseAlreadyCommitted,
    /// Downstream client disconnected or cancelled.
    DownstreamCancelled,
    /// `max_attempts` has been reached.
    MaxAttemptsReached,
    /// Overall request deadline elapsed or remaining budget cannot cover backoff.
    DeadlineExhausted,
    /// Retry budget for the configured scope is exhausted.
    RetryBudgetExhausted,
    /// No eligible backends remain (e.g. after excluding attempted/unhealthy/open-circuit backends).
    NoRemainingEligibleBackends,
}

/// Result of evaluating a retry/failover decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryDecision {
    /// Approve another attempt with bounded backoff delay and remaining deadline budget.
    Approve {
        /// Next 1-based attempt number (`>= 2`).
        next_attempt: u32,
        /// Bounded delay before executing next attempt.
        delay: Duration,
        /// Remaining time left inside `overall_deadline` after `delay`.
        remaining_deadline: Duration,
    },
    /// Deny further attempts with explicit reason.
    Deny {
        /// Structured denial reason.
        reason: NoRetryReason,
    },
}

/// Input snapshot describing the request state at a retry decision point.
#[derive(Debug, Clone)]
pub struct RetryEvaluationInput<'a> {
    /// Request description (method, body framing state).
    pub request: &'a RequestDescription,
    /// Whether downstream has replay capability for non-empty request bodies (`false` in WP-006).
    pub body_is_replayable: bool,
    /// Whether downstream response headers/bytes have already been written/committed.
    pub response_committed: bool,
    /// Number of upstream attempts completed so far (`>= 1`).
    pub attempts_made: u32,
    /// Request admission timestamp from the policy [`ResilienceClock`].
    pub request_started_at: Duration,
    /// Failure kind on the attempt that just finished.
    pub failure: RetryFailureKind,
    /// Logical upstream group identifier.
    pub group_id: &'a UpstreamGroupId,
    /// Last attempted backend identifier (used for per-backend budget scope).
    pub last_backend_id: Option<&'a BackendId>,
}

/// Stateless evaluator enforcing safety rules, deadlines, attempts, and budgets.
pub struct RetryDecisionEngine {
    policy: RetryPolicy,
    budget: Arc<RetryBudget>,
    clock: Arc<dyn ResilienceClock>,
    jitter: Arc<dyn JitterSource>,
}

impl std::fmt::Debug for RetryDecisionEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RetryDecisionEngine")
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

impl RetryDecisionEngine {
    /// Validates `policy` and builds a decision engine.
    pub fn try_new(
        policy: RetryPolicy,
        budget: Arc<RetryBudget>,
        clock: Arc<dyn ResilienceClock>,
        jitter: Arc<dyn JitterSource>,
    ) -> Result<Self, ResilienceError> {
        policy.validate()?;
        Ok(Self {
            policy,
            budget,
            clock,
            jitter,
        })
    }

    /// Evaluates whether a retry/failover attempt is permitted under all safety, deadline,
    /// attempt, and retry-budget constraints.
    pub fn evaluate(&self, input: &RetryEvaluationInput<'_>) -> Result<RetryDecision, ResilienceError> {
        if input.failure == RetryFailureKind::DownstreamCancelled {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::DownstreamCancelled,
            });
        }
        if input.response_committed {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::ResponseAlreadyCommitted,
            });
        }
        if !self.is_failure_retryable(input.failure) {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::NonRetryableFailure,
            });
        }
        if !self.policy.idempotent_methods.contains(input.request.method()) {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::NonIdempotentMethod,
            });
        }
        if self.policy.require_replayable_body
            && input.request.body_state() != BodyStreamState::Empty
            && !input.body_is_replayable
        {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::BodyNotReplayable,
            });
        }
        if input.attempts_made >= self.policy.max_attempts.get() {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::MaxAttemptsReached,
            });
        }

        let now = self.clock.now();
        let deadline_at = input
            .request_started_at
            .saturating_add(self.policy.timeouts.overall_deadline);
        let remaining_now = deadline_at.saturating_sub(now);
        if remaining_now.is_zero() {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::DeadlineExhausted,
            });
        }

        let delay = self
            .policy
            .compute_delay(input.attempts_made, self.jitter.as_ref());
        let remaining_after_delay = remaining_now.saturating_sub(delay);
        if delay >= remaining_now || remaining_after_delay.is_zero() {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::DeadlineExhausted,
            });
        }

        if !self
            .budget
            .try_acquire(input.group_id, input.last_backend_id)?
        {
            return Ok(RetryDecision::Deny {
                reason: NoRetryReason::RetryBudgetExhausted,
            });
        }

        Ok(RetryDecision::Approve {
            next_attempt: input.attempts_made.saturating_add(1),
            delay,
            remaining_deadline: remaining_after_delay,
        })
    }

    /// Returns the retry policy.
    #[must_use]
    pub const fn policy(&self) -> &RetryPolicy {
        &self.policy
    }

    fn is_failure_retryable(&self, kind: RetryFailureKind) -> bool {
        match kind {
            RetryFailureKind::ConnectFailed => self.policy.retry_on_connect_failed,
            RetryFailureKind::UpstreamTimeout => self.policy.retry_on_timeout,
            RetryFailureKind::UpstreamProtocolFailure => self.policy.retry_on_protocol_failure,
            RetryFailureKind::ResponseStatus(status) => {
                self.policy.retryable_statuses.contains(&status)
            }
            RetryFailureKind::DownstreamCancelled => false,
        }
    }
}
