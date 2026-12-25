//! Bulkhead resource isolation and extensible request concurrency limiting (`WP-009` §4.1, §4.2).
//!
//! Tracks **in-flight request concurrency** separately from transport open connections
//! (which belong to the transport/connection pool layer), providing RAII permits that
//! release deterministically on completion or cancellation/drop without double release.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use taiz_domain::{BackendId, RouteId, UpstreamGroupId};
use taiz_observability::{
    MetricsRecorder, NoopMetricsRecorder, NoopTelemetrySink, RejectionLabel, TelemetryEvent,
    TelemetrySink, TraceId,
};

use crate::error::ResilienceError;

/// Isolation scope for bulkhead concurrency accounting.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BulkheadScope {
    /// Isolated concurrency budget per backend within an upstream group.
    Backend {
        /// Upstream group identifier.
        group_id: UpstreamGroupId,
        /// Target backend identifier.
        backend_id: BackendId,
    },
    /// Isolated concurrency budget per logical upstream group.
    UpstreamGroup(UpstreamGroupId),
    /// Isolated concurrency budget per matched route.
    Route(RouteId),
    /// Shared service-wide bulkhead scope.
    Service,
}

impl BulkheadScope {
    /// Returns a bounded lowercase label for metrics & structured error reporting.
    #[must_use]
    pub const fn scope_label(&self) -> &'static str {
        match self {
            Self::Backend { .. } => "backend",
            Self::UpstreamGroup(_) => "upstream_group",
            Self::Route(_) => "route",
            Self::Service => "service",
        }
    }
}

/// Extensible request concurrency limit policy contract.
///
/// Starts with reliable static limits ([`StaticConcurrencyLimit`]) while allowing
/// future adaptive controllers to tune effective limits from observed latency/outcomes
/// without changing bulkhead accounting or caller admission code.
pub trait ConcurrencyLimitPolicy: Send + Sync + std::fmt::Debug {
    /// Returns the current maximum concurrent in-flight requests allowed for `scope`.
    fn current_limit(&self, scope: &BulkheadScope) -> NonZeroUsize;

    /// Optional feedback notification after an admitted request finishes.
    fn on_completion(&self, _scope: &BulkheadScope, _latency: Duration, _succeeded: bool) {}
}

/// Static per-scope request concurrency limiter (`WP-009` §4.2 baseline).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticConcurrencyLimit {
    /// Default limit when no scope-specific override matches.
    pub default_limit: NonZeroUsize,
    /// Optional explicit override for specific scopes.
    pub overrides: BTreeMap<BulkheadScope, NonZeroUsize>,
}

impl StaticConcurrencyLimit {
    /// Creates a uniform static request concurrency limit across scopes.
    #[must_use]
    pub fn uniform(limit: NonZeroUsize) -> Self {
        Self {
            default_limit: limit,
            overrides: BTreeMap::new(),
        }
    }
}

impl ConcurrencyLimitPolicy for StaticConcurrencyLimit {
    fn current_limit(&self, scope: &BulkheadScope) -> NonZeroUsize {
        self.overrides
            .get(scope)
            .copied()
            .unwrap_or(self.default_limit)
    }
}

/// Configuration for [`BulkheadRegistry`].
#[derive(Debug, Clone)]
pub struct BulkheadConfig {
    /// Whether bulkhead isolation is enabled.
    pub enabled: bool,
    /// Policy supplying request concurrency limits (static or adaptive).
    pub limit_policy: Arc<dyn ConcurrencyLimitPolicy>,
}

impl BulkheadConfig {
    /// Creates an enabled bulkhead config with a uniform static limit per scope.
    #[must_use]
    pub fn with_static_limit(limit: NonZeroUsize) -> Self {
        Self {
            enabled: true,
            limit_policy: Arc::new(StaticConcurrencyLimit::uniform(limit)),
        }
    }
}

impl Default for BulkheadConfig {
    fn default() -> Self {
        Self::with_static_limit(NonZeroUsize::new(1024).unwrap_or(NonZeroUsize::MIN))
    }
}

#[derive(Debug)]
struct ScopeCounter {
    inflight: AtomicUsize,
}

impl ScopeCounter {
    fn new() -> Self {
        Self {
            inflight: AtomicUsize::new(0),
        }
    }
}

/// RAII bulkhead reservation releasing its request concurrency slot exactly once on drop
/// or explicit completion. Prevents counter leaks and double releases under cancellation.
pub struct BulkheadPermit {
    scope: BulkheadScope,
    counter: Arc<ScopeCounter>,
    limit_policy: Arc<dyn ConcurrencyLimitPolicy>,
    metrics: Arc<dyn MetricsRecorder>,
    released: AtomicBool,
}

