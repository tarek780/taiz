//! Per-request context, bounded outcomes, and safe diagnostics observer.

use std::sync::Arc;

use taiz_domain::{BackendId, RuntimeGeneration};
use taiz_observability::CorrelationContext;

use crate::pipeline::dispatch::DispatchPlan;
use crate::pipeline::error::PipelineErrorCode;
use crate::pipeline::request::RequestDescription;
use crate::runtime::RuntimeHandle;

/// Bounded terminal outcome emitted at request completion or cancellation.
///
/// Contains only status codes, error classifications, and byte counters — never
/// internal addresses, headers, credentials, or body bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestOutcome {
    /// Upstream proxy flow completed and relayed a response.
    Completed {
        /// Final downstream HTTP status code.
        status: u16,
        /// Request body payload bytes forwarded.
        request_body_bytes: u64,
        /// Response body payload bytes forwarded.
        response_body_bytes: u64,
    },
    /// Request terminated locally with an early product response before upstream fetch.
    EarlyResponse {
        /// Downstream HTTP status code returned.
        status: u16,
    },
    /// Request failed with a typed pipeline error.
    Failed {
        /// Stable machine-readable error code.
        code: PipelineErrorCode,
        /// HTTP status code written to downstream, if still writable.
        status: Option<u16>,
        /// Request body payload bytes observed before failure.
        request_body_bytes: u64,
        /// Response body payload bytes observed before failure.
        response_body_bytes: u64,
    },
    /// Downstream disconnected or cancelled before completion.
    DownstreamCancelled {
        /// Request body payload bytes observed before cancellation.
        request_body_bytes: u64,
        /// Response body payload bytes observed before cancellation.
        response_body_bytes: u64,
    },
}

/// Optional bounded observer notified at most once when a request finishes or cancels.
pub trait PipelineObserver: Send + Sync {
    /// Records the request's immutable runtime generation and terminal outcome.
    fn on_request_complete(&self, generation: RuntimeGeneration, outcome: &RequestOutcome);
}

/// Isolated per-request state created at admission and dropped at request end.
///
/// Holds exactly one immutable [`RuntimeHandle`] for the full request lifetime.
pub struct RequestContext {
    runtime_handle: RuntimeHandle,
    correlation: CorrelationContext,
    request: Option<RequestDescription>,
    plan: Option<DispatchPlan>,
    attempted_backends: Vec<BackendId>,
    attempt_status_reported: bool,
    request_body_bytes: u64,
    response_body_bytes: u64,
    upstream_status: Option<u16>,
    recorded_error: Option<PipelineErrorCode>,
    terminal_outcome: Option<RequestOutcome>,
    observer: Option<Arc<dyn PipelineObserver>>,
}

impl RequestContext {
    /// Creates an isolated per-request context bound to `runtime_handle`.
    #[must_use]
    pub fn new(runtime_handle: RuntimeHandle, observer: Option<Arc<dyn PipelineObserver>>) -> Self {
        let correlation = CorrelationContext::for_request(runtime_handle.generation());
        Self {
            runtime_handle,
            correlation,
            request: None,
            plan: None,
            attempted_backends: Vec::new(),
            attempt_status_reported: false,
            request_body_bytes: 0,
            response_body_bytes: 0,
            upstream_status: None,
            recorded_error: None,
            terminal_outcome: None,
            observer,
        }
    }

    /// Returns the correlation context (`RequestId`, `TraceId`, `SpanId`, `RuntimeGeneration`).
    #[must_use]
    pub const fn correlation(&self) -> &CorrelationContext {
        &self.correlation
    }

    /// Replaces the correlation context (for example after attaching matched route/backend IDs).
    pub fn set_correlation(&mut self, correlation: CorrelationContext) {
        self.correlation = correlation;
    }

    /// Returns the immutable runtime handle captured at request admission.
    #[must_use]
    pub const fn runtime_handle(&self) -> &RuntimeHandle {
        &self.runtime_handle
    }

    /// Returns the runtime generation bound to this request.
    #[must_use]
    pub fn generation(&self) -> RuntimeGeneration {
        self.runtime_handle.generation()
    }

    /// Stores the validated request description created at admission.
    pub fn set_request(&mut self, request: RequestDescription) {
        self.request = Some(request);
    }

    /// Returns the request description if already captured.
    #[must_use]
    pub const fn request(&self) -> Option<&RequestDescription> {
        self.request.as_ref()
    }

