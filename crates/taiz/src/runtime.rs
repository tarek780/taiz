//! Product-owned runtime snapshot lifecycle (`runtime-lifecycle-v1`).
//!
//! Provides atomic snapshot publication and lock-free reader acquisition over
//! immutable [`DomainSnapshot`] generations without exposing synchronization
//! primitives or engine-specific types.

use std::fmt;
use std::sync::{Arc, Mutex};

use arc_swap::ArcSwap;
use taiz_domain::{DomainSnapshot, RuntimeGeneration};
use taiz_observability::{
    ErrorCategory, ErrorKindClass, MetricsRecorder, NoopMetricsRecorder, ReloadOutcomeLabel,
    TaizErrorMetadata,
};

/// Stable programmatic error codes for runtime snapshot publication failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuntimePublishErrorCode {
    /// Candidate generation is equal to or lower than the active generation.
    GenerationNotNewer,
    /// Active generation has reached `u64::MAX` and cannot advance further.
    GenerationExhausted,
    /// Writer coordination mutex was poisoned by a prior panicking writer.
    WriterLockPoisoned,
}

impl RuntimePublishErrorCode {
    /// Returns a stable machine-readable code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GenerationNotNewer => "RUNTIME_GENERATION_NOT_NEWER",
            Self::GenerationExhausted => "RUNTIME_GENERATION_EXHAUSTED",
            Self::WriterLockPoisoned => "RUNTIME_WRITER_LOCK_POISONED",
        }
    }
}

impl fmt::Display for RuntimePublishErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed error returned when publishing a candidate [`DomainSnapshot`] fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimePublishError {
    /// Candidate generation is not strictly greater than the currently active generation.
    GenerationNotNewer {
        /// Currently active generation preserved in the store.
        active: RuntimeGeneration,
        /// Rejected candidate generation.
        candidate: RuntimeGeneration,
    },
    /// Active generation is at `u64::MAX` (`RuntimeGeneration::next() == None`).
    GenerationExhausted {
        /// Maximum generation currently active in the store.
        active: RuntimeGeneration,
    },
    /// Writer serialization lock was poisoned; active snapshot remains readable.
    WriterLockPoisoned,
}

impl RuntimePublishError {
    /// Returns the stable programmatic error code for this failure.
    #[must_use]
    pub const fn code(&self) -> RuntimePublishErrorCode {
        match self {
            Self::GenerationNotNewer { .. } => RuntimePublishErrorCode::GenerationNotNewer,
            Self::GenerationExhausted { .. } => RuntimePublishErrorCode::GenerationExhausted,
            Self::WriterLockPoisoned => RuntimePublishErrorCode::WriterLockPoisoned,
        }
    }
}

impl fmt::Display for RuntimePublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GenerationNotNewer { active, candidate } => write!(
                f,
                "candidate generation {candidate} is not newer than active generation {active}"
            ),
            Self::GenerationExhausted { active } => write!(
                f,
                "runtime generation {active} is exhausted and cannot advance"
            ),
            Self::WriterLockPoisoned => f.write_str("runtime writer coordination lock is poisoned"),
        }
    }
}

impl std::error::Error for RuntimePublishError {}

impl TaizErrorMetadata for RuntimePublishError {
    fn code_str(&self) -> &'static str {
        self.code().as_str()
    }

    fn subsystem(&self) -> &'static str {
        "runtime"
    }

    fn operation(&self) -> &'static str {
        "publish_snapshot"
    }

    fn category(&self) -> ErrorCategory {
        match self {
            Self::WriterLockPoisoned => ErrorCategory::Internal,
            Self::GenerationNotNewer { .. } | Self::GenerationExhausted { .. } => {
                ErrorCategory::Lifecycle
            }
        }
    }

    fn error_class(&self) -> ErrorKindClass {
        match self {
            Self::WriterLockPoisoned => ErrorKindClass::ProgrammingDefect,
            Self::GenerationNotNewer { .. } | Self::GenerationExhausted { .. } => {
                ErrorKindClass::ExpectedOperational
            }
        }
    }
}

