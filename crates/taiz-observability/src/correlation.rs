//! Structured correlation identifiers and span propagation context (`WP-009-O`).
//!
//! Reuses existing domain identifiers (`RouteId`, `UpstreamGroupId`, `BackendId`,
//! `RuntimeGeneration`) from `taiz-domain` without duplication.

use std::fmt;
use std::num::{NonZeroU64, NonZeroU128};
use std::sync::atomic::{AtomicU64, Ordering};

use taiz_domain::{BackendId, RouteId, RuntimeGeneration, UpstreamGroupId};
use tracing::{Span, info_span};

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);
static SPAN_SEQ: AtomicU64 = AtomicU64::new(1);

/// Unique per-request correlation identifier generated on admission.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(NonZeroU64);

impl RequestId {
    /// Generates the next monotonic non-zero [`RequestId`].
    #[must_use]
    pub fn next() -> Self {
        loop {
            let val = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
            if let Some(nz) = NonZeroU64::new(val) {
                return Self(nz);
            }
        }
    }

    /// Creates a [`RequestId`] from an explicit non-zero value (useful in tests).
    #[must_use]
    pub const fn from_non_zero(val: NonZeroU64) -> Self {
        Self(val)
    }

    /// Returns the raw numeric identifier.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Debug for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "req-{:016x}", self.0.get())
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "req-{:016x}", self.0.get())
    }
}

/// W3C-compatible 128-bit trace identifier.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TraceId(NonZeroU128);

impl TraceId {
    /// Generates a monotonic non-zero 128-bit trace identifier anchored cleanly per process.
    #[must_use]
    pub fn generate() -> Self {
        let hi = u128::from(RequestId::next().get());
        let lo = u128::from(
            SPAN_SEQ
                .fetch_add(1, Ordering::Relaxed)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15),
        );
        let combined = (hi << 64) | (lo | 1);
        match NonZeroU128::new(combined) {
            Some(nz) => Self(nz),
            None => Self(NonZeroU128::MIN),
        }
    }

    /// Creates a [`TraceId`] from an explicit non-zero 128-bit value.
    #[must_use]
    pub const fn from_non_zero(val: NonZeroU128) -> Self {
        Self(val)
    }

    /// Returns the 128-bit numeric value.
    #[must_use]
    pub const fn get(self) -> u128 {
        self.0.get()
    }
}

impl fmt::Debug for TraceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0.get())
    }
}

impl fmt::Display for TraceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0.get())
    }
}

/// 64-bit W3C-compatible span identifier.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpanId(NonZeroU64);

impl SpanId {
    /// Generates the next monotonic non-zero [`SpanId`].
    #[must_use]
    pub fn next() -> Self {
        loop {
            let val = SPAN_SEQ.fetch_add(1, Ordering::Relaxed);
            if let Some(nz) = NonZeroU64::new(val) {
                return Self(nz);
            }
        }
    }

    /// Creates a [`SpanId`] from an explicit non-zero 64-bit value.
    #[must_use]
    pub const fn from_non_zero(val: NonZeroU64) -> Self {
        Self(val)
    }

    /// Returns the 64-bit numeric value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Debug for SpanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0.get())
    }
}

impl fmt::Display for SpanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0.get())
    }
}

/// Bounded subsystem / operation classification for spans and errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OperationScope {
    /// HTTP/1.1 request pipeline admission and relay.
    HttpPipeline,
    /// Deterministic route matching and upstream resolution.
    Routing,
    /// Load-balancing backend selection and reservation lease lifecycle.
    LoadBalancing,
    /// Circuit breaker, bulkhead, load shedding, retry, fallback, or outlier checks.
    Resilience,
    /// Independent background active health probe execution.
    HealthProbe,
    /// Runtime generation snapshot validation, publication, and reload.
    RuntimeReload,
    /// Pingora engine lifecycle and transport boundary.
    PingoraAdapter,
}

impl OperationScope {
    /// Returns a stable snake_case operation/subsystem identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HttpPipeline => "http_pipeline",
            Self::Routing => "routing",
            Self::LoadBalancing => "load_balancing",
            Self::Resilience => "resilience",
            Self::HealthProbe => "health_probe",
            Self::RuntimeReload => "runtime_reload",
            Self::PingoraAdapter => "pingora_adapter",
        }
    }
}

impl fmt::Display for OperationScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Engine-neutral correlation metadata propagated across HTTP requests and background tasks.
///
/// Background operations (health probes, runtime publication) populate [`Self::for_background`]
/// with `request_id: None`, never fabricating an HTTP request ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrelationContext {
    request_id: Option<RequestId>,
    trace_id: TraceId,
    span_id: SpanId,
    parent_span_id: Option<SpanId>,
    generation: Option<RuntimeGeneration>,
    route_id: Option<RouteId>,
    upstream_group_id: Option<UpstreamGroupId>,
    backend_id: Option<BackendId>,
    operation: OperationScope,
}

impl CorrelationContext {
    /// Initializes root correlation context for an admitted HTTP request.
    #[must_use]
    pub fn for_request(generation: RuntimeGeneration) -> Self {
        Self {
            request_id: Some(RequestId::next()),
            trace_id: TraceId::generate(),
            span_id: SpanId::next(),
            parent_span_id: None,
            generation: Some(generation),
            route_id: None,
            upstream_group_id: None,
            backend_id: None,
            operation: OperationScope::HttpPipeline,
        }
    }

