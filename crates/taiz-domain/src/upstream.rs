//! Upstream backend and upstream group models.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::error::DomainError;
use crate::generation::RuntimeGeneration;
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

/// Single eligibility-independent backend candidate exposed by routing (`WP-007`) to
/// resilience (`WP-009`) and load balancing (`WP-008`) without circular crate dependencies.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BackendCandidate {
    id: BackendId,
    endpoint: UpstreamEndpoint,
}

impl BackendCandidate {
    /// Constructs a candidate from its validated domain [`Backend`].
    #[must_use]
    pub fn from_domain(backend: &Backend) -> Self {
        Self {
            id: backend.id().clone(),
            endpoint: backend.endpoint().clone(),
        }
    }

    /// Constructs a candidate from validated components.
    #[must_use]
    pub const fn new(id: BackendId, endpoint: UpstreamEndpoint) -> Self {
        Self { id, endpoint }
    }

    /// Returns the backend identifier.
    #[must_use]
    pub const fn id(&self) -> &BackendId {
        &self.id
    }

    /// Returns the configured upstream endpoint.
    #[must_use]
    pub const fn endpoint(&self) -> &UpstreamEndpoint {
        &self.endpoint
    }
}

/// Immutable, canonically ordered collection of configured backends for one [`UpstreamGroupId`].
///
/// Candidates are sorted by canonical ascending [`BackendId`] order (`ADR-006`) and preserve
/// distinct [`BackendId`] entries even when they share the same [`UpstreamEndpoint`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamCandidates {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    candidates: Arc<[BackendCandidate]>,
}

impl UpstreamCandidates {
    /// Constructs validated canonically ordered candidates bound to `generation`.
    pub fn new(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        mut candidates: Vec<BackendCandidate>,
    ) -> Result<Self, DomainError> {
        if candidates.is_empty() {
            return Err(DomainError::EmptyUpstreamGroup { id: group_id });
        }
        let mut seen = BTreeSet::new();
        for c in &candidates {
            if !seen.insert(c.id().clone()) {
                return Err(DomainError::DuplicateBackendId {
                    group_id,
                    backend_id: c.id().clone(),
                });
            }
        }
        candidates.sort_by(|a, b| a.id().cmp(b.id()));
        Ok(Self {
            group_id,
            generation,
            candidates: Arc::from(candidates.into_boxed_slice()),
        })
    }

    /// Resolves canonical [`UpstreamCandidates`] directly from a validated [`UpstreamGroup`].
    pub fn from_group(
        group: &UpstreamGroup,
        generation: RuntimeGeneration,
    ) -> Result<Self, DomainError> {
        let candidates: Vec<BackendCandidate> = group
            .backends()
            .iter()
            .map(BackendCandidate::from_domain)
            .collect();
        Self::new(group.id().clone(), generation, candidates)
    }

    /// Returns the resolved upstream group identifier.
    #[must_use]
    pub const fn group_id(&self) -> &UpstreamGroupId {
        &self.group_id
    }

    /// Returns the runtime generation of the snapshot that resolved these candidates.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.generation
    }

    /// Returns the immutable candidate slice in canonical [`BackendId`] order.
    #[must_use]
    pub fn as_slice(&self) -> &[BackendCandidate] {
        &self.candidates
    }

    /// Returns the immutable candidate slice in canonical [`BackendId`] order.
    #[must_use]
    pub fn candidates(&self) -> &[BackendCandidate] {
        self.as_slice()
    }

    /// Returns the number of configured candidates in this group.
    #[must_use]
    pub fn len(&self) -> usize {
        self.candidates.len()
    }

    /// Always returns `false` because valid upstream groups contain at least one candidate.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }
}