/// Owned, cheaply cloneable, immutable lease to one published [`DomainSnapshot`] generation.
///
/// Retaining a `RuntimeHandle` preserves access to its generation even after newer
/// snapshots are published to the [`RuntimeStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeHandle(Arc<DomainSnapshot>);

impl RuntimeHandle {
    /// Returns the immutable domain snapshot bound to this handle.
    #[must_use]
    pub fn snapshot(&self) -> &DomainSnapshot {
        &self.0
    }

    /// Returns the runtime generation of this handle's snapshot.
    #[must_use]
    pub fn generation(&self) -> RuntimeGeneration {
        self.0.generation()
    }
}

struct RuntimeInner {
    active: ArcSwap<DomainSnapshot>,
    writer_lock: Mutex<()>,
    metrics: Arc<dyn MetricsRecorder>,
}

impl fmt::Debug for RuntimeInner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeInner")
            .field("active_generation", &self.active.load().generation())
            .finish_non_exhaustive()
    }
}

/// Shared runtime publication store holding the currently active [`DomainSnapshot`].
///
/// Clones of `RuntimeStore` share the same underlying active state. Snapshot readers
/// acquire handles without locking the writer serialization mutex.
#[derive(Debug, Clone)]
pub struct RuntimeStore {
    inner: Arc<RuntimeInner>,
}

impl RuntimeStore {
    /// Initializes a `RuntimeStore` from a validated initial [`DomainSnapshot`].
    #[must_use]
    pub fn new(initial: DomainSnapshot) -> Self {
        Self::with_metrics(initial, Arc::new(NoopMetricsRecorder))
    }

    /// Initializes a `RuntimeStore` wired to a bounded [`MetricsRecorder`].
    #[must_use]
    pub fn with_metrics(initial: DomainSnapshot, metrics: Arc<dyn MetricsRecorder>) -> Self {
        Self {
            inner: Arc::new(RuntimeInner {
                active: ArcSwap::from_pointee(initial),
                writer_lock: Mutex::new(()),
                metrics,
            }),
        }
    }

    /// Acquires an owned [`RuntimeHandle`] for the currently active snapshot.
    ///
    /// Readers never acquire the writer coordination mutex.
    #[must_use]
    pub fn acquire(&self) -> RuntimeHandle {
        RuntimeHandle(self.inner.active.load_full())
    }

    /// Returns the generation currently active at the moment of inspection.
    #[must_use]
    pub fn active_generation(&self) -> RuntimeGeneration {
        self.inner.active.load().generation()
    }

