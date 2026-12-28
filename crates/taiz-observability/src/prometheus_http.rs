//! Real Prometheus HTTP/1.1 scrape server (`WP-012` §11.2).
//!
//! Binds strictly to the configured [`PrometheusExporterConfig::listen_addr`]
//! (loopback `127.0.0.1:9090` by default) and serves bounded-cardinality metrics
//! rendered by [`render_prometheus_text`] without pulling in an extra HTTP framework
//! or blocking the Data Plane.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::error::ObservabilityError;
use crate::metrics::AtomicMetricsRegistry;
use crate::prometheus::{PrometheusExporterConfig, render_prometheus_text};

/// Running Prometheus HTTP/1.1 scrape endpoint with bounded timeouts and graceful shutdown.
pub struct PrometheusHttpServer {
    local_addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for PrometheusHttpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrometheusHttpServer")
            .field("local_addr", &self.local_addr)
            .field("stopped", &self.stop.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl PrometheusHttpServer {
    /// Binds and starts the Prometheus HTTP scrape server serving `metrics` at `cfg.endpoint_path`.
    pub fn start(
        cfg: PrometheusExporterConfig,
        metrics: Arc<AtomicMetricsRegistry>,
    ) -> Result<Self, ObservabilityError> {
        if !cfg.endpoint_path.starts_with('/') {
            return Err(ObservabilityError::InvalidConfiguration {
                reason: Arc::from("prometheus endpoint_path must start with '/'"),
            });
        }

        let listener = TcpListener::bind(cfg.listen_addr).map_err(|err| {
            ObservabilityError::ExporterFailed {
                operation: "prometheus_bind",
                reason: Arc::from(err.to_string()),
                source: None,
            }
        })?;
        listener
            .set_nonblocking(true)
            .map_err(|err| ObservabilityError::ExporterFailed {
                operation: "prometheus_configure",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;
        let local_addr =
            listener
                .local_addr()
                .map_err(|err| ObservabilityError::ExporterFailed {
                    operation: "prometheus_local_addr",
                    reason: Arc::from(err.to_string()),
                    source: None,
                })?;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let endpoint = cfg.endpoint_path;

        let handle = thread::Builder::new()
            .name("taiz-prometheus-http".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                            let mut buf = [0_u8; 2048];
                            let Ok(n) = stream.read(&mut buf) else {
                                continue;
                            };
                            if n == 0 {
                                continue;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let first_line = req.lines().next().unwrap_or("");
                            let mut parts = first_line.split_whitespace();
                            let method = parts.next().unwrap_or("");
                            let raw_path = parts.next().unwrap_or("");
                            let path = raw_path.split('?').next().unwrap_or(raw_path);

                            let response = if method != "GET" && method != "HEAD" {
                                "HTTP/1.1 405 Method Not Allowed\r\nAllow: GET, HEAD\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
                            } else if path != endpoint {
                                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
                            } else {
                                let body = render_prometheus_text(&metrics.snapshot());
                                if method == "HEAD" {
                                    format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                                        body.len()
                                    )
                                } else {
                                    format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
                                        body.len()
                                    )
                                }
                            };

                            let _ = stream.write_all(response.as_bytes());
                            let _ = stream.flush();
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|err| ObservabilityError::ExporterFailed {
                operation: "prometheus_spawn",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;

        Ok(Self {
            local_addr,
            stop,
            handle: Some(handle),
        })
    }

    /// Returns the actual bound socket address.
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Stops the scrape server and joins its background thread.
    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PrometheusHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
