//! Engine-neutral fallback contracts and policy enforcement (`WP-009` §4.5).
//!
//! Prepares clean fallback hooks for static responses, future cached responses (without
//! depending on any Cache Engine crate), or alternate upstream targets while enforcing
//! HTTP method, response-commit, validity, and security rules.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use taiz_domain::{HttpMethod, UpstreamGroupId};
use taiz_observability::{MetricsRecorder, NoopMetricsRecorder};

use crate::error::ResilienceError;

/// Class of fallback source supplying degraded-mode responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FallbackProviderKind {
    /// Deterministic static payload configured locally.
    Static,
    /// Future cache engine entry (served strictly without adding a dependency here).
    Cached,
    /// Alternate fallback upstream group routed only if eligible.
    AlternateUpstream,
}

/// Request context presented to fallback eligibility and provider lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackRequestContext {
    /// Logical upstream group whose primary backends failed or were unavailable.
    pub group_id: UpstreamGroupId,
    /// HTTP request method.
    pub method: HttpMethod,
    /// Whether downstream response headers/bytes have already been sent (`true` -> fallback forbidden).
    pub response_already_committed: bool,
    /// Whether request carried authorization/credentials that restrict shared cache fallback.
    pub has_credentials: bool,
}

/// Engine-neutral degraded response produced by a [`FallbackProvider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackResponse {
    /// Source kind that served this fallback.
    pub provider_kind: FallbackProviderKind,
    /// HTTP status code (e.g. `200`, `503`).
    pub status: u16,
    /// Bounded headers attached safely to the synthetic response.
    pub headers: BTreeMap<Arc<str>, Arc<str>>,
    /// Immutable UTF-8/byte body payload.
    pub body: Arc<[u8]>,
    /// Whether this response was marked safe for the caller security context.
    pub is_valid_for_request: bool,
}

/// Validation & eligibility rules governing when fallback responses may be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackPolicy {
    /// Enables or disables fallback execution.
    pub enabled: bool,
    /// Methods eligible for degraded fallback responses (defaults to safe `GET`/`HEAD` only).
    pub allowed_methods: BTreeSet<HttpMethod>,
    /// Allows cached fallback responses even when the client request carried credentials
    /// (`false` by default to prevent cross-tenant/credential cache leaks).
    pub allow_cached_for_authenticated_requests: bool,
    /// Allows static fallback responses for unavailable upstreams.
    pub allow_static: bool,
    /// Optional alternate upstream group configured for failover fallback.
    pub alternate_group: Option<UpstreamGroupId>,
}

impl Default for FallbackPolicy {
    fn default() -> Self {
        let mut allowed_methods = BTreeSet::new();
        allowed_methods.insert(HttpMethod::GET);
        allowed_methods.insert(HttpMethod::HEAD);
        Self {
            enabled: false,
            allowed_methods,
            allow_cached_for_authenticated_requests: false,
            allow_static: true,
            alternate_group: None,
        }
    }
}

/// Engine-neutral provider seam implemented by static configs, future Cache Engine adapters,
/// or alternate-route resolvers.
pub trait FallbackProvider: Send + Sync {
    /// Returns the category of this provider.
    fn kind(&self) -> FallbackProviderKind;

    /// Attempts to produce a valid degraded fallback response for `ctx`.
    fn try_provide(
        &self,
        ctx: &FallbackRequestContext,
    ) -> Result<Option<FallbackResponse>, ResilienceError>;
}

/// Simple deterministic static fallback provider.
#[derive(Debug, Clone)]
pub struct StaticFallbackProvider {
    status: u16,
    content_type: Arc<str>,
    body: Arc<[u8]>,
}

impl StaticFallbackProvider {
    /// Builds a static fallback provider validating HTTP status range (`200..=599`).
    pub fn try_new(
        status: u16,
        content_type: impl Into<Arc<str>>,
        body: impl Into<Arc<[u8]>>,
    ) -> Result<Self, ResilienceError> {
        if !(200..=599).contains(&status) {
            return Err(ResilienceError::InvalidConfiguration {
                reason: Arc::from("fallback HTTP status must be in 200..=599"),
            });
        }
        Ok(Self {
            status,
            content_type: content_type.into(),
            body: body.into(),
        })
    }
}

