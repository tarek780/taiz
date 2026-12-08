//! Upstream backend and upstream group models.

use std::collections::BTreeSet;

use crate::error::DomainError;
use crate::id::{BackendId, UpstreamGroupId};
use crate::network::UpstreamEndpoint;

/// Single upstream backend target identified within an [`UpstreamGroup`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Backend {
    id: BackendId,
    endpoint: UpstreamEndpoint,
}

impl Backend {
    /// Constructs a backend with a validated [`BackendId`] and [`UpstreamEndpoint`].
    #[must_use]
    pub const fn new(id: BackendId, endpoint: UpstreamEndpoint) -> Self {
        Self { id, endpoint }
    }

    /// Returns the backend identifier.
    #[must_use]
    pub const fn id(&self) -> &BackendId {
        &self.id
    }

    /// Returns the upstream destination endpoint.
    #[must_use]
    pub const fn endpoint(&self) -> &UpstreamEndpoint {
        &self.endpoint
    }
}

/// Non-empty group of upstream backends with unique backend identifiers.
///
/// Duplicate-address policy: distinct [`BackendId`] values within the same
/// group are permitted to reference the same [`UpstreamEndpoint`] address,
/// because backend identity and endpoint address are separate domain concepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamGroup {
    id: UpstreamGroupId,
    backends: Box<[Backend]>,
}

impl UpstreamGroup {
    /// Constructs a validated upstream group.
    ///
    /// Rejects:
    /// - groups with zero backends ([`DomainError::EmptyUpstreamGroup`]);
    /// - duplicate [`BackendId`] values within the group ([`DomainError::DuplicateBackendId`]).
    pub fn new(
        id: UpstreamGroupId,
        backends: impl IntoIterator<Item = Backend>,
    ) -> Result<Self, DomainError> {
        let collected: Vec<Backend> = backends.into_iter().collect();
        if collected.is_empty() {
            return Err(DomainError::EmptyUpstreamGroup { id });
        }

        let mut seen = BTreeSet::new();
        for backend in &collected {
            if !seen.insert(backend.id().clone()) {
                return Err(DomainError::DuplicateBackendId {
                    group_id: id,
                    backend_id: backend.id().clone(),
                });
            }
        }

        Ok(Self {
            id,
            backends: collected.into_boxed_slice(),
        })
    }

    /// Returns the upstream group identifier.
    #[must_use]
    pub const fn id(&self) -> &UpstreamGroupId {
        &self.id
    }

    /// Returns all backends belonging to this group.
    #[must_use]
    pub fn backends(&self) -> &[Backend] {
        &self.backends
    }

    /// Looks up a backend in this group by its identifier.
    #[must_use]
    pub fn backend(&self, id: &BackendId) -> Option<&Backend> {
        self.backends.iter().find(|backend| backend.id() == id)
    }
}