    /// Stores the dispatch plan produced for this request and records its backend ID if present.
    pub fn set_plan(&mut self, plan: DispatchPlan) {
        if let Some(backend_id) = plan.backend_id()
            && !self.attempted_backends.contains(backend_id)
        {
            self.attempted_backends.push(backend_id.clone());
        }
        self.plan = Some(plan);
        self.attempt_status_reported = false;
    }

    /// Replaces the active dispatch plan before a retry/failover attempt, clearing
    /// prior transient attempt error state while preserving [`Self::attempted_backends`].
    pub fn reset_for_retry(&mut self, next_plan: DispatchPlan) {
        self.recorded_error = None;
        self.upstream_status = None;
        self.set_plan(next_plan);
    }

    /// Returns all upstream backend identifiers attempted so far for this request.
    #[must_use]
    pub fn attempted_backends(&self) -> &[BackendId] {
        &self.attempted_backends
    }

    /// Marks that an upstream response status outcome was already reported for the current attempt.
    pub fn mark_attempt_status_reported(&mut self) {
        self.attempt_status_reported = true;
    }

    /// Returns `true` if response status was already reported for the current attempt.
    #[must_use]
    pub const fn attempt_status_reported(&self) -> bool {
        self.attempt_status_reported
    }

    /// Returns the dispatch plan if already resolved.
    #[must_use]
    pub const fn plan(&self) -> Option<&DispatchPlan> {
        self.plan.as_ref()
    }

    /// Accumulates streamed request body payload bytes.
    pub fn record_request_body_bytes(&mut self, bytes: u64) {
        self.request_body_bytes = self.request_body_bytes.saturating_add(bytes);
    }

    /// Accumulates streamed response body payload bytes.
    pub fn record_response_body_bytes(&mut self, bytes: u64) {
        self.response_body_bytes = self.response_body_bytes.saturating_add(bytes);
    }

    /// Returns the count of streamed request body bytes observed so far.
    #[must_use]
    pub const fn request_body_bytes(&self) -> u64 {
        self.request_body_bytes
    }

    /// Returns the count of streamed response body bytes observed so far.
    #[must_use]
    pub const fn response_body_bytes(&self) -> u64 {
        self.response_body_bytes
    }

    /// Records the upstream HTTP status code observed from upstream response headers.
    pub fn record_upstream_status(&mut self, status: u16) {
        self.upstream_status = Some(status);
    }

    /// Returns the recorded upstream HTTP status code, if any.
    #[must_use]
    pub const fn upstream_status(&self) -> Option<u16> {
        self.upstream_status
    }

    /// Records the first pipeline error classification observed during execution.
    pub fn record_error(&mut self, code: PipelineErrorCode) {
        if self.recorded_error.is_none() {
            self.recorded_error = Some(code);
        }
    }

    /// Returns the recorded pipeline error code, if any.
    #[must_use]
    pub const fn recorded_error(&self) -> Option<PipelineErrorCode> {
        self.recorded_error
    }

    /// Finalizes the request outcome and notifies the optional observer at most once.
    pub fn finalize(&mut self, outcome: RequestOutcome) {
        if self.terminal_outcome.is_some() {
            return;
        }
        self.terminal_outcome = Some(outcome);
        if let Some(observer) = self.observer.as_ref() {
            observer.on_request_complete(self.runtime_handle.generation(), &outcome);
        }
    }

    /// Returns the finalized outcome if [`Self::finalize`] has been called.
    #[must_use]
    pub const fn terminal_outcome(&self) -> Option<RequestOutcome> {
        self.terminal_outcome
    }
}

impl Drop for RequestContext {
    fn drop(&mut self) {
        if self.terminal_outcome.is_none() {
            let fallback = match self.recorded_error {
                Some(PipelineErrorCode::DownstreamDisconnected) | None => {
                    RequestOutcome::DownstreamCancelled {
                        request_body_bytes: self.request_body_bytes,
                        response_body_bytes: self.response_body_bytes,
                    }
                }
                Some(code) => RequestOutcome::Failed {
                    code,
                    status: code.client_http_status(),
                    request_body_bytes: self.request_body_bytes,
                    response_body_bytes: self.response_body_bytes,
                },
            };
            self.terminal_outcome = Some(fallback);
            if let Some(observer) = self.observer.as_ref() {
                observer.on_request_complete(self.runtime_handle.generation(), &fallback);
            }
        }
    }
}