impl FallbackProvider for StaticFallbackProvider {
    fn kind(&self) -> FallbackProviderKind {
        FallbackProviderKind::Static
    }

    fn try_provide(
        &self,
        ctx: &FallbackRequestContext,
    ) -> Result<Option<FallbackResponse>, ResilienceError> {
        let mut headers = BTreeMap::new();
        headers.insert(Arc::from("content-type"), Arc::clone(&self.content_type));
        let body = if ctx.method == HttpMethod::HEAD {
            Arc::from([])
        } else {
            Arc::clone(&self.body)
        };
        Ok(Some(FallbackResponse {
            provider_kind: FallbackProviderKind::Static,
            status: self.status,
            headers,
            body,
            is_valid_for_request: true,
        }))
    }
}

/// Ordered policy-enforcing coordinator selecting the first valid [`FallbackResponse`].
pub struct FallbackRouter {
    policy: FallbackPolicy,
    providers: Vec<Arc<dyn FallbackProvider>>,
    metrics: Arc<dyn MetricsRecorder>,
}

impl std::fmt::Debug for FallbackRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FallbackRouter")
            .field("policy", &self.policy)
            .field("provider_count", &self.providers.len())
            .finish_non_exhaustive()
    }
}

impl FallbackRouter {
    /// Builds a disabled fallback router with no providers.
    #[must_use]
    pub fn disabled() -> Self {
        Self::new(FallbackPolicy::default(), Vec::new())
    }

    /// Builds a fallback router evaluating `providers` in order under `policy`.
    #[must_use]
    pub fn new(policy: FallbackPolicy, providers: Vec<Arc<dyn FallbackProvider>>) -> Self {
        Self::with_metrics(policy, providers, Arc::new(NoopMetricsRecorder))
    }

    /// Builds a fallback router wired to bounded [`MetricsRecorder`].
    #[must_use]
    pub fn with_metrics(
        policy: FallbackPolicy,
        providers: Vec<Arc<dyn FallbackProvider>>,
        metrics: Arc<dyn MetricsRecorder>,
    ) -> Self {
        Self {
            policy,
            providers,
            metrics,
        }
    }

    /// Returns the configured alternate upstream group if fallback policy defines one.
    #[must_use]
    pub const fn alternate_group(&self) -> Option<&UpstreamGroupId> {
        self.policy.alternate_group.as_ref()
    }

    /// Attempts to produce a validated fallback response when eligible primary backends fail.
    pub fn resolve(
        &self,
        ctx: &FallbackRequestContext,
    ) -> Result<Option<FallbackResponse>, ResilienceError> {
        if !self.policy.enabled {
            return Ok(None);
        }
        if ctx.response_already_committed {
            self.metrics.record_fallback(false);
            return Err(ResilienceError::FallbackUnavailable {
                reason: Arc::from("downstream response headers already committed"),
            });
        }
        if !self.policy.allowed_methods.contains(&ctx.method) {
            self.metrics.record_fallback(false);
            return Ok(None);
        }

        for provider in &self.providers {
            let kind = provider.kind();
            if kind == FallbackProviderKind::Static && !self.policy.allow_static {
                continue;
            }
            if kind == FallbackProviderKind::Cached
                && ctx.has_credentials
                && !self.policy.allow_cached_for_authenticated_requests
            {
                continue;
            }
            if let Some(resp) = provider.try_provide(ctx)? {
                if !resp.is_valid_for_request || !(200..=599).contains(&resp.status) {
                    continue;
                }
                self.metrics.record_fallback(true);
                tracing::info!(
                    subsystem = "resilience",
                    operation = "fallback_served",
                    group_id = %ctx.group_id,
                    status = resp.status,
                    "served degraded fallback response"
                );
                return Ok(Some(resp));
            }
        }

        self.metrics.record_fallback(false);
        Ok(None)
    }
}
