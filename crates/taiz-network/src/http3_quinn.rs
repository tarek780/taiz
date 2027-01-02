//! Real inbound HTTP/3 & QUIC adapter backed by `quinn` + `h3` + `h3-quinn` (`WP-010`, `WP-016`, `WP-017`).
//!
//! Keeps `quinn`, `h3`, `h3-quinn`, `rustls`, and `tokio` types strictly private.
//! Enforces TLS 1.3, `h3` ALPN, `enable_0rtt = false` by default, bounded connection/header/body
//! limits, header preservation (including duplicate headers), cancellation, and graceful shutdown.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bytes::Bytes;
use http::{Request, Response, StatusCode};
use rustls::ServerConfig;

use crate::errors::NetworkError;
use crate::http3::{Http3Capabilities, Http3Config, Http3Provider, SelectedHttp3Provider};
use crate::tls::TlsMaterial;
use crate::tls_rustls::{RotatingCertResolver, build_server_config};

/// Engine-neutral HTTP/3 request passed into the shared Taiz pipeline handler.
#[derive(Debug, Clone)]
pub struct Http3InboundRequest {
    /// HTTP method (e.g. `"GET"`, `"POST"`).
    pub method: String,
    /// Request path and query string.
    pub uri: String,
    /// Request authority/host when supplied via `:authority` or `host` header.
    pub authority: Option<String>,
    /// URI scheme (typically `"https"`).
    pub scheme: String,
    /// Remote peer socket address.
    pub peer_addr: Option<SocketAddr>,
    /// Preserved request headers (duplicates retained in arrival order).
    pub headers: Vec<(String, String)>,
    /// Request payload bytes collected from the QUIC stream (bounded by `max_request_body_bytes`).
    pub body: Vec<u8>,
}

/// Engine-neutral HTTP/3 response written back over the QUIC stream.
#[derive(Debug, Clone)]
pub struct Http3InboundResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response headers (duplicates preserved).
    pub headers: Vec<(String, String)>,
    /// Response body bytes.
    pub body: Vec<u8>,
}

impl Http3InboundResponse {
    /// Creates a simple response with status code and body.
    #[must_use]
    pub fn simple(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }
}

/// Atomic, low-cardinality operational statistics for [`QuinnH3Server`].
#[derive(Debug, Default)]
pub struct Http3RuntimeStats {
    active_connections: AtomicUsize,
    accepted_connections: AtomicU64,
    rejected_connections: AtomicU64,
    requests_completed: AtomicU64,
    requests_rejected_limits: AtomicU64,
}

/// Point-in-time snapshot of [`Http3RuntimeStats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Http3RuntimeStatsSnapshot {
    /// Currently open QUIC connections.
    pub active_connections: usize,
    /// Total accepted QUIC connections.
    pub accepted_connections: u64,
    /// Connections rejected because `max_active_connections` was reached.
    pub rejected_connections: u64,
    /// Total HTTP/3 requests completed.
    pub requests_completed: u64,
    /// Requests rejected with `413` or `431` due to bounded limits.
    pub requests_rejected_limits: u64,
}

impl Http3RuntimeStats {
    /// Returns a point-in-time snapshot of bounded HTTP/3 counters.
    #[must_use]
    pub fn snapshot(&self) -> Http3RuntimeStatsSnapshot {
        Http3RuntimeStatsSnapshot {
            active_connections: self.active_connections.load(Ordering::Acquire),
            accepted_connections: self.accepted_connections.load(Ordering::Relaxed),
            rejected_connections: self.rejected_connections.load(Ordering::Relaxed),
            requests_completed: self.requests_completed.load(Ordering::Relaxed),
            requests_rejected_limits: self.requests_rejected_limits.load(Ordering::Relaxed),
        }
    }
}

struct ActiveConnGuard(Arc<Http3RuntimeStats>);

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.0.active_connections.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Callback bridging decoded inbound HTTP/3 requests into the shared Taiz pipeline
/// (e.g. forwarding to HTTP/1.1 or HTTP/2 upstreams).
pub trait Http3RequestHandler: Send + Sync + 'static {
    /// Handles a decoded HTTP/3 request and returns the response to stream back.
    fn handle(&self, req: Http3InboundRequest) -> Http3InboundResponse;
}

