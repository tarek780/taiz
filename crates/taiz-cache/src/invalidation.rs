//! Safe, bounded cache invalidation and purge contracts (`WP-014`, `WP-015`).

use std::sync::atomic::{AtomicU32, Ordering};

use crate::errors::{CacheError, CacheErrorCode};
use crate::key::CacheKey;
use crate::store::CacheStore;

/// Maximum targets permitted in a single bulk purge call.
pub const MAX_BULK_PURGE_KEYS: usize = 1024;

/// Typed purge target avoiding raw unvalidated URL/path patterns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PurgeTarget {
    /// Remove a single exact [`CacheKey`].
    ExactKey(CacheKey),
    /// Remove a bounded batch of exact [`CacheKey`]s.
    Keys(Vec<CacheKey>),
    /// Remove all entries carrying `tag` inside `namespace`.
    Tag {
        /// Tenant or config namespace.
        namespace: String,
        /// Tag label.
        tag: String,
    },
    /// Invalidate an entire `namespace`.
    Namespace(String),
}

/// Request envelope supporting dry-run preview without mutating storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgeRequest {
    /// Target scope to purge.
    pub target: PurgeTarget,
    /// When `true`, validates request bounds without deleting entries.
    pub dry_run: bool,
}

/// Structured outcome of a purge operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PurgeResult {
    /// Number of entries removed (`0` on dry-run).
    pub removed: u64,
    /// Whether the operation ran in dry-run mode.
    pub dry_run: bool,
}

/// Executes a bounded [`PurgeRequest`] against `store`.
pub fn execute_purge(
    store: &dyn CacheStore,
    req: &PurgeRequest,
) -> Result<PurgeResult, CacheError> {
    if let PurgeTarget::Keys(ref keys) = req.target
        && keys.len() > MAX_BULK_PURGE_KEYS
    {
        return Err(CacheError::new(
            CacheErrorCode::InvalidPurge,
            "bulk purge exceeded MAX_BULK_PURGE_KEYS bound",
        ));
    }
    if req.dry_run {
        return Ok(PurgeResult {
            removed: 0,
            dry_run: true,
        });
    }
    let removed = match &req.target {
        PurgeTarget::ExactKey(key) => u64::from(store.delete(key)?),
        PurgeTarget::Keys(keys) => {
            let mut total = 0u64;
            for key in keys {
                total = total.saturating_add(u64::from(store.delete(key)?));
            }
            total
        }
        PurgeTarget::Tag { namespace, tag } => store.purge_tag(namespace, tag)?,
        PurgeTarget::Namespace(ns) => store.purge_namespace(ns)?,
    };
    Ok(PurgeResult {
        removed,
        dry_run: false,
    })
}

/// Monotonic namespace generation token allowing O(1) logical invalidation without
/// synchronous full-store scans.
#[derive(Debug)]
pub struct NamespaceGeneration {
    version: AtomicU32,
}

impl NamespaceGeneration {
    /// Creates a token starting at `initial_version`.
    #[must_use]
    pub const fn new(initial_version: u32) -> Self {
        Self {
            version: AtomicU32::new(initial_version),
        }
    }

    /// Reads the current key version.
    #[must_use]
    pub fn current(&self) -> u32 {
        self.version.load(Ordering::Acquire)
    }

    /// Bumps the version atomically, logically invalidating all prior keys in O(1).
    #[must_use]
    pub fn bump(&self) -> u32 {
        self.version.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }
}

impl Default for NamespaceGeneration {
    fn default() -> Self {
        Self::new(1)
    }
}
