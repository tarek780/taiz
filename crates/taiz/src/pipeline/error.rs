//! Typed, engine-neutral HTTP pipeline errors (`http-pipeline-v1`).

use std::fmt;
use std::sync::Arc;

use taiz_observability::{ErrorCategory, ErrorKindClass, SharedErrorSource, TaizErrorMetadata};

/// Stable machine-readable error codes for HTTP pipeline failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PipelineErrorCode {
    /// Incoming HTTP request failed syntax/framing validation.
    MalformedRequest,
    /// Incoming HTTP request method, target, or version is unsupported.
    UnsupportedRequest,
    /// Dispatcher could not produce an upstream plan for the request.
    NoDispatchPlan,
    /// Planned upstream scheme or host form is unsupported by the active adapter.
    UnsupportedUpstream,
    /// Upstream connection attempt failed.
    UpstreamConnectFailed,
    /// Upstream protocol or body stream failed mid-flight.
    UpstreamProtocolFailed,
    /// Downstream client disconnected or cancelled the request.
    DownstreamDisconnected,
    /// Internal adapter failure outside upstream/downstream error buckets.
    InternalAdapterFailure,
}

impl PipelineErrorCode {
    /// Returns the stable machine-readable code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MalformedRequest => "PIPELINE_MALFORMED_REQUEST",
            Self::UnsupportedRequest => "PIPELINE_UNSUPPORTED_REQUEST",
            Self::NoDispatchPlan => "PIPELINE_NO_DISPATCH_PLAN",
            Self::UnsupportedUpstream => "PIPELINE_UNSUPPORTED_UPSTREAM",
            Self::UpstreamConnectFailed => "PIPELINE_UPSTREAM_CONNECT_FAILED",
            Self::UpstreamProtocolFailed => "PIPELINE_UPSTREAM_PROTOCOL_FAILED",
            Self::DownstreamDisconnected => "PIPELINE_DOWNSTREAM_DISCONNECTED",
            Self::InternalAdapterFailure => "PIPELINE_INTERNAL_ADAPTER_FAILURE",
        }
    }

    /// Returns the safe client HTTP status code corresponding to this error,
    /// or `None` when the downstream connection is already closed.
    #[must_use]
    pub const fn client_http_status(self) -> Option<u16> {
        match self {
            Self::MalformedRequest | Self::UnsupportedRequest => Some(400),
            Self::NoDispatchPlan
            | Self::UnsupportedUpstream
            | Self::UpstreamConnectFailed
            | Self::UpstreamProtocolFailed => Some(502),
            Self::DownstreamDisconnected => None,
            Self::InternalAdapterFailure => Some(500),
        }
    }
}

