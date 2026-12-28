//! Bounded-cardinality network & connection metrics (`WP-010` + `WP-009-O`).
//!
//! Uses exclusively lock-free atomics with zero unbounded labels (no IPs, hostnames,
//! request IDs, or certificate subjects).

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

/// Immutable snapshot of bounded network metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetworkMetricsSnapshot {
    /// Currently active tracked connections.
    pub active_connections: i64,
    /// Total connection establishment failures.
    pub connection_failures: u64,
    /// Upstream connection pool reuse hits.
    pub pool_reuse_hits: u64,
    /// Upstream connection pool reuse misses (new connection opened).
    pub pool_reuse_misses: u64,
    /// Current pooled connection utilization count.
    pub pool_in_use: i64,
    /// Total DNS lookup requests.
    pub dns_lookups: u64,
    /// Total DNS positive cache hits.
    pub dns_cache_hits: u64,
    /// Total DNS negative cache hits.
    pub dns_negative_cache_hits: u64,
    /// Total DNS single-flight coalesced lookups.
    pub dns_coalesced_lookups: u64,
    /// Total DNS failures.
    pub dns_failures: u64,
    /// Accumulated DNS lookup latency in nanoseconds.
    pub dns_latency_sum_ns: u64,
    /// Total TLS handshakes attempted.
    pub tls_handshakes: u64,
    /// Total TLS handshake failures.
    pub tls_failures: u64,
    /// Accumulated TLS handshake latency in nanoseconds.
    pub tls_latency_sum_ns: u64,
    /// Active HTTP/3 QUIC connections.
    pub http3_active_connections: i64,
    /// Active HTTP/3 streams.
    pub http3_active_streams: i64,
    /// Total QUIC/HTTP/3 transport failures.
    pub quic_failures: u64,
    /// Connections currently draining during shutdown/reconfiguration.
    pub draining_connections: i64,
    /// Total network timeout events.
    pub timeouts: u64,
    /// Total resource exhaustion rejections (connections, streams, UDP, cache).
    pub resource_exhaustions: u64,
}

/// Lock-free bounded network metrics recorder.
#[derive(Debug, Default)]
pub struct NetworkMetrics {
    active_connections: AtomicI64,
    connection_failures: AtomicU64,
    pool_reuse_hits: AtomicU64,
    pool_reuse_misses: AtomicU64,
    pool_in_use: AtomicI64,
    dns_lookups: AtomicU64,
    dns_cache_hits: AtomicU64,
    dns_negative_cache_hits: AtomicU64,
    dns_coalesced_lookups: AtomicU64,
    dns_failures: AtomicU64,
    dns_latency_sum_ns: AtomicU64,
    tls_handshakes: AtomicU64,
    tls_failures: AtomicU64,
    tls_latency_sum_ns: AtomicU64,
    http3_active_connections: AtomicI64,
    http3_active_streams: AtomicI64,
    quic_failures: AtomicU64,
    draining_connections: AtomicI64,
    timeouts: AtomicU64,
    resource_exhaustions: AtomicU64,
}

impl NetworkMetrics {
    /// Creates a zero-initialized [`NetworkMetrics`] registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates active connection gauge (`+1` admit, `-1` release).
    pub fn add_active_connections(&self, delta: i64) {
        self.active_connections.fetch_add(delta, Ordering::AcqRel);
    }

    /// Increments connection establishment failure counter.
    pub fn record_connection_failure(&self) {
        self.connection_failures.fetch_add(1, Ordering::AcqRel);
    }

