//! Product-owned upstream dispatch seam (`http-pipeline-v1`, `ADR-005`).

use taiz_domain::{BackendId, RouteId, UpstreamEndpoint, UpstreamGroupId};

use crate::pipeline::error::PipelineError;
use crate::pipeline::request::RequestDescription;
use crate::runtime::RuntimeHandle;

/// Product-owned upstream plan produced by [`RequestDispatcher`] for a single request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchPlan {
    endpoint: UpstreamEndpoint,
    preserve_host: bool,
    route_id: Option<RouteId>,
    upstream_group_id: Option<UpstreamGroupId>,
    backend_id: Option<BackendId>,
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
}

/// Engine-neutral dispatch seam bridging request admission (`WP-006`) to routing/LB (`WP-007+`).
pub trait RequestDispatcher: Send + Sync {
    /// Produces a [`DispatchPlan`] using only the admitted [`RequestDescription`] and
    /// the request's captured [`RuntimeHandle`].
    fn plan(
        &self,
        request: &RequestDescription,
        runtime: &RuntimeHandle,
    ) -> Result<DispatchPlan, PipelineError>;
}
