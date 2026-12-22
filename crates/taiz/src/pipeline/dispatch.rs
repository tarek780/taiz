//! Product-owned upstream dispatch seam (`http-pipeline-v1`, `ADR-005`).

use std::time::Duration;

use taiz_domain::{BackendId, RouteId, UpstreamEndpoint, UpstreamGroupId};

use crate::pipeline::error::PipelineError;
use crate::pipeline::request::RequestDescription;
use crate::runtime::RuntimeHandle;

/// Engine-neutral failure classification reported for one upstream proxy attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpstreamAttemptFailure {
    /// Connecting to the selected upstream peer failed before sending request bytes.
    ConnectFailed,
    /// Upstream attempt timed out before completion.
    Timeout,
    /// Upstream protocol or I/O failed before/during response relay.
    ProtocolFailed,
    /// Downstream client disconnected or cancelled the request.
    DownstreamDisconnected,
}

/// Engine-neutral outcome observed for one upstream attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpstreamAttemptOutcome {
    /// Upstream returned response headers with the given HTTP status code.
    ResponseHeaders {
        /// Upstream HTTP response status code.
        status: u16,
    },
    /// Upstream attempt failed prior to or during completion.
    Failed {
        /// Failure category observed for the attempt.
        failure: UpstreamAttemptFailure,
        /// Whether downstream response headers/bytes were already committed.
        response_committed: bool,
    },
}

/// Product-owned upstream plan produced by [`RequestDispatcher`] for a single request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchPlan {
    endpoint: UpstreamEndpoint,
    preserve_host: bool,
    route_id: Option<RouteId>,
    upstream_group_id: Option<UpstreamGroupId>,
    backend_id: Option<BackendId>,
    connect_timeout: Option<Duration>,
    per_try_timeout: Option<Duration>,
    retry_delay: Option<Duration>,
    attempt: u32,
    request_started_at: Option<Duration>,
    breaker_epoch: Option<u64>,
    half_open_trial: bool,
}

impl DispatchPlan {
    /// Creates an upstream plan targeting `endpoint`.
    #[must_use]
    pub const fn new(endpoint: UpstreamEndpoint) -> Self {
        Self {
            endpoint,
            preserve_host: true,
            route_id: None,
            upstream_group_id: None,
            backend_id: None,
            connect_timeout: None,
            per_try_timeout: None,
            retry_delay: None,
            attempt: 1,
            request_started_at: None,
            breaker_epoch: None,
            half_open_trial: false,
        }
    }

    /// Configures whether the downstream `Host` header should be preserved when forwarding.
    #[must_use]
    pub const fn with_preserve_host(mut self, preserve: bool) -> Self {
        self.preserve_host = preserve;
        self
    }

    /// Attaches optional domain identifiers from the planner (for WP-007+ diagnostics).
    #[must_use]
    pub fn with_domain_ids(
        mut self,
        route_id: Option<RouteId>,
        upstream_group_id: Option<UpstreamGroupId>,
        backend_id: Option<BackendId>,
    ) -> Self {
        self.route_id = route_id;
        self.upstream_group_id = upstream_group_id;
        self.backend_id = backend_id;
        self
    }

    /// Attaches optional per-attempt timeouts and retry backoff delay (`ADR-008`).
    #[must_use]
    pub const fn with_resilience_timing(
        mut self,
        connect_timeout: Option<Duration>,
        per_try_timeout: Option<Duration>,
        retry_delay: Option<Duration>,
    ) -> Self {
        self.connect_timeout = connect_timeout;
        self.per_try_timeout = per_try_timeout;
        self.retry_delay = retry_delay;
        self
    }

    /// Attaches optional attempt tracking, deadline anchor, and breaker epoch metadata (`ADR-008`).
    #[must_use]
    pub const fn with_attempt_metadata(
        mut self,
        attempt: u32,
        request_started_at: Option<Duration>,
        breaker_epoch: Option<u64>,
        half_open_trial: bool,
    ) -> Self {
        self.attempt = attempt;
        self.request_started_at = request_started_at;
        self.breaker_epoch = breaker_epoch;
        self.half_open_trial = half_open_trial;
        self
    }

