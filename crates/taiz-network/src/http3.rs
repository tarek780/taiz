//! Independent HTTP/3 & QUIC adapter contracts (`WP-010` §3.6, `ADR-010`).
//!
//! Keeps `quinn`, `h3`, and `quiche` strictly outside public contracts.
//! Separates **inbound** HTTP/3 capability from **outbound** HTTP/3 capability and
//! enforces TLS 1.3, `h3` ALPN, bounded flow-control/stream/UDP limits, and
//! `enable_0rtt = false` by default.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use crate::errors::NetworkError;
use crate::tls::{TlsPolicy, TlsVersion};
use crate::udp::UdpResourceLimits;

/// Evaluated HTTP/3 implementation provider (`ADR-010`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelectedHttp3Provider {
    /// Target pure-Rust adapter: `quinn` (QUIC) + `h3` (HTTP/3) over `rustls 0.23` (`MIT OR Apache-2.0`).
    QuinnH3,
    /// Alternative evaluated and not selected: `cloudflare/quiche` (`BSD-2-Clause` + BoringSSL).
    Quiche,
    /// Reserved for future native Pingora HTTP/3 support if/when released and verified.
    PingoraNative,
}

/// Separate inbound vs outbound HTTP/3 capability declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Http3Capabilities {
    /// Whether inbound client -> Taiz HTTP/3 termination is supported.
    pub inbound_supported: bool,
    /// Whether outbound Taiz -> upstream HTTP/3 is supported (independent from inbound).
    pub outbound_supported: bool,
    /// Whether QUIC connection migration is supported.
    pub connection_migration: bool,
    /// Whether 0-RTT early data is supported (always disabled by default!).
    pub zero_rtt_supported: bool,
}

/// Bounded HTTP/3 & QUIC safety and resource configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Http3Config {
    /// Local UDP bind address for inbound QUIC listener.
    pub bind_addr: SocketAddr,
    /// TLS 1.3 policy (MUST enforce `min_version == Tls13` and `h3` ALPN).
    pub tls: TlsPolicy,
    /// UDP socket & datagram bounds.
    pub udp_limits: UdpResourceLimits,
    /// Maximum concurrent bidirectional streams per QUIC connection.
    pub max_concurrent_bidi_streams: NonZeroU32,
    /// Maximum concurrent unidirectional streams per QUIC connection.
    pub max_concurrent_uni_streams: NonZeroU32,
    /// Per-stream initial flow-control receive window in bytes.
    pub stream_receive_window_bytes: NonZeroU32,
    /// Connection-level initial flow-control receive window in bytes.
    pub connection_receive_window_bytes: NonZeroU32,
    /// Maximum QPACK dynamic table capacity in bytes.
    pub qpack_max_table_capacity: u32,
    /// Maximum concurrent active QUIC connections admitted (defends against floods).
    pub max_active_connections: usize,
    /// Maximum request header count per HTTP/3 request (`431` on overflow).
    pub max_header_count: usize,
    /// Maximum total request header bytes per HTTP/3 request (`431` on overflow).
    pub max_header_bytes: usize,
    /// Maximum inbound request body bytes buffered before returning `413`.
    pub max_request_body_bytes: usize,
    /// QUIC idle connection timeout.
    pub max_idle_timeout: Duration,
    /// Allow client connection migration across IP/port changes.
    pub allow_connection_migration: bool,
    /// 0-RTT early data MUST stay `false` by default due to replay risks.
    pub enable_0rtt: bool,
    /// Outbound HTTP/3 enable flag (independent from inbound).
    pub enable_outbound: bool,
}

impl Http3Config {
    /// Builds a secure default inbound HTTP/3 config bound to `bind_addr`.
    #[must_use]
    pub fn inbound_default(bind_addr: SocketAddr) -> Self {
        Self {
            bind_addr,
            tls: TlsPolicy::http3_default(),
            udp_limits: UdpResourceLimits::default(),
            max_concurrent_bidi_streams: NonZeroU32::new(100).unwrap_or(NonZeroU32::MIN),
            max_concurrent_uni_streams: NonZeroU32::new(16).unwrap_or(NonZeroU32::MIN),
            stream_receive_window_bytes: NonZeroU32::new(1024 * 1024).unwrap_or(NonZeroU32::MIN),
            connection_receive_window_bytes: NonZeroU32::new(8 * 1024 * 1024)
                .unwrap_or(NonZeroU32::MIN),
            qpack_max_table_capacity: 4096,
            max_active_connections: 1024,
            max_header_count: 128,
            max_header_bytes: 64 * 1024,
            max_request_body_bytes: 10 * 1024 * 1024,
            max_idle_timeout: Duration::from_secs(30),
            allow_connection_migration: true,
            enable_0rtt: false,
            enable_outbound: false,
        }
    }