    /// Atomically publishes `candidate` if its generation is strictly newer than active.
    ///
    /// Competing writers are serialized. On any error, the currently active snapshot
    /// (last known good) remains untouched.
    pub fn publish(&self, candidate: DomainSnapshot) -> Result<RuntimeHandle, RuntimePublishError> {
        let candidate_gen = candidate.generation();
        let span = tracing::info_span!(
            "runtime.publish",
            candidate_generation = candidate_gen.value()
        );
        let _entered = span.enter();

        let _writer_guard = self.inner.writer_lock.lock().map_err(|_| {
            self.inner
                .metrics
                .record_runtime_reload(ReloadOutcomeLabel::FailedPreservedLkg);
            tracing::error!(
                subsystem = "runtime",
                operation = "publish_snapshot",
                error_code = RuntimePublishErrorCode::WriterLockPoisoned.as_str(),
                "runtime writer lock poisoned; preserving last known good snapshot"
            );
            RuntimePublishError::WriterLockPoisoned
        })?;

        let active = self.inner.active.load().generation();
        if active.next().is_none() {
            self.inner
                .metrics
                .record_runtime_reload(ReloadOutcomeLabel::RejectedExhausted);
            tracing::warn!(
                subsystem = "runtime",
                operation = "publish_snapshot",
                active_generation = active.value(),
                error_code = RuntimePublishErrorCode::GenerationExhausted.as_str(),
                "runtime generation exhausted; preserving last known good snapshot"
            );
            return Err(RuntimePublishError::GenerationExhausted { active });
        }

        if candidate_gen <= active {
            self.inner
                .metrics
                .record_runtime_reload(ReloadOutcomeLabel::RejectedNotNewer);
            tracing::warn!(
                subsystem = "runtime",
                operation = "publish_snapshot",
                active_generation = active.value(),
                candidate_generation = candidate_gen.value(),
                error_code = RuntimePublishErrorCode::GenerationNotNewer.as_str(),
                "rejected non-monotonic runtime snapshot; preserving last known good snapshot"
            );
            return Err(RuntimePublishError::GenerationNotNewer {
                active,
                candidate: candidate_gen,
            });
        }

        let next_arc = Arc::new(candidate);
        let handle = RuntimeHandle(Arc::clone(&next_arc));
        self.inner.active.store(next_arc);
        self.inner
            .metrics
            .record_runtime_reload(ReloadOutcomeLabel::Published);
        tracing::info!(
            subsystem = "runtime",
            operation = "publish_snapshot",
            previous_generation = active.value(),
            active_generation = candidate_gen.value(),
            "published runtime snapshot generation"
        );
        Ok(handle)
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::thread;

    use taiz_domain::{
        Backend, BackendId, DomainSnapshot, Host, PathPrefix, Port, Route, RouteId,
        RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
    };

    use super::{RuntimePublishError, RuntimePublishErrorCode, RuntimeStore};

    fn test_snapshot(generation: u64) -> Result<DomainSnapshot, Box<dyn Error>> {
        let group_id = UpstreamGroupId::new(format!("group-{generation}"))?;
        let endpoint =
            UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(8080)?);
        let group = UpstreamGroup::new(
            group_id.clone(),
            [Backend::new(BackendId::new("b1")?, endpoint)],
        )?;
        let route = Route::new(
            RouteId::new(format!("route-{generation}"))?,
            None,
            PathPrefix::root(),
            [],
            group_id,
        );
        Ok(DomainSnapshot::new(
            RuntimeGeneration::new(generation),
            [route],
            [group],
        )?)
    }

    #[test]
    fn readers_never_acquire_writer_lock() -> Result<(), Box<dyn Error>> {
        let store = RuntimeStore::new(test_snapshot(1)?);

        // Hold the writer lock on the current thread while reading on the same thread;
        // if `acquire` or `active_generation` touched `writer_lock`, this would deadlock.
        let _held = store
            .inner
            .writer_lock
            .lock()
            .map_err(|_| "writer lock unexpectedly poisoned")?;

        let handle = store.acquire();
        assert_eq!(handle.generation(), RuntimeGeneration::new(1));
        assert_eq!(store.active_generation(), RuntimeGeneration::new(1));

        Ok(())
    }

    #[test]
    fn poisoned_writer_lock_reports_error_and_preserves_lkg_reads() -> Result<(), Box<dyn Error>> {
        let store = RuntimeStore::new(test_snapshot(5)?);
        let store_for_panic = store.clone();

        let join_res = thread::spawn(move || {
            if let Ok(_guard) = store_for_panic.inner.writer_lock.lock() {
                panic!("intentional panic while holding writer lock");
            }
        })
        .join();
        assert!(join_res.is_err());

        let err = match store.publish(test_snapshot(6)?) {
            Ok(_) => return Err("expected WriterLockPoisoned error".into()),
            Err(err) => err,
        };
        assert_eq!(err, RuntimePublishError::WriterLockPoisoned);
        assert_eq!(err.code(), RuntimePublishErrorCode::WriterLockPoisoned);

        let lkg = store.acquire();
        assert_eq!(lkg.generation(), RuntimeGeneration::new(5));

        Ok(())
    }
}