impl fmt::Display for PipelineErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Product-owned HTTP pipeline error; never exposes Pingora error types or secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineError {
    /// Incoming request is malformed.
    MalformedRequest {
        /// Bounded diagnostic reason (no raw headers/bodies/secrets).
        reason: Arc<str>,
    },
    /// Incoming request uses an unsupported scheme, target, or feature.
    UnsupportedRequest {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Dispatcher did not produce an upstream plan.
    NoDispatchPlan {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Planned upstream endpoint uses an unsupported scheme or host form.
    UnsupportedUpstream {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Upstream connection could not be established.
    UpstreamConnectFailed {
        /// Bounded diagnostic reason (never sent to downstream client).
        reason: Arc<str>,
    },
    /// Upstream connection failed while sending request or reading response.
    UpstreamProtocolFailed {
        /// Bounded diagnostic reason (never sent to downstream client).
        reason: Arc<str>,
    },
    /// Downstream connection closed or errored mid-request.
    DownstreamDisconnected {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Internal adapter error.
    InternalAdapterFailure {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
    },
    /// Internal adapter error preserving a typed causal source chain (`WP-009-O`).
    InternalAdapterFailureWithSource {
        /// Bounded diagnostic reason.
        reason: Arc<str>,
        /// Preserved underlying typed error source.
        source: SharedErrorSource,
    },
}

impl PipelineError {
    /// Returns the stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> PipelineErrorCode {
        match self {
            Self::MalformedRequest { .. } => PipelineErrorCode::MalformedRequest,
            Self::UnsupportedRequest { .. } => PipelineErrorCode::UnsupportedRequest,
            Self::NoDispatchPlan { .. } => PipelineErrorCode::NoDispatchPlan,
            Self::UnsupportedUpstream { .. } => PipelineErrorCode::UnsupportedUpstream,
            Self::UpstreamConnectFailed { .. } => PipelineErrorCode::UpstreamConnectFailed,
            Self::UpstreamProtocolFailed { .. } => PipelineErrorCode::UpstreamProtocolFailed,
            Self::DownstreamDisconnected { .. } => PipelineErrorCode::DownstreamDisconnected,
            Self::InternalAdapterFailure { .. } | Self::InternalAdapterFailureWithSource { .. } => {
                PipelineErrorCode::InternalAdapterFailure
            }
        }
    }

    /// Returns the safe HTTP status code to send to downstream if still connected.
    #[must_use]
    pub const fn client_http_status(&self) -> Option<u16> {
        self.code().client_http_status()
    }
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedRequest { reason } => write!(f, "malformed request: {reason}"),
            Self::UnsupportedRequest { reason } => write!(f, "unsupported request: {reason}"),
            Self::NoDispatchPlan { reason } => write!(f, "no dispatch plan: {reason}"),
            Self::UnsupportedUpstream { reason } => write!(f, "unsupported upstream: {reason}"),
            Self::UpstreamConnectFailed { reason } => {
                write!(f, "upstream connection failed: {reason}")
            }
            Self::UpstreamProtocolFailed { reason } => {
                write!(f, "upstream protocol failure: {reason}")
            }
            Self::DownstreamDisconnected { reason } => {
                write!(f, "downstream disconnected: {reason}")
            }
            Self::InternalAdapterFailure { reason } => {
                write!(f, "internal adapter failure: {reason}")
            }
            Self::InternalAdapterFailureWithSource { reason, source } => {
                write!(f, "internal adapter failure: {reason}: {source}")
            }
        }
    }
}

impl std::error::Error for PipelineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InternalAdapterFailureWithSource { source, .. } => Some(source.as_error()),
            _ => None,
        }
    }
}

impl TaizErrorMetadata for PipelineError {
    fn code_str(&self) -> &'static str {
        self.code().as_str()
    }

    fn subsystem(&self) -> &'static str {
        "pipeline"
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::MalformedRequest { .. } | Self::UnsupportedRequest { .. } => "admit_request",
            Self::NoDispatchPlan { .. } | Self::UnsupportedUpstream { .. } => "plan_dispatch",
            Self::UpstreamConnectFailed { .. } => "connect_upstream",
            Self::UpstreamProtocolFailed { .. } => "relay_upstream",
            Self::DownstreamDisconnected { .. } => "relay_downstream",
            Self::InternalAdapterFailure { .. } | Self::InternalAdapterFailureWithSource { .. } => {
                "adapter_dispatch"
            }
        }
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::MalformedRequest { .. } | Self::UnsupportedRequest { .. } => {
                ErrorCategory::Validation
            }
            Self::NoDispatchPlan { .. } => ErrorCategory::Routing,
            Self::UnsupportedUpstream { .. } => ErrorCategory::Configuration,
            Self::UpstreamConnectFailed { .. }
            | Self::UpstreamProtocolFailed { .. }
            | Self::DownstreamDisconnected { .. } => ErrorCategory::Transport,
            Self::InternalAdapterFailure { .. } | Self::InternalAdapterFailureWithSource { .. } => {
                ErrorCategory::Internal
            }
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self {
            Self::MalformedRequest { .. }
            | Self::UnsupportedRequest { .. }
            | Self::DownstreamDisconnected { .. } => ErrorKindClass::ClientCaused,
            Self::InternalAdapterFailure { .. } | Self::InternalAdapterFailureWithSource { .. } => {
                ErrorKindClass::ProgrammingDefect
            }
            Self::NoDispatchPlan { .. }
            | Self::UnsupportedUpstream { .. }
            | Self::UpstreamConnectFailed { .. }
            | Self::UpstreamProtocolFailed { .. } => ErrorKindClass::ExpectedOperational,
        }
    }

    fn is_retryable(&self) -> bool {
        matches!(self, Self::UpstreamConnectFailed { .. })
    }
}
