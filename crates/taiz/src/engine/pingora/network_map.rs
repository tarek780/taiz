//! Private mapping from `taiz_network` policies to Pingora `0.9.1` `HttpPeer` / `PeerOptions`.
//!
//! Reuses Pingora's native connection pool, TCP keepalive, timeouts, and H2 stream bounds
//! without exposing Pingora types outside `engine::pingora`.

use pingora::protocols::TcpKeepalive;
use pingora::upstreams::peer::HttpPeer;
use taiz_network::{ConnectionPoolPolicy, TcpUpstreamConfig, TlsPolicy};

/// Applies product-owned `taiz-network` TCP, pool, and TLS policy options onto a Pingora `HttpPeer`.
#[allow(dead_code)]
pub(crate) fn apply_network_policies_to_peer(
    peer: &mut HttpPeer,
    tcp: &TcpUpstreamConfig,
    pool: &ConnectionPoolPolicy,
    tls: Option<&TlsPolicy>,
) {
    peer.options.connection_timeout = Some(tcp.connect_timeout);
    peer.options.read_timeout = Some(tcp.read_timeout);
    peer.options.write_timeout = Some(tcp.write_timeout);
    peer.options.tcp_fast_open = tcp.tcp_fast_open;
    peer.options.tcp_recv_buf = tcp.buffers.recv_buffer_bytes;

    peer.options.tcp_keepalive = tcp.keepalive.map(|ka| TcpKeepalive {
        idle: ka.idle,
        interval: ka.interval,
        count: ka.count.get() as usize,
        #[cfg(target_os = "linux")]
        user_timeout: ka.interval.saturating_mul(ka.count.get()),
    });

    if pool.enabled {
        peer.options.idle_timeout = Some(pool.idle_timeout);
        peer.options.max_h2_streams = pool.max_h2_streams.get();
    } else {
        peer.options.idle_timeout = Some(std::time::Duration::ZERO);
    }

    if let Some(tls_policy) = tls {
        peer.options.verify_cert = tls_policy.verify_cert;
        peer.options.verify_hostname = tls_policy.verify_hostname;
    }
}
