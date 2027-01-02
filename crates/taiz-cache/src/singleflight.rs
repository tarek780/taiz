//! Bounded per-key request coalescing (`SingleFlight`) preventing cache stampede (`WP-014`).
//!
//! Guarantees:
//! - Concurrent requests for the same [`CacheKey`] share a single upstream fetch.
//! - Panic or early drop of the leader guard wakes all waiters with a typed error.
//! - Cancelling/dropping a single waiter never cancels the shared leader operation.
//! - Both per-key waiter count and global active-flight count are strictly bounded.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

use crate::entry::CacheEntry;
use crate::errors::{CacheError, CacheErrorCode};
use crate::key::CacheKey;

/// Configuration bounds for [`SingleFlight`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SingleFlightConfig {
    /// Maximum concurrent in-flight unique keys.
    pub max_inflight_keys: usize,
    /// Maximum waiting callers allowed per key.
    pub max_waiters_per_key: usize,
    /// Maximum wait duration before timing out a follower.
    pub wait_timeout: Duration,
}

impl Default for SingleFlightConfig {
    fn default() -> Self {
        Self {
            max_inflight_keys: 1024,
            max_waiters_per_key: 64,
            wait_timeout: Duration::from_secs(5),
        }
    }
}

#[allow(clippy::large_enum_variant)]
enum FlightState {
    InProgress { waiters: usize },
    Done(Result<CacheEntry, CacheError>),
}

struct FlightCell {
    state: Mutex<FlightState>,
    ready: Condvar,
}

/// Outcome of calling [`SingleFlight::acquire`].
pub enum FlightRole {
    /// Caller won leadership and must execute the fetch and call [`LeaderGuard::complete`].
    Leader(LeaderGuard),
    /// Caller coalesced behind an existing leader and may wait without affecting the leader.
    Follower(FollowerHandle),
}

/// RAII handle held by the leader fetch. Dropping without calling `complete` fails waiters safely.
pub struct LeaderGuard {
    flight: Arc<SingleFlight>,
    key: CacheKey,
    cell: Arc<FlightCell>,
    completed: bool,
}

impl LeaderGuard {
    /// Publishes the fetch result to all waiting followers and removes the in-flight entry.
    pub fn complete(mut self, result: Result<CacheEntry, CacheError>) {
        self.completed = true;
        self.finish(result);
    }

    fn finish(&self, result: Result<CacheEntry, CacheError>) {
        // Remove from map first so subsequent arrivals start a fresh flight.
        self.flight.remove_cell(&self.key, &self.cell);
        let mut guard = self.cell.state.lock();
        *guard = FlightState::Done(result);
        self.cell.ready.notify_all();
    }
}

impl Drop for LeaderGuard {
    fn drop(&mut self) {
        if !self.completed {
            self.finish(Err(CacheError::new(
                CacheErrorCode::Cancelled,
                "single-flight leader dropped before completion",
            )));
        }
    }
}

/// Handle held by a coalesced follower. Dropping it never cancels the leader fetch.
pub struct FollowerHandle {
    cell: Arc<FlightCell>,
    timeout: Duration,
}

impl FollowerHandle {
    /// Waits up to the configured timeout for the leader to publish a result.
    pub fn wait(self) -> Result<CacheEntry, CacheError> {
        let mut guard = self.cell.state.lock();
        if let FlightState::Done(ref res) = *guard {
            return res.clone();
        }
        let wait_res = self.cell.ready.wait_for(&mut guard, self.timeout);
        match *guard {
            FlightState::Done(ref res) => res.clone(),
            FlightState::InProgress { .. } if wait_res.timed_out() => Err(CacheError::new(
                CacheErrorCode::Timeout,
                "single-flight waiter timed out",
            )),
            FlightState::InProgress { .. } => Err(CacheError::new(
                CacheErrorCode::Transient,
                "single-flight waiter woke without completion",
            )),
        }
    }
}

/// Thread-safe, bounded single-flight coordinator.
pub struct SingleFlight {
    config: SingleFlightConfig,
    flights: Mutex<HashMap<CacheKey, Arc<FlightCell>>>,
}

impl SingleFlight {
    /// Creates a new [`SingleFlight`] coordinator with the given bounds.
    #[must_use]
    pub fn new(config: SingleFlightConfig) -> Arc<Self> {
        Arc::new(Self {
            config,
            flights: Mutex::new(HashMap::new()),
        })
    }

    /// Acquires either leadership or a follower handle for `key`.
    pub fn acquire(self: &Arc<Self>, key: CacheKey) -> Result<FlightRole, CacheError> {
        let mut map = self.flights.lock();
        if let Some(cell) = map.get(&key).cloned() {
            let mut st = cell.state.lock();
            if let FlightState::InProgress { ref mut waiters } = *st {
                if *waiters >= self.config.max_waiters_per_key {
                    return Err(CacheError::new(
                        CacheErrorCode::WaiterLimitExceeded,
                        "single-flight per-key waiter limit exceeded",
                    ));
                }
                *waiters += 1;
                return Ok(FlightRole::Follower(FollowerHandle {
                    cell: Arc::clone(&cell),
                    timeout: self.config.wait_timeout,
                }));
            }
        }

        if map.len() >= self.config.max_inflight_keys {
            return Err(CacheError::new(
                CacheErrorCode::CapacityExceeded,
                "single-flight max_inflight_keys exceeded",
            ));
        }

        let cell = Arc::new(FlightCell {
            state: Mutex::new(FlightState::InProgress { waiters: 0 }),
            ready: Condvar::new(),
        });
        map.insert(key.clone(), Arc::clone(&cell));
        Ok(FlightRole::Leader(LeaderGuard {
            flight: Arc::clone(self),
            key,
            cell,
            completed: false,
        }))
    }

    /// Returns the number of currently active leader flights.
    #[must_use]
    pub fn inflight_count(&self) -> usize {
        self.flights.lock().len()
    }

    fn remove_cell(&self, key: &CacheKey, cell: &Arc<FlightCell>) {
        let mut map = self.flights.lock();
        if let Some(existing) = map.get(key)
            && Arc::ptr_eq(existing, cell)
        {
            map.remove(key);
        }
    }
}