    /// Returns the planned upstream destination endpoint.
    #[must_use]
    pub const fn endpoint(&self) -> &UpstreamEndpoint {
        &self.endpoint
    }

    /// Returns `true` if the downstream `Host` header is preserved upstream.
    #[must_use]
    pub const fn preserve_host(&self) -> bool {
        self.preserve_host
    }

    /// Returns the optional matched route identifier.
    #[must_use]
    pub const fn route_id(&self) -> Option<&RouteId> {
        self.route_id.as_ref()
    }

    /// Returns the optional selected upstream group identifier.
    #[must_use]
    pub const fn upstream_group_id(&self) -> Option<&UpstreamGroupId> {
        self.upstream_group_id.as_ref()
    }

    /// Returns the optional selected backend identifier.
    #[must_use]
    pub const fn backend_id(&self) -> Option<&BackendId> {
        self.backend_id.as_ref()
    }

    /// Returns the optional connect timeout for this upstream attempt.
    #[must_use]
    pub const fn connect_timeout(&self) -> Option<Duration> {
        self.connect_timeout
    }

    /// Returns the optional per-try read/write timeout for this upstream attempt.
    #[must_use]
    pub const fn per_try_timeout(&self) -> Option<Duration> {
        self.per_try_timeout
    }

    /// Returns the optional bounded backoff delay to wait before starting a retry attempt.
    #[must_use]
    pub const fn retry_delay(&self) -> Option<Duration> {
        self.retry_delay
    }

    /// Returns the 1-based attempt number for this plan.
    #[must_use]
    pub const fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Returns the request admission timestamp anchor used for overall deadline checks.
    #[must_use]
    pub const fn request_started_at(&self) -> Option<Duration> {
        self.request_started_at
    }

    /// Returns the circuit breaker epoch captured when this plan was admitted.
    #[must_use]
    pub const fn breaker_epoch(&self) -> Option<u64> {
        self.breaker_epoch
    }

    /// Returns `true` if this attempt occupies a half-open circuit-breaker trial slot.
    #[must_use]
    pub const fn is_half_open_trial(&self) -> bool {
        self.half_open_trial
    }
}

/// Engine-neutral dispatch seam bridging request admission (`WP-006`) to routing/LB/resilience (`WP-007+`).
pub trait RequestDispatcher: Send + Sync {
    /// Produces a [`DispatchPlan`] using only the admitted [`RequestDescription`] and
    /// the request's captured [`RuntimeHandle`].
    fn plan(
        &self,
        request: &RequestDescription,
        runtime: &RuntimeHandle,
    ) -> Result<DispatchPlan, PipelineError>;

    /// Notifies the dispatcher of an upstream attempt outcome (`ADR-008`).
    ///
    /// Default implementation is a no-op for stateless dispatchers.
    fn on_attempt_complete(
        &self,
        _request: &RequestDescription,
        _runtime: &RuntimeHandle,
        _plan: &DispatchPlan,
        _outcome: UpstreamAttemptOutcome,
    ) {
    }

    /// Evaluates whether a failed pre-commit upstream attempt should retry/failover and,
    /// if permitted, returns the next [`DispatchPlan`] (`ADR-008`).
    ///
    /// Default implementation returns `Ok(None)` (no implicit retries).
    fn plan_retry(
        &self,
        _request: &RequestDescription,
        _runtime: &RuntimeHandle,
        _previous_plan: &DispatchPlan,
        _failure: UpstreamAttemptFailure,
        _response_committed: bool,
        _attempted_backends: &[BackendId],
    ) -> Result<Option<DispatchPlan>, PipelineError> {
        Ok(None)
    }
}
