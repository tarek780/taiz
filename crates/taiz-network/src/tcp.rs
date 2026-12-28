//! TCP listener, upstream connection, keepalive, and timeout configuration (`WP-010`).

use std::net::{SocketAddr, TcpStream};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use taiz_observability::SharedErrorSource;

use crate::errors::NetworkError;
use crate::socket::{SocketAddress, SocketBufferConfig};

/// TCP keepalive policy mapped cleanly into Pingora's `TcpKeepalive` inside the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpKeepaliveConfig {
    /// Idle duration before sending first TCP keepalive probe.
    pub idle: Duration,
    /// Interval between consecutive keepalive probes.
    pub interval: Duration,
    /// Number of unacknowledged probes before closing the connection.
    pub count: NonZeroU32,
}

impl TcpKeepaliveConfig {
    /// Validates non-zero keepalive durations.
    pub fn validate(&self) -> Result<(), NetworkError> {
        if self.idle.is_zero() || self.interval.is_zero() {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("tcp keepalive idle and interval must be non-zero"),
            });
        }
        Ok(())
    }
}

impl Default for TcpKeepaliveConfig {
    fn default() -> Self {
        Self {
            idle: Duration::from_secs(60),
            interval: Duration::from_secs(15),
            count: NonZeroU32::new(4).unwrap_or(NonZeroU32::MIN),
        }
    }
}

/// Engine-neutral TCP listener policy (IPv4/IPv6/Unix).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcpListenerConfig {
    /// Bound listen address.
    pub bind_addr: SocketAddress,
    /// TCP backlog queue size.
    pub backlog: NonZeroU32,
    /// Disable Nagle's algorithm (`TCP_NODELAY`).
    pub nodelay: bool,
    /// Optional keepalive settings for accepted client sockets.
    pub keepalive: Option<TcpKeepaliveConfig>,
    /// Optional OS buffer size hints.
    pub buffers: SocketBufferConfig,
}

impl TcpListenerConfig {
    /// Validates listener address, keepalive, and buffer configuration.
    pub fn validate(&self) -> Result<(), NetworkError> {
        self.bind_addr.validate()?;
        if let Some(ka) = self.keepalive {
            ka.validate()?;
        }
        self.buffers.validate()?;
        Ok(())
    }
}

/// Engine-neutral upstream TCP connection policy (mapped into Pingora `PeerOptions`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcpUpstreamConfig {
    /// Connect timeout.
    pub connect_timeout: Duration,
    /// Per-read timeout.
    pub read_timeout: Duration,
    /// Per-write timeout.
    pub write_timeout: Duration,
    /// Disable Nagle's algorithm (`TCP_NODELAY`).
    pub nodelay: bool,
    /// Optional TCP keepalive settings.
    pub keepalive: Option<TcpKeepaliveConfig>,
    /// Optional OS buffer size hints.
    pub buffers: SocketBufferConfig,
    /// Whether TCP Fast Open may be requested where supported by OS/engine.
    pub tcp_fast_open: bool,
}

impl TcpUpstreamConfig {
    /// Validates timeouts, keepalive, and buffer bounds.
    pub fn validate(&self) -> Result<(), NetworkError> {
        if self.connect_timeout.is_zero()
            || self.read_timeout.is_zero()
            || self.write_timeout.is_zero()
        {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("tcp connect/read/write timeouts must be non-zero"),
            });
        }
        if let Some(ka) = self.keepalive {
            ka.validate()?;
        }
        self.buffers.validate()?;
        Ok(())
    }
}

impl Default for TcpUpstreamConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(2),
            read_timeout: Duration::from_secs(10),
            write_timeout: Duration::from_secs(10),
            nodelay: true,
            keepalive: Some(TcpKeepaliveConfig::default()),
            buffers: SocketBufferConfig::default(),
            tcp_fast_open: false,
        }
    }
}

/// Minimal engine-neutral TCP connect contract (used by health probes and tests).
pub trait TcpTransport: Send + Sync {
    /// Connects to `addr` applying `cfg` timeouts and socket options.
    fn connect(&self, addr: SocketAddr, cfg: &TcpUpstreamConfig)
    -> Result<TcpStream, NetworkError>;
}

/// Standard-library TCP connector respecting connect/read/write timeouts and `TCP_NODELAY`.
#[derive(Debug, Clone, Copy, Default)]
pub struct StdTcpTransport;

impl TcpTransport for StdTcpTransport {
    fn connect(
        &self,
        addr: SocketAddr,
        cfg: &TcpUpstreamConfig,
    ) -> Result<TcpStream, NetworkError> {
        cfg.validate()?;
        let stream = TcpStream::connect_timeout(&addr, cfg.connect_timeout).map_err(|err| {
            if err.kind() == std::io::ErrorKind::TimedOut {
                NetworkError::Timeout {
                    operation: "tcp_connect",
                }
            } else {
                NetworkError::SocketFailed {
                    operation: "connect",
                    reason: Arc::from(err.to_string()),
                    source: Some(SharedErrorSource::new(err)),
                }
            }
        })?;
        stream
            .set_read_timeout(Some(cfg.read_timeout))
            .map_err(|err| NetworkError::SocketFailed {
                operation: "configure",
                reason: Arc::from(err.to_string()),
                source: Some(SharedErrorSource::new(err)),
            })?;
        stream
            .set_write_timeout(Some(cfg.write_timeout))
            .map_err(|err| NetworkError::SocketFailed {
                operation: "configure",
                reason: Arc::from(err.to_string()),
                source: Some(SharedErrorSource::new(err)),
            })?;
        stream
            .set_nodelay(cfg.nodelay)
            .map_err(|err| NetworkError::SocketFailed {
                operation: "configure",
                reason: Arc::from(err.to_string()),
                source: Some(SharedErrorSource::new(err)),
            })?;
        Ok(stream)
    }
}