    /// Validates TLS 1.3, `h3` ALPN, idle timeout, and flow-control invariants.
    pub fn validate(&self) -> Result<(), NetworkError> {
        self.tls.validate()?;
        if self.tls.min_version != TlsVersion::Tls13 || self.tls.max_version != TlsVersion::Tls13 {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("http/3 requires TLS 1.3 exclusively"),
            });
        }
        if !self.tls.alpn_protocols.iter().any(|p| p.as_ref() == "h3") {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("http/3 requires ALPN protocol 'h3'"),
            });
        }
        if self.max_idle_timeout.is_zero() {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("http/3 max_idle_timeout must be non-zero"),
            });
        }
        if self.stream_receive_window_bytes.get() > self.connection_receive_window_bytes.get() {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from(
                    "http/3 stream_receive_window_bytes must not exceed connection_receive_window_bytes",
                ),
            });
        }
        if self.max_active_connections == 0
            || self.max_header_count == 0
            || self.max_header_bytes == 0
            || self.max_request_body_bytes == 0
        {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from(
                    "http/3 connection, header, and body limits must all be non-zero",
                ),
            });
        }
        Ok(())
    }
}

/// Formats an RFC 7838 `Alt-Svc` header value strictly when HTTP/3 is enabled **and** healthy.
///
/// Returns `None` when disabled, unhealthy, or `max_age_secs == 0`, ensuring clients are
/// never advertised an unavailable HTTP/3 endpoint (`WP-016` §6, `WP-017` §2F).
#[must_use]
pub fn format_alt_svc_header(
    port: u16,
    max_age_secs: u64,
    enabled_and_healthy: bool,
) -> Option<String> {
    if !enabled_and_healthy || port == 0 || max_age_secs == 0 {
        return None;
    }
    Some(format!("h3=\":{port}\"; ma={max_age_secs}"))
}

/// Engine-neutral HTTP/3 provider adapter trait (`ADR-010`).
///
/// The adapter forwards decoded HTTP/3 request streams into the shared Taiz pipeline
/// (supporting HTTP/3 inbound -> HTTP/1.1 or HTTP/2 upstream) without duplicating Routing,
/// LB, Security, Cache, or Resilience logic.
pub trait Http3Provider: Send + Sync {
    /// Returns the selected implementation provider kind.
    fn provider_kind(&self) -> SelectedHttp3Provider;

    /// Returns declared inbound/outbound HTTP/3 capabilities.
    fn capabilities(&self) -> Http3Capabilities;

    /// Validates and prepares the inbound HTTP/3 listener configuration.
    fn prepare_inbound(&self, cfg: &Http3Config) -> Result<(), NetworkError>;

    /// Requests graceful shutdown and draining of active QUIC connections within `timeout`.
    fn shutdown(&self, timeout: Duration) -> Result<bool, NetworkError>;
}

/// Explicit offline stub adapter for `SelectedHttp3Provider::QuinnH3`.
///
/// Validates all HTTP/3 security/flow-control invariants (`ADR-010`) and reports honest
/// `UnsupportedCapability` on live UDP binding until `quinn` + `h3` crates are fetched into
/// the offline Cargo cache.
#[derive(Debug, Default)]
pub struct DeferredQuinnH3Adapter;

impl DeferredQuinnH3Adapter {
    /// Creates the adapter placeholder.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Http3Provider for DeferredQuinnH3Adapter {
    fn provider_kind(&self) -> SelectedHttp3Provider {
        SelectedHttp3Provider::QuinnH3
    }

    fn capabilities(&self) -> Http3Capabilities {
        Http3Capabilities {
            inbound_supported: false,
            outbound_supported: false,
            connection_migration: true,
            zero_rtt_supported: false,
        }
    }

    fn prepare_inbound(&self, cfg: &Http3Config) -> Result<(), NetworkError> {
        cfg.validate()?;
        Err(NetworkError::UnsupportedCapability {
            capability: "http3_quinn_h3",
            reason: Arc::from(
                "quinn and h3 crates are not yet present in the offline Cargo cache (see ADR-010)",
            ),
        })
    }

    fn shutdown(&self, _timeout: Duration) -> Result<bool, NetworkError> {
        Ok(true)
    }
}
