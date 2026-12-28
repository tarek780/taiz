//! UDP socket configuration and resource bounds (used by HTTP/3 / QUIC adapters).

use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::sync::Arc;

use crate::errors::NetworkError;
use crate::socket::SocketBufferConfig;

/// Bounded UDP resource limits protecting against datagram exhaustion and amplification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UdpResourceLimits {
    /// Maximum concurrent UDP sockets managed by the provider.
    pub max_sockets: NonZeroUsize,
    /// Maximum allowed datagram payload size in bytes (e.g. `1472` typical MTU-safe IPv4/IPv6).
    pub max_datagram_bytes: NonZeroUsize,
    /// Maximum queued inbound datagrams before shedding.
    pub max_queued_datagrams: NonZeroUsize,
}

impl Default for UdpResourceLimits {
    fn default() -> Self {
        Self {
            max_sockets: NonZeroUsize::new(64).unwrap_or(NonZeroUsize::MIN),
            max_datagram_bytes: NonZeroUsize::new(1472).unwrap_or(NonZeroUsize::MIN),
            max_queued_datagrams: NonZeroUsize::new(4096).unwrap_or(NonZeroUsize::MIN),
        }
    }
}

/// Configuration for UDP transport sockets backing QUIC / HTTP/3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdpSocketConfig {
    /// Local UDP bind address (IPv4 or IPv6).
    pub bind_addr: SocketAddr,
    /// Optional OS receive/send buffer hints.
    pub buffers: SocketBufferConfig,
    /// Resource bounds.
    pub limits: UdpResourceLimits,
}

impl UdpSocketConfig {
    /// Validates buffer hints and datagram size bounds.
    pub fn validate(&self) -> Result<(), NetworkError> {
        self.buffers.validate()?;
        if self.limits.max_datagram_bytes.get() > 65_507 {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("max_datagram_bytes exceeds maximum UDP payload size (65507)"),
            });
        }
        Ok(())
    }
}
