//! Product-owned configuration for the Pingora engine adapter.
//!
//! Exposes only standard-library value types; no Pingora types appear here.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroUsize;
use std::time::Duration;

/// Configuration for [`crate::engine::pingora::PingoraEngine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PingoraConfig {
    listen_addr: SocketAddr,
    worker_threads: NonZeroUsize,
    startup_timeout: Duration,
    shutdown_timeout: Duration,
    allow_non_loopback_listener: bool,
}

impl PingoraConfig {
    /// Creates a loopback-bound configuration suitable for local execution and smoke tests.
    #[must_use]
    pub fn loopback(port: u16) -> Self {
        Self {
            listen_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            worker_threads: NonZeroUsize::new(1).expect("1 is non-zero"),
            startup_timeout: Duration::from_secs(5),
            shutdown_timeout: Duration::from_secs(5),
            allow_non_loopback_listener: false,
        }
    }

    /// Creates a configuration for a specific socket address.
    #[must_use]
    pub fn new(listen_addr: SocketAddr) -> Self {
        Self {
            listen_addr,
            worker_threads: NonZeroUsize::new(1).expect("1 is non-zero"),
            startup_timeout: Duration::from_secs(5),
            shutdown_timeout: Duration::from_secs(5),
            allow_non_loopback_listener: true,
        }
    }

    /// Sets the Pingora worker thread count per service.
    #[must_use]
    pub const fn with_worker_threads(mut self, threads: NonZeroUsize) -> Self {
        self.worker_threads = threads;
        self
    }

    /// Sets the bounded wait timeout for listener/server readiness during `start()`.
    #[must_use]
    pub const fn with_startup_timeout(mut self, timeout: Duration) -> Self {
        self.startup_timeout = timeout;
        self
    }

    /// Sets the bounded wait timeout for server termination during `request_shutdown()`.
    #[must_use]
    pub const fn with_shutdown_timeout(mut self, timeout: Duration) -> Self {
        self.shutdown_timeout = timeout;
        self
    }

    /// Controls whether non-loopback listener addresses are accepted.
    #[must_use]
    pub const fn with_allow_non_loopback_listener(mut self, allow: bool) -> Self {
        self.allow_non_loopback_listener = allow;
        self
    }

    /// Returns the configured listener socket address.
    #[must_use]
    pub const fn listen_addr(&self) -> SocketAddr {
        self.listen_addr
    }

    /// Returns the configured worker thread count.
    #[must_use]
    pub const fn worker_threads(&self) -> NonZeroUsize {
        self.worker_threads
    }

    /// Returns the bounded readiness timeout during startup.
    #[must_use]
    pub const fn startup_timeout(&self) -> Duration {
        self.startup_timeout
    }

    /// Returns the bounded termination timeout during shutdown.
    #[must_use]
    pub const fn shutdown_timeout(&self) -> Duration {
        self.shutdown_timeout
    }

    /// Returns whether non-loopback listener addresses are permitted.
    #[must_use]
    pub const fn allow_non_loopback_listener(&self) -> bool {
        self.allow_non_loopback_listener
    }
}

impl Default for PingoraConfig {
    fn default() -> Self {
        Self::loopback(0)
    }
}
