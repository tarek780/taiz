//! Engine-neutral Network & Connection Management crate (`WP-010`).
//!
//! Owns DNS caching/resolution policies, TCP/UDP/Unix socket configuration, connection pool
//! compatibility rules (reusing Pingora `0.9.1`'s pool), TLS/mTLS validation and expiry
//! monitoring, independent HTTP/3 adapter contracts (`ADR-010`), real TCP/HTTP/1.1 active
//! health probe transport (`taiz_resilience::ProbeTransport`), graceful connection draining,
//! and bounded network metrics — without leaking Pingora, Quinn, h3, quiche, or Tokio types.

pub mod contracts;
pub mod dns;
pub mod errors;
pub mod http3;
#[cfg(feature = "http3-quinn")]
pub mod http3_quinn;
pub mod lifecycle;
pub mod observability;
pub mod pool;
pub mod probe;
pub mod socket;
pub mod tcp;
pub mod tls;
#[cfg(feature = "tls-rustls")]
pub mod tls_rustls;
pub mod udp;

pub use contracts::{
    NetworkCapabilities, NetworkProvider, ResourceOwnership, ResourceReloadClass,
    TransportDirection, TransportProtocol,
};
pub use dns::{
    CachingDnsResolver, DnsCancelToken, DnsRecord, DnsResolver, DnsResolverConfig,
    IpFamilyPreference, StaticDnsResolver, SystemDnsResolver,
};
pub use errors::{DnsErrorKind, NetworkError, NetworkErrorCode};
pub use http3::{
    DeferredQuinnH3Adapter, Http3Capabilities, Http3Config, Http3Provider, SelectedHttp3Provider,
    format_alt_svc_header,
};
pub use lifecycle::{ConnectionAdmissionState, ConnectionGuard, ConnectionTracker};
pub use observability::{NetworkMetrics, NetworkMetricsSnapshot};
pub use pool::{ConnectionPoolPolicy, PoolIdentityKey};
pub use probe::{HealthProbeRequestConfig, NetworkProbeTransport};
pub use socket::{SocketAddress, SocketBufferConfig};
pub use tcp::{
    StdTcpTransport, TcpKeepaliveConfig, TcpListenerConfig, TcpTransport, TcpUpstreamConfig,
};
pub use tls::{
    CertificateMetadata, PolicyTlsValidator, RedactedPrivateKey, TlsMaterial, TlsPolicy,
    TlsProvider, TlsVersion,
};
pub use udp::{UdpResourceLimits, UdpSocketConfig};