impl std::fmt::Debug for BulkheadPermit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BulkheadPermit")
            .field("scope", &self.scope)
            .field("released", &self.released.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl BulkheadPermit {
    /// Borrows the isolated scope bound to this permit.
    #[must_use]
    pub const fn scope(&self) -> &BulkheadScope {
        &self.scope
    }

    /// Completes the admitted request with feedback to the [`ConcurrencyLimitPolicy`] and
    /// releases the concurrency slot exactly once.
    pub fn complete(self, latency: Duration, succeeded: bool) {
        self.limit_policy
            .on_completion(&self.scope, latency, succeeded);
        self.release_once();
    }

    fn release_once(&self) {
        if !self.released.swap(true, Ordering::AcqRel) {
            self.counter.inflight.fetch_sub(1, Ordering::AcqRel);
            self.metrics.add_bulkhead_inflight(-1);
        }
    }
}

impl Drop for BulkheadPermit {
    fn drop(&mut self) {
        self.release_once();
    }
}

/// Thread-safe bulkhead and concurrency limit registry partitioned by [`BulkheadScope`].
pub struct BulkheadRegistry {
    cfg: BulkheadConfig,
    counters: Mutex<BTreeMap<BulkheadScope, Arc<ScopeCounter>>>,
    metrics: Arc<dyn MetricsRecorder>,
    telemetry: Arc<dyn TelemetrySink>,
}

impl std::fmt::Debug for BulkheadRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BulkheadRegistry")
            .field("enabled", &self.cfg.enabled)
            .finish_non_exhaustive()
    }
}

impl BulkheadRegistry {
    /// Creates a [`BulkheadRegistry`] with default no-op telemetry.
    #[must_use]
    pub fn new(cfg: BulkheadConfig) -> Self {
        Self::with_observability(
            cfg,
            Arc::new(NoopMetricsRecorder),
            Arc::new(NoopTelemetrySink),
        )
    }

    /// Creates a [`BulkheadRegistry`] wired to bounded metrics and failure-isolated telemetry.
    #[must_use]
    pub fn with_observability(
        cfg: BulkheadConfig,
        metrics: Arc<dyn MetricsRecorder>,
        telemetry: Arc<dyn TelemetrySink>,
    ) -> Self {
        Self {
            cfg,
            counters: Mutex::new(BTreeMap::new()),
            metrics,
            telemetry,
        }
    }

    /// Attempts to acquire an RAII [`BulkheadPermit`] for `scope` without exceeding its limit.
    ///
    /// When `cfg.enabled == false`, returns `Ok(None)` without acquiring counters.
    pub fn try_acquire(
        &self,
        scope: BulkheadScope,
        trace_id: TraceId,
    ) -> Result<Option<BulkheadPermit>, ResilienceError> {
        if !self.cfg.enabled {
            return Ok(None);
        }

        let counter = self.get_or_create_counter(&scope)?;
        let limit = self.cfg.limit_policy.current_limit(&scope).get();

        loop {
            let current = counter.inflight.load(Ordering::Acquire);
            if current >= limit {
                self.metrics.record_rejection(RejectionLabel::BulkheadFull);
                tracing::debug!(
                    subsystem = "resilience",
                    operation = "acquire_bulkhead",
                    scope = scope.scope_label(),
                    inflight = current,
                    limit = limit,
                    "bulkhead rejected saturated request"
                );
                let _ = self.telemetry.try_emit(TelemetryEvent::AdmissionRejected {
                    request_id: None,
                    trace_id,
                    kind: RejectionLabel::BulkheadFull,
                });
                return Err(ResilienceError::BulkheadRejected {
                    scope: scope.scope_label(),
                    reason: Arc::from(format!("concurrency limit {limit} reached")),
                });
            }
            if counter
                .inflight
                .compare_exchange_weak(current, current + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                self.metrics.add_bulkhead_inflight(1);
                return Ok(Some(BulkheadPermit {
                    scope,
                    counter,
                    limit_policy: Arc::clone(&self.cfg.limit_policy),
                    metrics: Arc::clone(&self.metrics),
                    released: AtomicBool::new(false),
                }));
            }
        }
    }

    /// Returns current in-flight request count recorded for `scope`.
    pub fn inflight_for(&self, scope: &BulkheadScope) -> Result<usize, ResilienceError> {
        let map = self
            .counters
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("bulkhead counters map lock poisoned"),
            })?;
        Ok(map
            .get(scope)
            .map_or(0, |counter| counter.inflight.load(Ordering::Acquire)))
    }

    /// Returns the effective configured concurrency limit for `scope`.
    #[must_use]
    pub fn current_limit(&self, scope: &BulkheadScope) -> NonZeroUsize {
        self.cfg.limit_policy.current_limit(scope)
    }

    fn get_or_create_counter(
        &self,
        scope: &BulkheadScope,
    ) -> Result<Arc<ScopeCounter>, ResilienceError> {
        let mut map = self
            .counters
            .lock()
            .map_err(|_| ResilienceError::InternalFailure {
                reason: Arc::from("bulkhead counters map lock poisoned"),
            })?;
        Ok(Arc::clone(
            map.entry(scope.clone())
                .or_insert_with(|| Arc::new(ScopeCounter::new())),
        ))
    }
}