    /// Records a connection reuse decision (`reused == true` for pool hit).
    pub fn record_pool_reuse(&self, reused: bool) {
        if reused {
            self.pool_reuse_hits.fetch_add(1, Ordering::AcqRel);
        } else {
            self.pool_reuse_misses.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Updates in-use pool gauge.
    pub fn add_pool_in_use(&self, delta: i64) {
        self.pool_in_use.fetch_add(delta, Ordering::AcqRel);
    }

    /// Records a DNS lookup outcome and latency.
    pub fn record_dns_lookup(&self, latency: Duration, succeeded: bool) {
        self.dns_lookups.fetch_add(1, Ordering::AcqRel);
        let ns = u64::try_from(latency.as_nanos()).unwrap_or(u64::MAX);
        self.dns_latency_sum_ns.fetch_add(ns, Ordering::AcqRel);
        if !succeeded {
            self.dns_failures.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Records a DNS positive or negative cache hit.
    pub fn record_dns_cache_hit(&self, negative: bool) {
        if negative {
            self.dns_negative_cache_hits.fetch_add(1, Ordering::AcqRel);
        } else {
            self.dns_cache_hits.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Records a DNS lookup coalesced via single-flight deduplication.
    pub fn record_dns_coalesced(&self) {
        self.dns_coalesced_lookups.fetch_add(1, Ordering::AcqRel);
    }

    /// Records a TLS handshake outcome and latency.
    pub fn record_tls_handshake(&self, latency: Duration, succeeded: bool) {
        self.tls_handshakes.fetch_add(1, Ordering::AcqRel);
        let ns = u64::try_from(latency.as_nanos()).unwrap_or(u64::MAX);
        self.tls_latency_sum_ns.fetch_add(ns, Ordering::AcqRel);
        if !succeeded {
            self.tls_failures.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Updates active HTTP/3 QUIC connection gauge.
    pub fn add_http3_connections(&self, delta: i64) {
        self.http3_active_connections
            .fetch_add(delta, Ordering::AcqRel);
    }

    /// Updates active HTTP/3 stream gauge.
    pub fn add_http3_streams(&self, delta: i64) {
        self.http3_active_streams.fetch_add(delta, Ordering::AcqRel);
    }

    /// Increments QUIC/HTTP/3 failure counter.
    pub fn record_quic_failure(&self) {
        self.quic_failures.fetch_add(1, Ordering::AcqRel);
    }

    /// Updates draining connection gauge.
    pub fn add_draining_connections(&self, delta: i64) {
        self.draining_connections.fetch_add(delta, Ordering::AcqRel);
    }

    /// Increments timeout counter.
    pub fn record_timeout(&self) {
        self.timeouts.fetch_add(1, Ordering::AcqRel);
    }

    /// Increments resource exhaustion rejection counter.
    pub fn record_resource_exhaustion(&self) {
        self.resource_exhaustions.fetch_add(1, Ordering::AcqRel);
    }

    /// Captures a point-in-time snapshot of all bounded network metrics.
    #[must_use]
    pub fn snapshot(&self) -> NetworkMetricsSnapshot {
        NetworkMetricsSnapshot {
            active_connections: self.active_connections.load(Ordering::Acquire),
            connection_failures: self.connection_failures.load(Ordering::Acquire),
            pool_reuse_hits: self.pool_reuse_hits.load(Ordering::Acquire),
            pool_reuse_misses: self.pool_reuse_misses.load(Ordering::Acquire),
            pool_in_use: self.pool_in_use.load(Ordering::Acquire),
            dns_lookups: self.dns_lookups.load(Ordering::Acquire),
            dns_cache_hits: self.dns_cache_hits.load(Ordering::Acquire),
            dns_negative_cache_hits: self.dns_negative_cache_hits.load(Ordering::Acquire),
            dns_coalesced_lookups: self.dns_coalesced_lookups.load(Ordering::Acquire),
            dns_failures: self.dns_failures.load(Ordering::Acquire),
            dns_latency_sum_ns: self.dns_latency_sum_ns.load(Ordering::Acquire),
            tls_handshakes: self.tls_handshakes.load(Ordering::Acquire),
            tls_failures: self.tls_failures.load(Ordering::Acquire),
            tls_latency_sum_ns: self.tls_latency_sum_ns.load(Ordering::Acquire),
            http3_active_connections: self.http3_active_connections.load(Ordering::Acquire),
            http3_active_streams: self.http3_active_streams.load(Ordering::Acquire),
            quic_failures: self.quic_failures.load(Ordering::Acquire),
            draining_connections: self.draining_connections.load(Ordering::Acquire),
            timeouts: self.timeouts.load(Ordering::Acquire),
            resource_exhaustions: self.resource_exhaustions.load(Ordering::Acquire),
        }
    }
}