/// Running real `quinn` + `h3` + `h3-quinn` inbound HTTP/3 listener.
pub struct QuinnH3Server {
    local_addr: SocketAddr,
    stop: Arc<AtomicBool>,
    stats: Arc<Http3RuntimeStats>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for QuinnH3Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuinnH3Server")
            .field("local_addr", &self.local_addr)
            .field("stopped", &self.stop.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl QuinnH3Server {
    /// Validates `cfg` (TLS 1.3 + ALPN `h3` + bounded limits), binds UDP, and starts serving HTTP/3.
    pub fn start(
        cfg: &Http3Config,
        material: &TlsMaterial,
        handler: Arc<dyn Http3RequestHandler>,
    ) -> Result<Self, NetworkError> {
        cfg.validate()?;
        if cfg.enable_0rtt {
            return Err(NetworkError::UnsupportedCapability {
                capability: "http3_0rtt",
                reason: Arc::from("0-RTT early data is disabled by default for replay safety"),
            });
        }

        let resolver = Arc::new(RotatingCertResolver::from_material(material)?);
        let tls_cfg: ServerConfig = build_server_config(&cfg.tls, material, resolver)?;

        let quic_crypto =
            quinn::crypto::rustls::QuicServerConfig::try_from(tls_cfg).map_err(|err| {
                NetworkError::TlsFailed {
                    operation: "quic_server_crypto",
                    reason: Arc::from(err.to_string()),
                }
            })?;
        let mut server_cfg = quinn::ServerConfig::with_crypto(Arc::new(quic_crypto));

        let mut transport = quinn::TransportConfig::default();
        transport.max_concurrent_bidi_streams(cfg.max_concurrent_bidi_streams.get().into());
        transport.max_concurrent_uni_streams(cfg.max_concurrent_uni_streams.get().into());
        transport.stream_receive_window(cfg.stream_receive_window_bytes.get().into());
        transport.receive_window(cfg.connection_receive_window_bytes.get().into());
        if let Ok(idle) = quinn::IdleTimeout::try_from(cfg.max_idle_timeout) {
            transport.max_idle_timeout(Some(idle));
        }
        server_cfg.transport_config(Arc::new(transport));

        let udp_socket =
            std::net::UdpSocket::bind(cfg.bind_addr).map_err(|err| NetworkError::SocketFailed {
                operation: "udp_bind",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;
        udp_socket
            .set_nonblocking(true)
            .map_err(|err| NetworkError::SocketFailed {
                operation: "udp_configure",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;
        let local_addr = udp_socket
            .local_addr()
            .map_err(|err| NetworkError::SocketFailed {
                operation: "udp_local_addr",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|err| NetworkError::InternalFailure {
                reason: Arc::from(err.to_string()),
            })?;

        let max_conns = cfg.max_active_connections;
        let max_header_count = cfg.max_header_count;
        let max_header_bytes = cfg.max_header_bytes;
        let max_body_bytes = cfg.max_request_body_bytes;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let stats = Arc::new(Http3RuntimeStats::default());
        let stats_bg = Arc::clone(&stats);

        let handle = thread::Builder::new()
            .name("taiz-http3-quinn".into())
            .spawn(move || {
                rt.block_on(async move {
                    let endpoint = match quinn::Endpoint::new(
                        quinn::EndpointConfig::default(),
                        Some(server_cfg),
                        udp_socket,
                        Arc::new(quinn::TokioRuntime),
                    ) {
                        Ok(ep) => ep,
                        Err(err) => {
                            tracing::error!(
                                subsystem = "network",
                                operation = "http3_endpoint",
                                error = %err,
                                "failed to create quinn HTTP/3 endpoint"
                            );
                            return;
                        }
                    };

                    while !stop_bg.load(Ordering::Acquire) {
                        let incoming =
                            tokio::time::timeout(Duration::from_millis(50), endpoint.accept())
                                .await;
                        let Ok(Some(connecting)) = incoming else {
                            continue;
                        };
                        let current = stats_bg.active_connections.load(Ordering::Acquire);
                        if current >= max_conns {
                            stats_bg
                                .rejected_connections
                                .fetch_add(1, Ordering::Relaxed);
                            connecting.refuse();
                            continue;
                        }
                        stats_bg.active_connections.fetch_add(1, Ordering::AcqRel);
                        stats_bg
                            .accepted_connections
                            .fetch_add(1, Ordering::Relaxed);
                        let conn_guard = ActiveConnGuard(Arc::clone(&stats_bg));
                        let handler_c = Arc::clone(&handler);
                        let stats_c = Arc::clone(&stats_bg);

                        tokio::spawn(async move {
                            let _guard = conn_guard;
                            let Ok(conn) = connecting.await else {
                                return;
                            };
                            let peer_addr = conn.remote_address();
                            let mut h3_conn: h3::server::Connection<h3_quinn::Connection, Bytes> =
                                match h3::server::Connection::new(h3_quinn::Connection::new(conn))
                                    .await
                                {
                                    Ok(c) => c,
                                    Err(_) => return,
                                };
                            while let Ok(Some(resolver)) = h3_conn.accept().await {
                                let handler_req = Arc::clone(&handler_c);
                                let stats_req = Arc::clone(&stats_c);
                                tokio::spawn(async move {
                                    let Ok((req, mut stream)) = resolver.resolve_request().await
                                    else {
                                        return;
                                    };
                                    // Enforce bounded header count & total header bytes (`431`).
                                    let mut header_bytes = 0usize;
                                    let mut headers = Vec::with_capacity(req.headers().len());
                                    if req.headers().len() > max_header_count {
                                        stats_req
                                            .requests_rejected_limits
                                            .fetch_add(1, Ordering::Relaxed);
                                        let _ = send_h3_response(
                                            &mut stream,
                                            Http3InboundResponse::simple(
                                                431,
                                                b"request header count exceeded".to_vec(),
                                            ),
                                        )
                                        .await;
                                        return;
                                    }
                                    for (name, val) in req.headers() {
                                        header_bytes = header_bytes
                                            .saturating_add(name.as_str().len())
                                            .saturating_add(val.len());
                                        if header_bytes > max_header_bytes {
                                            stats_req
                                                .requests_rejected_limits
                                                .fetch_add(1, Ordering::Relaxed);
                                            let _ = send_h3_response(
                                                &mut stream,
                                                Http3InboundResponse::simple(
                                                    431,
                                                    b"request header size exceeded".to_vec(),
                                                ),
                                            )
                                            .await;
                                            return;
                                        }
                                        if let Ok(v) = val.to_str() {
                                            headers.push((
                                                name.as_str().to_ascii_lowercase(),
                                                v.to_owned(),
                                            ));
                                        }
                                    }

                                    // Enforce bounded request body size (`413`).
                                    let mut body = Vec::new();
                                    while let Ok(Some(chunk)) = stream.recv_data().await {
                                        use bytes::Buf;
                                        let bytes = chunk.chunk();
                                        if body.len().saturating_add(bytes.len()) > max_body_bytes {
                                            stats_req
                                                .requests_rejected_limits
                                                .fetch_add(1, Ordering::Relaxed);
                                            let _ = send_h3_response(
                                                &mut stream,
                                                Http3InboundResponse::simple(
                                                    413,
                                                    b"request body too large".to_vec(),
                                                ),
                                            )
                                            .await;
                                            return;
                                        }
                                        body.extend_from_slice(bytes);
                                    }

                                    let authority = req
                                        .uri()
                                        .authority()
                                        .map(|a| a.as_str().to_owned())
                                        .or_else(|| {
                                            headers
                                                .iter()
                                                .find(|(k, _)| k == "host")
                                                .map(|(_, v)| v.clone())
                                        });
                                    let scheme =
                                        req.uri().scheme_str().unwrap_or("https").to_owned();
                                    let path_and_query = req
                                        .uri()
                                        .path_and_query()
                                        .map_or("/", http::uri::PathAndQuery::as_str)
                                        .to_owned();

                                    let inbound = Http3InboundRequest {
                                        method: req.method().as_str().to_owned(),
                                        uri: path_and_query,
                                        authority,
                                        scheme,
                                        peer_addr: Some(peer_addr),
                                        headers,
                                        body,
                                    };
                                    let resp = handler_req.handle(inbound);
                                    let _ = send_h3_response(&mut stream, resp).await;
                                    stats_req.requests_completed.fetch_add(1, Ordering::Relaxed);
                                });
                            }
                        });
                    }
                    endpoint.close(0u32.into(), b"shutdown");
                    endpoint.wait_idle().await;
                });
            })
            .map_err(|err| NetworkError::InternalFailure {
                reason: Arc::from(err.to_string()),
            })?;

        Ok(Self {
            local_addr,
            stop,
            stats,
            handle: Some(handle),
        })
    }

    /// Returns the actual bound UDP socket address.
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Returns a point-in-time snapshot of bounded HTTP/3 runtime counters.
    #[must_use]
    pub fn stats(&self) -> Http3RuntimeStatsSnapshot {
        self.stats.snapshot()
    }

    /// Signals graceful shutdown and waits for the QUIC endpoint thread to exit.
    pub fn shutdown(mut self) -> bool {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            return h.join().is_ok();
        }
        true
    }
}

impl Drop for QuinnH3Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

async fn send_h3_response(
    stream: &mut h3::server::RequestStream<h3_quinn::BidiStream<Bytes>, Bytes>,
    resp: Http3InboundResponse,
) -> Result<(), ()> {
    let status = StatusCode::from_u16(resp.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut builder = Response::builder()
        .status(status)
        .header("content-length", resp.body.len());
    for (k, v) in &resp.headers {
        if k.eq_ignore_ascii_case("content-length")
            || k.eq_ignore_ascii_case("transfer-encoding")
            || k.eq_ignore_ascii_case("connection")
        {
            continue;
        }
        builder = builder.header(k.as_str(), v.as_str());
    }
    let h3_resp = builder.body(()).map_err(|_| ())?;
    stream.send_response(h3_resp).await.map_err(|_| ())?;
    if !resp.body.is_empty() {
        stream
            .send_data(Bytes::from(resp.body))
            .await
            .map_err(|_| ())?;
    }
    stream.finish().await.map_err(|_| ())
}

/// Real `Http3Provider` implementation backed by `quinn` + `h3` + `h3-quinn`.
#[derive(Debug, Default)]
pub struct QuinnH3Provider;

impl QuinnH3Provider {
    /// Creates a new [`QuinnH3Provider`].
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Http3Provider for QuinnH3Provider {
    fn provider_kind(&self) -> SelectedHttp3Provider {
        SelectedHttp3Provider::QuinnH3
    }

    fn capabilities(&self) -> Http3Capabilities {
        Http3Capabilities {
            inbound_supported: true,
            outbound_supported: false,
            connection_migration: true,
            zero_rtt_supported: false,
        }
    }

    fn prepare_inbound(&self, cfg: &Http3Config) -> Result<(), NetworkError> {
        cfg.validate()
    }

    fn shutdown(&self, _timeout: Duration) -> Result<bool, NetworkError> {
        Ok(true)
    }
}

/// Independent HTTP/3 client response returned by [`http3_client_request`].
#[derive(Debug, Clone)]
pub struct Http3ClientResponse {
    /// HTTP status code.
    pub status: u16,
    /// Lowercased response headers.
    pub headers: Vec<(String, String)>,
    /// Response body as UTF-8 text (lossy).
    pub body: String,
}

/// Independent HTTP/3 GET helper for interoperability tests (`quinn` + `h3` + `h3-quinn`).
pub fn http3_client_get(
    server_addr: SocketAddr,
    server_name: &str,
    path: &str,
    ca_pem: &[u8],
) -> Result<(u16, String), NetworkError> {
    let r = http3_client_request(
        server_addr,
        server_name,
        "GET",
        path,
        &[],
        Vec::new(),
        ca_pem,
    )?;
    Ok((r.status, r.body))
}

/// Independent HTTP/3 request helper supporting custom method, headers, and body.
pub fn http3_client_request(
    server_addr: SocketAddr,
    server_name: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body_bytes: Vec<u8>,
    ca_pem: &[u8],
) -> Result<Http3ClientResponse, NetworkError> {
    use bytes::Buf;

    let mut tls_policy = crate::tls::TlsPolicy::http3_default();
    tls_policy.verify_cert = true;
    tls_policy.verify_hostname = true;
    let tls_cfg = crate::tls_rustls::build_client_config(&tls_policy, Some(ca_pem), None)?;
    let quic_crypto =
        quinn::crypto::rustls::QuicClientConfig::try_from(tls_cfg).map_err(|err| {
            NetworkError::TlsFailed {
                operation: "quic_client_crypto",
                reason: Arc::from(err.to_string()),
            }
        })?;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| NetworkError::InternalFailure {
            reason: Arc::from(err.to_string()),
        })?;

    rt.block_on(async move {
        let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().map_err(|_| {
            NetworkError::InternalFailure {
                reason: Arc::from("invalid loopback bind addr"),
            }
        })?)
        .map_err(|err| NetworkError::SocketFailed {
            operation: "udp_client_bind",
            reason: Arc::from(err.to_string()),
            source: None,
        })?;
        endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(quic_crypto)));

        let conn = endpoint
            .connect(server_addr, server_name)
            .map_err(|err| NetworkError::Http3Failed {
                operation: "quic_connect",
                reason: Arc::from(err.to_string()),
            })?
            .await
            .map_err(|err| NetworkError::Http3Failed {
                operation: "quic_handshake",
                reason: Arc::from(err.to_string()),
            })?;

        let (mut driver, mut send_request) = h3::client::new(h3_quinn::Connection::new(conn))
            .await
            .map_err(|err| NetworkError::Http3Failed {
                operation: "h3_client_new",
                reason: Arc::from(err.to_string()),
            })?;

        let drive_task = tokio::spawn(async move {
            let _ = std::future::poll_fn(|cx| driver.poll_close(cx)).await;
        });

        let mut builder = Request::builder()
            .method(method)
            .uri(format!("https://{server_name}{path}"));
        for (k, v) in headers {
            builder = builder.header(*k, *v);
        }
        let req = builder.body(()).map_err(|err| NetworkError::Http3Failed {
            operation: "build_request",
            reason: Arc::from(err.to_string()),
        })?;

        let mut stream =
            send_request
                .send_request(req)
                .await
                .map_err(|err| NetworkError::Http3Failed {
                    operation: "send_request",
                    reason: Arc::from(err.to_string()),
                })?;
        if !body_bytes.is_empty() {
            stream
                .send_data(Bytes::from(body_bytes))
                .await
                .map_err(|err| NetworkError::Http3Failed {
                    operation: "send_data",
                    reason: Arc::from(err.to_string()),
                })?;
        }
        stream
            .finish()
            .await
            .map_err(|err| NetworkError::Http3Failed {
                operation: "finish_request",
                reason: Arc::from(err.to_string()),
            })?;

        let resp = stream
            .recv_response()
            .await
            .map_err(|err| NetworkError::Http3Failed {
                operation: "recv_response",
                reason: Arc::from(err.to_string()),
            })?;
        let status = resp.status().as_u16();
        let resp_headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| {
                v.to_str()
                    .ok()
                    .map(|s| (k.as_str().to_owned(), s.to_owned()))
            })
            .collect();
        let mut body = Vec::new();
        while let Some(chunk) =
            stream
                .recv_data()
                .await
                .map_err(|err| NetworkError::Http3Failed {
                    operation: "recv_data",
                    reason: Arc::from(err.to_string()),
                })?
        {
            body.extend_from_slice(chunk.chunk());
        }
        drive_task.abort();
        endpoint.wait_idle().await;
        Ok(Http3ClientResponse {
            status,
            headers: resp_headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        })
    })
}
