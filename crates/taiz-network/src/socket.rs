//! Socket address abstractions, buffer bounds, and Unix domain socket support (`WP-010`).

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use crate::errors::NetworkError;

/// Engine-neutral socket address supporting IPv4, IPv6, and Unix domain sockets.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SocketAddress {
    /// TCP or UDP IPv4/IPv6 socket address.
    Inet(SocketAddr),
    /// Unix domain socket path (Linux/Unix).
    Unix(PathBuf),
}

impl SocketAddress {
    /// Validates socket address syntax/constraints.
    pub fn validate(&self) -> Result<(), NetworkError> {
        match self {
            Self::Inet(_) => Ok(()),
            Self::Unix(path) => {
                if !cfg!(unix) {
                    return Err(NetworkError::UnsupportedCapability {
                        capability: "unix_domain_socket",
                        reason: Arc::from("unix domain sockets are unsupported on this platform"),
                    });
                }
                if path.as_os_str().is_empty() {
                    return Err(NetworkError::InvalidConfiguration {
                        reason: Arc::from("unix domain socket path must not be empty"),
                    });
                }
                Ok(())
            }
        }
    }
}

impl fmt::Display for SocketAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inet(addr) => write!(f, "{addr}"),
            Self::Unix(path) => write!(f, "unix:{}", path.display()),
        }
    }
}

/// Bounded socket send/receive buffer sizing hints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SocketBufferConfig {
    /// Optional OS receive buffer size hint in bytes (`SO_RCVBUF`).
    pub recv_buffer_bytes: Option<usize>,
    /// Optional OS send buffer size hint in bytes (`SO_SNDBUF`).
    pub send_buffer_bytes: Option<usize>,
}

impl SocketBufferConfig {
    /// Validates configured buffer sizes against safe non-zero bounds (max 64 MiB).
    pub fn validate(&self) -> Result<(), NetworkError> {
        const MAX_BUF: usize = 64 * 1024 * 1024;
        if let Some(bytes) = self.recv_buffer_bytes
            && (bytes == 0 || bytes > MAX_BUF)
        {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("recv_buffer_bytes must be within 1..=67108864"),
            });
        }
        if let Some(bytes) = self.send_buffer_bytes
            && (bytes == 0 || bytes > MAX_BUF)
        {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("send_buffer_bytes must be within 1..=67108864"),
            });
        }
        Ok(())
    }
}