    /// Initializes independent correlation context for non-request background work
    /// (such as active health probes or runtime snapshot reloads).
    #[must_use]
    pub fn for_background(
        operation: OperationScope,
        generation: Option<RuntimeGeneration>,
    ) -> Self {
        Self {
            request_id: None,
            trace_id: TraceId::generate(),
            span_id: SpanId::next(),
            parent_span_id: None,
            generation,
            route_id: None,
            upstream_group_id: None,
            backend_id: None,
            operation,
        }
    }

    /// Derives a child correlation context preserving `request_id` and `trace_id`,
    /// linking `parent_span_id` to the parent's `span_id`, and generating a new `span_id`.
    #[must_use]
    pub fn child(&self, operation: OperationScope) -> Self {
        Self {
            request_id: self.request_id,
            trace_id: self.trace_id,
            span_id: SpanId::next(),
            parent_span_id: Some(self.span_id),
            generation: self.generation,
            route_id: self.route_id.clone(),
            upstream_group_id: self.upstream_group_id.clone(),
            backend_id: self.backend_id.clone(),
            operation,
        }
    }

    /// Attaches matched [`RouteId`] to this context.
    #[must_use]
    pub fn with_route(mut self, route_id: RouteId) -> Self {
        self.route_id = Some(route_id);
        self
    }

    /// Attaches resolved [`UpstreamGroupId`] to this context.
    #[must_use]
    pub fn with_upstream_group(mut self, group_id: UpstreamGroupId) -> Self {
        self.upstream_group_id = Some(group_id);
        self
    }

    /// Attaches selected [`BackendId`] to this context.
    #[must_use]
    pub fn with_backend(mut self, backend_id: BackendId) -> Self {
        self.backend_id = Some(backend_id);
        self
    }

    /// Attaches or updates [`RuntimeGeneration`] on this context.
    #[must_use]
    pub const fn with_generation(mut self, generation: RuntimeGeneration) -> Self {
        self.generation = Some(generation);
        self
    }

    /// Returns the optional HTTP [`RequestId`] (`None` for background operations).
    #[must_use]
    pub const fn request_id(&self) -> Option<RequestId> {
        self.request_id
    }

    /// Returns the active [`TraceId`].
    #[must_use]
    pub const fn trace_id(&self) -> TraceId {
        self.trace_id
    }

    /// Returns the current [`SpanId`].
    #[must_use]
    pub const fn span_id(&self) -> SpanId {
        self.span_id
    }

    /// Returns the parent [`SpanId`], if derived from a parent context.
    #[must_use]
    pub const fn parent_span_id(&self) -> Option<SpanId> {
        self.parent_span_id
    }

    /// Returns the pinned [`RuntimeGeneration`], if applicable.
    #[must_use]
    pub const fn generation(&self) -> Option<RuntimeGeneration> {
        self.generation
    }

    /// Returns the matched [`RouteId`], if resolved.
    #[must_use]
    pub const fn route_id(&self) -> Option<&RouteId> {
        self.route_id.as_ref()
    }

    /// Returns the resolved [`UpstreamGroupId`], if available.
    #[must_use]
    pub const fn upstream_group_id(&self) -> Option<&UpstreamGroupId> {
        self.upstream_group_id.as_ref()
    }

    /// Returns the selected [`BackendId`], if available.
    #[must_use]
    pub const fn backend_id(&self) -> Option<&BackendId> {
        self.backend_id.as_ref()
    }

    /// Returns the active [`OperationScope`].
    #[must_use]
    pub const fn operation(&self) -> OperationScope {
        self.operation
    }

    /// Creates a structured `tracing::Span` inheriting the ambient parent span and
    /// attaching safe bounded correlation fields (never headers, tokens, or raw URLs).
    #[must_use]
    pub fn enter_span(&self, target_operation: &'static str) -> Span {
        let req_id_hex = self.request_id.map(RequestId::get).unwrap_or(0);
        let gen_val = self.generation.map(RuntimeGeneration::value);
        let parent_span = self.parent_span_id.map(SpanId::get).unwrap_or(0);
        let trace_hi = (self.trace_id.get() >> 64) as u64;
        let route = self.route_id.as_ref().map(RouteId::as_str);
        let group = self.upstream_group_id.as_ref().map(UpstreamGroupId::as_str);
        let backend = self.backend_id.as_ref().map(BackendId::as_str);

        info_span!(
            "taiz.op",
            op = target_operation,
            subsystem = self.operation.as_str(),
            trace_hi = %format_args!("{trace_hi:016x}"),
            span_id = %self.span_id,
            parent_span_id = parent_span,
            request_id = req_id_hex,
            generation = ?gen_val,
            route_id = ?route,
            upstream_group_id = ?group,
            backend_id = ?backend,
        )
    }
}

/// Sanitizes diagnostic strings by stripping control chars and truncating cleanly,
/// refusing to retain potential credential/secret markers (`Bearer`, `token=`, etc.).
#[must_use]
pub fn sanitize_diagnostic_label(raw: &str, max_bytes: usize) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("bearer ")
        || lower.contains("authorization")
        || lower.contains("cookie")
        || lower.contains("password")
        || lower.contains("secret")
        || lower.contains("token=")
    {
        return "[REDACTED]".to_string();
    }
    let mut out = String::with_capacity(raw.len().min(max_bytes));
    for ch in raw.chars() {
        if out.len() + ch.len_utf8() > max_bytes {
            break;
        }
        if ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}
