//! Connection admission control, RAII tracking, runtime generation compatibility,
//! and graceful draining lifecycle (`WP-010` §3.8).

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use taiz_domain::RuntimeGeneration;

use crate::errors::NetworkError;
use crate::observability::NetworkMetrics;

/// Admission lifecycle state for listeners, pools, or transport adapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ConnectionAdmissionState {
    /// Accepting new connections normally.
    Accepting = 0,
    /// Rejecting new connections while protecting in-flight connections until deadline.
    Draining = 1,
    /// Closed; all connections drained or terminated.
    Closed = 2,
}

impl ConnectionAdmissionState {
    fn from_u8(val: u8) -> Self {
        match val {
            0 => Self::Accepting,
            1 => Self::Draining,
            _ => Self::Closed,
        }
    }
}

struct TrackerInner {
    max_connections: usize,
    state: AtomicU8,
    active: AtomicUsize,
    drain_wait: (Mutex<()>, Condvar),
    metrics: Arc<NetworkMetrics>,
}

/// RAII guard releasing an admitted connection slot exactly once on drop.
pub struct ConnectionGuard {
    inner: Arc<TrackerInner>,
    generation: RuntimeGeneration,
    released: AtomicBool,
}

impl std::fmt::Debug for ConnectionGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionGuard")
            .field("generation", &self.generation)
            .field("released", &self.released.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl ConnectionGuard {
    /// Returns the runtime generation pinned at connection admission.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.generation
    }
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        if !self.released.swap(true, Ordering::AcqRel) {
            let prev = self.inner.active.fetch_sub(1, Ordering::AcqRel);
            self.inner.metrics.add_active_connections(-1);
            if prev == 1 {
                let (lock, cv) = &self.inner.drain_wait;
                if let Ok(_guard) = lock.lock() {
                    cv.notify_all();
                }
            }
        }
    }
}

/// Bounded connection lifecycle tracker supporting admission limits and graceful draining.
#[derive(Clone)]
pub struct ConnectionTracker {
    inner: Arc<TrackerInner>,
}

impl std::fmt::Debug for ConnectionTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionTracker")
            .field("max_connections", &self.inner.max_connections)
            .field("state", &self.state())
            .field("active", &self.active_connections())
            .finish()
    }
}

impl ConnectionTracker {
    /// Creates a new tracker bounded to `max_connections`.
    #[must_use]
    pub fn new(max_connections: NonZeroUsize, metrics: Arc<NetworkMetrics>) -> Self {
        Self {
            inner: Arc::new(TrackerInner {
                max_connections: max_connections.get(),
                state: AtomicU8::new(ConnectionAdmissionState::Accepting as u8),
                active: AtomicUsize::new(0),
                drain_wait: (Mutex::new(()), Condvar::new()),
                metrics,
            }),
        }
    }

    /// Returns current admission state.
    #[must_use]
    pub fn state(&self) -> ConnectionAdmissionState {
        ConnectionAdmissionState::from_u8(self.inner.state.load(Ordering::Acquire))
    }

    /// Returns number of active in-flight connections.
    #[must_use]
    pub fn active_connections(&self) -> usize {
        self.inner.active.load(Ordering::Acquire)
    }

    /// Admits a new connection pinned to `generation` if accepting and below `max_connections`.
    pub fn try_admit(
        &self,
        generation: RuntimeGeneration,
    ) -> Result<ConnectionGuard, NetworkError> {
        if self.state() != ConnectionAdmissionState::Accepting {
            return Err(NetworkError::Draining {
                reason: Arc::from("listener or pool is draining or closed"),
            });
        }
        loop {
            let current = self.inner.active.load(Ordering::Acquire);
            if current >= self.inner.max_connections {
                self.inner.metrics.record_resource_exhaustion();
                return Err(NetworkError::ResourceExhausted {
                    resource: "connections",
                    reason: Arc::from("maximum concurrent connections reached"),
                });
            }
            if self
                .inner
                .active
                .compare_exchange_weak(current, current + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                if self.state() != ConnectionAdmissionState::Accepting {
                    self.inner.active.fetch_sub(1, Ordering::AcqRel);
                    return Err(NetworkError::Draining {
                        reason: Arc::from("transitioned to draining during admission"),
                    });
                }
                self.inner.metrics.add_active_connections(1);
                return Ok(ConnectionGuard {
                    inner: Arc::clone(&self.inner),
                    generation,
                    released: AtomicBool::new(false),
                });
            }
        }
    }

    /// Begins graceful draining, waits up to `deadline` for active connections to drop to zero,
    /// then transitions to `Closed`. Returns `true` if all connections drained cleanly.
    pub fn drain(&self, deadline: Duration) -> Result<bool, NetworkError> {
        self.inner
            .state
            .store(ConnectionAdmissionState::Draining as u8, Ordering::Release);
        let draining_snapshot = i64::try_from(self.active_connections()).unwrap_or(i64::MAX);
        self.inner
            .metrics
            .add_draining_connections(draining_snapshot);

        let end = Instant::now() + deadline;
        let (lock, cv) = &self.inner.drain_wait;
        let mut guard = lock.lock().map_err(|_| NetworkError::InternalFailure {
            reason: Arc::from("connection drain lock poisoned"),
        })?;
        while self.active_connections() > 0 {
            let remaining = end.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.inner
                    .metrics
                    .add_draining_connections(-draining_snapshot);
                self.inner
                    .state
                    .store(ConnectionAdmissionState::Closed as u8, Ordering::Release);
                return Ok(false);
            }
            let (next, _) = cv
                .wait_timeout(guard, remaining.min(Duration::from_millis(25)))
                .map_err(|_| NetworkError::InternalFailure {
                    reason: Arc::from("connection drain condvar wait failed"),
                })?;
            guard = next;
        }
        self.inner
            .metrics
            .add_draining_connections(-draining_snapshot);
        self.inner
            .state
            .store(ConnectionAdmissionState::Closed as u8, Ordering::Release);
        Ok(true)
    }
}
