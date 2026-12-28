//! Engine-neutral transport capabilities, protocol enums, and provider boundaries (`WP-010`).

/// Separates inbound listener capabilities from outbound upstream transport capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransportDirection {
    /// Downstream client -> Taiz listener.
    Inbound,
    /// Taiz -> upstream backend.
    Outbound,
}

/// Transport and application protocols managed behind `taiz-network` contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TransportProtocol {
    /// Raw TCP stream.
    Tcp,
    /// Raw UDP datagram socket.
    Udp,
    /// Unix domain stream socket (Linux/Unix).
    UnixDomain,
    /// HTTP/1.1 over TCP or TLS.
    Http1,
    /// HTTP/2 over TLS (ALPN `h2`) or cleartext where explicitly configured.
    Http2,
    /// HTTP/3 over QUIC/UDP with TLS 1.3 (ALPN `h3`).
    Http3,
}

impl TransportProtocol {
    /// Returns the bounded lowercase label safe for metrics and logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
            Self::UnixDomain => "unix",
            Self::Http1 => "http1",
            Self::Http2 => "http2",
            Self::Http3 => "http3",
        }
    }

    /// Returns the standard ALPN token for HTTP application protocols.
    #[must_use]
    pub const fn alpn_bytes(self) -> Option<&'static [u8]> {
        match self {
            Self::Http1 => Some(b"http/1.1"),
            Self::Http2 => Some(b"h2"),
            Self::Http3 => Some(b"h3"),
            Self::Tcp | Self::Udp | Self::UnixDomain => None,
        }
    }
}

/// Classifies whether a network resource can be hot-reloaded or requires staged replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceReloadClass {
    /// Safe to swap atomically without interrupting in-flight requests (e.g. DNS cache TTL, TLS cert material).
    HotReloadable,
    /// Requires staged recreation/draining alongside existing generation (e.g. pool limits, HTTP/3 config).
    StagedReplacement,
    /// Requires listener rebind or process restart (e.g. bound socket family/address changes).
    RestartOrRebindRequired,
}

/// Explicit capability matrix distinguishing inbound and outbound provider support.
///
/// Inbound HTTP/3 support NEVER implies outbound HTTP/3 support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkCapabilities {
    /// Supports IPv4 sockets.
    pub ipv4: bool,
    /// Supports IPv6 sockets.
    pub ipv6: bool,
    /// Supports Unix domain sockets.
    pub unix_domain_sockets: bool,
    /// Supports inbound HTTP/1.1.
    pub inbound_http1: bool,
    /// Supports inbound HTTP/2.
    pub inbound_http2: bool,
    /// Supports inbound HTTP/3 over QUIC.
    pub inbound_http3: bool,
    /// Supports outbound HTTP/1.1.
    pub outbound_http1: bool,
    /// Supports outbound HTTP/2.
    pub outbound_http2: bool,
    /// Supports outbound HTTP/3 over QUIC (independent from `inbound_http3`).
    pub outbound_http3: bool,
    /// Supports inbound TLS termination.
    pub inbound_tls: bool,
    /// Supports outbound upstream TLS.
    pub outbound_tls: bool,
    /// Supports mutual TLS (mTLS).
    pub mtls: bool,
}

impl NetworkCapabilities {
    /// Baseline capabilities when backed by Pingora `0.9.1` (HTTP/1.1 + HTTP/2, no native HTTP/3).
    #[must_use]
    pub const fn pingora_baseline() -> Self {
        Self {
            ipv4: true,
            ipv6: true,
            unix_domain_sockets: cfg!(unix),
            inbound_http1: true,
            inbound_http2: false,
            inbound_http3: false,
            outbound_http1: true,
            outbound_http2: true,
            outbound_http3: false,
            inbound_tls: false,
            outbound_tls: false,
            mtls: false,
        }
    }
}

/// Top-level engine-neutral network provider identity & capability contract.
pub trait NetworkProvider: Send + Sync {
    /// Returns the provider identifier (e.g. `"pingora"`, `"quinn-h3"`, `"mock"`).
    fn provider_name(&self) -> &'static str;

    /// Returns the provider's declared inbound and outbound capabilities.
    fn capabilities(&self) -> NetworkCapabilities;
}

/// Documents ownership boundaries for network resources across `taiz` crates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceOwnership {
    /// DNS policy/cache owned by `taiz-network`; wire lookups delegated to `DnsResolver`.
    DnsPolicy,
    /// Connection pool reused from Pingora `0.9.1`; reuse compatibility owned by `taiz-network::pool`.
    ConnectionPool,
    /// Health probe socket execution owned by `taiz-network::probe`; state transitions owned by `taiz-resilience`.
    HealthProbes,
    /// HTTP/3 QUIC transport owned by isolated `Http3Provider` adapter (`quinn` + `h3` per `ADR-010`).
    Http3Adapter,
    /// Backend eligibility & selection owned by `taiz-resilience` & `taiz-lb`.
    BackendSelection,
}
