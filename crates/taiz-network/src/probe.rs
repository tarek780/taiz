//! Real network implementation of `taiz_resilience::ProbeTransport` (`WP-010` §3.7).
//!
//! Executes bounded TCP and HTTP/1.1 active health probes with explicit timeout and
//! failure classification, reporting outcomes back to `taiz-resilience` without owning
//! health state transitions or thresholds.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use taiz_domain::{Host, Scheme};
use taiz_resilience::{ProbeOutcome, ProbeTarget, ProbeTransport};

use crate::dns::{DnsCancelToken, DnsResolver};
use crate::errors::NetworkError;
use crate::observability::NetworkMetrics;
use crate::tcp::{StdTcpTransport, TcpTransport, TcpUpstreamConfig};

/// Probe request configuration (HTTP path & expected healthy status bounds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthProbeRequestConfig {
    /// HTTP request path used for HTTP/HTTPS probes (default `"/health"`).
    pub http_path: Arc<str>,
    /// Inclusive lower bound for healthy HTTP status codes (default `200`).
    pub healthy_status_min: u16,
    /// Inclusive upper bound for healthy HTTP status codes (default `399`).
    pub healthy_status_max: u16,
    /// Optional TCP-only mode bypassing HTTP request/response exchange.
    pub tcp_only: bool,
}

impl Default for HealthProbeRequestConfig {
    fn default() -> Self {
        Self {
            http_path: Arc::from("/health"),
            healthy_status_min: 200,
            healthy_status_max: 399,
            tcp_only: false,
        }
    }
}

/// Real TCP & HTTP/1.1 [`ProbeTransport`] reusing `taiz-network`'s DNS resolver and TCP connector.
pub struct NetworkProbeTransport {
    dns: Arc<dyn DnsResolver>,
    tcp: Arc<dyn TcpTransport>,
    cfg: HealthProbeRequestConfig,
    metrics: Arc<NetworkMetrics>,
}

impl std::fmt::Debug for NetworkProbeTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkProbeTransport")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl NetworkProbeTransport {
    /// Creates a probe transport backed by `dns` and [`StdTcpTransport`].
    #[must_use]
    pub fn new(
        dns: Arc<dyn DnsResolver>,
        cfg: HealthProbeRequestConfig,
        metrics: Arc<NetworkMetrics>,
    ) -> Self {
        Self {
            dns,
            tcp: Arc::new(StdTcpTransport),
            cfg,
            metrics,
        }
    }

    fn resolve_target_addr(&self, target: &ProbeTarget) -> Result<SocketAddr, ProbeOutcome> {
        let port = target.endpoint.port().get();
        let ip = match target.endpoint.host() {
            Host::Ipv4(v4) => IpAddr::V4(*v4),
            Host::Ipv6(v6) => IpAddr::V6(*v6),
            Host::Dns(name) => {
                let cancel = DnsCancelToken::new();
                match self.dns.resolve(name, target.timeout, &cancel) {
                    Ok(rec) => rec.addresses[0],
                    Err(NetworkError::DnsResolutionFailed {
                        kind: crate::errors::DnsErrorKind::Timeout,
                        ..
                    }) => {
                        self.metrics.record_timeout();
                        return Err(ProbeOutcome::Timeout);
                    }
                    Err(_) => return Err(ProbeOutcome::InfrastructureError),
                }
            }
        };
        Ok(SocketAddr::new(ip, port))
    }

    fn probe_http(&self, mut stream: TcpStream, host_header: &str) -> ProbeOutcome {
        let req = format!(
            "GET {} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\nUser-Agent: taiz-probe\r\n\r\n",
            self.cfg.http_path
        );
        if let Err(err) = stream.write_all(req.as_bytes()) {
            return classify_io_err(&err, &self.metrics);
        }

        let mut buf = [0_u8; 512];
        match stream.read(&mut buf) {
            Ok(0) => ProbeOutcome::InfrastructureError,
            Ok(n) => {
                let text = String::from_utf8_lossy(&buf[..n]);
                let Some(status) = parse_http_status_code(&text) else {
                    return ProbeOutcome::InfrastructureError;
                };
                if (self.cfg.healthy_status_min..=self.cfg.healthy_status_max).contains(&status) {
                    ProbeOutcome::Success
                } else {
                    ProbeOutcome::FailedStatus(status)
                }
            }
            Err(err) => classify_io_err(&err, &self.metrics),
        }
    }
}

impl ProbeTransport for NetworkProbeTransport {
    fn probe(&self, target: &ProbeTarget) -> ProbeOutcome {
        let span = tracing::debug_span!(
            "network.health_probe",
            group_id = %target.group_id,
            backend_id = %target.backend_id,
            generation = target.generation.value()
        );
        let _entered = span.enter();

        let addr = match self.resolve_target_addr(target) {
            Ok(addr) => addr,
            Err(outcome) => return outcome,
        };

        let tcp_cfg = TcpUpstreamConfig {
            connect_timeout: target.timeout.max(Duration::from_millis(1)),
            read_timeout: target.timeout.max(Duration::from_millis(1)),
            write_timeout: target.timeout.max(Duration::from_millis(1)),
            nodelay: true,
            keepalive: None,
            ..TcpUpstreamConfig::default()
        };

        let stream = match self.tcp.connect(addr, &tcp_cfg) {
            Ok(s) => s,
            Err(NetworkError::Timeout { .. }) => {
                self.metrics.record_timeout();
                return ProbeOutcome::Timeout;
            }
            Err(_) => {
                self.metrics.record_connection_failure();
                return ProbeOutcome::InfrastructureError;
            }
        };

        if self.cfg.tcp_only {
            return ProbeOutcome::Success;
        }

        if target.endpoint.scheme() == Scheme::Https {
            // Live HTTPS probe requires an active TLS provider wired into the transport layer.
            return ProbeOutcome::InfrastructureError;
        }

        let host_header = target.endpoint.host().to_string();
        self.probe_http(stream, &host_header)
    }
}

fn classify_io_err(err: &std::io::Error, metrics: &NetworkMetrics) -> ProbeOutcome {
    if matches!(
        err.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        metrics.record_timeout();
        ProbeOutcome::Timeout
    } else {
        metrics.record_connection_failure();
        ProbeOutcome::InfrastructureError
    }
}

fn parse_http_status_code(head: &str) -> Option<u16> {
    let first_line = head.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let version = parts.next()?;
    if !version.starts_with("HTTP/1.") {
        return None;
    }
    let code_str = parts.next()?;
    code_str.parse::<u16>().ok()
}
