//! Cache entry combining separated metadata and reference-counted response body bytes (`WP-014`).

use bytes::Bytes;

use crate::metadata::CacheMetadata;

/// Complete stored HTTP cache entry.
///
/// Body uses [`Bytes`] so cloning for concurrent cache hits is O(1) zero-copy reference counting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    /// Metadata and HTTP caching validators.
    pub metadata: CacheMetadata,
    /// Complete validated response body (empty for `HEAD` or bodyless statuses).
    pub body: Bytes,
}

impl CacheEntry {
    /// Creates a new [`CacheEntry`] from metadata and body bytes.
    #[must_use]
    pub const fn new(metadata: CacheMetadata, body: Bytes) -> Self {
        Self { metadata, body }
    }

    /// Returns total accounted byte footprint (metadata + body).
    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.metadata.approx_bytes().saturating_add(self.body.len())
    }
}
