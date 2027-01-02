//! Shared HTTP/3 data-plane bridge connecting `QuinnH3Server` to Taiz's unified pipeline (`WP-017`).
//!
//! Zero duplicated routing, load-balancing, caching, or observability logic:
//! every inbound HTTP/3 request acquires a pinned [`RuntimeHandle`], matches routes via
//! [`SnapshotRouter`], selects a backend via [`LoadBalancer`] (with RAII [`SelectionLease`]),
//! checks/stores via `taiz-cache`, and forwards to HTTP/1.1 upstream.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue};
use taiz_cache::{
    CacheClock, CacheDecision, CacheEntry, CacheKey, CacheKeyParts, CacheLookup, CacheMetrics,
    CachePolicy, CacheStore, RequestCacheInput, ResponseCacheInput, SystemCacheClock,
    evaluate_lookup_decision, evaluate_request_policy, evaluate_response_storage,
};
use taiz_domain::{HttpMethod, UpstreamEndpoint};
use taiz_lb::{LoadBalancer, SelectionInput};
use taiz_network::format_alt_svc_header;
use taiz_network::http3_quinn::{Http3InboundRequest, Http3InboundResponse, Http3RequestHandler};
use taiz_observability::{CacheOperation, CacheTier, CorrelationContext};

use crate::routing::{RoutingInput, SnapshotRouter};
use crate::runtime::RuntimeStore;

/// Configuration for [`SharedHttp3Bridge`].
#[derive(Debug, Clone)]
pub struct Http3BridgeConfig {
    /// Upstream TCP connect/read/write timeout.
    pub upstream_timeout: Duration,
    /// Optional `Alt-Svc` port advertisement (only emitted when `alt_svc_enabled == true`).
    pub alt_svc_port: Option<u16>,
    /// `Alt-Svc` max-age seconds.
    pub alt_svc_max_age_secs: u64,
    /// Must only be `true` when the HTTP/3 listener is healthy.
    pub alt_svc_enabled: bool,
    /// Cache namespace isolating entries.
    pub cache_namespace: String,
}

impl Default for Http3BridgeConfig {
    fn default() -> Self {
        Self {
            upstream_timeout: Duration::from_secs(5),
            alt_svc_port: None,
            alt_svc_max_age_secs: 3600,
            alt_svc_enabled: false,
            cache_namespace: "default".to_owned(),
        }
    }
}

/// Bridges inbound HTTP/3 requests directly into Taiz's shared routing, LB, cache, and metrics.
pub struct SharedHttp3Bridge {
    store: RuntimeStore,
    router: Arc<SnapshotRouter>,
    lb: Arc<LoadBalancer>,
    cache: Option<(Arc<dyn CacheStore>, CachePolicy, Arc<CacheMetrics>)>,
    config: Http3BridgeConfig,
    clock: Arc<dyn CacheClock>,
}

type ForwardedResponse = (u16, Vec<(String, String)>, Vec<u8>);

impl SharedHttp3Bridge {
    /// Creates a new [`SharedHttp3Bridge`] reusing shared Taiz pipeline components.
    #[must_use]
    pub fn new(
        store: RuntimeStore,
        router: Arc<SnapshotRouter>,
        lb: Arc<LoadBalancer>,
        cache: Option<(Arc<dyn CacheStore>, CachePolicy, Arc<CacheMetrics>)>,
        config: Http3BridgeConfig,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            router,
            lb,
            cache,
            config,
            clock: Arc::new(SystemCacheClock),
        })
    }

    fn build_header_map(headers: &[(String, String)]) -> HeaderMap {
        let mut map = HeaderMap::with_capacity(headers.len());
        for (k, v) in headers {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_bytes(v.as_bytes()),
            ) {
                map.append(name, val);
            }
        }
        map
    }

    fn attach_alt_svc(&self, headers: &mut Vec<(String, String)>) {
        if let Some(port) = self.config.alt_svc_port
            && let Some(val) = format_alt_svc_header(
                port,
                self.config.alt_svc_max_age_secs,
                self.config.alt_svc_enabled,
            )
        {
            headers.push(("alt-svc".to_owned(), val));
        }
    }

    fn forward_http11(
        &self,
        endpoint: &UpstreamEndpoint,
        req: &Http3InboundRequest,
    ) -> Result<ForwardedResponse, ()> {
        let addr_str = format!("{}:{}", endpoint.host(), endpoint.port().get());
        let addr: SocketAddr = addr_str.parse().map_err(|_| ())?;
        let mut stream =
            TcpStream::connect_timeout(&addr, self.config.upstream_timeout).map_err(|_| ())?;
        let _ = stream.set_read_timeout(Some(self.config.upstream_timeout));
        let _ = stream.set_write_timeout(Some(self.config.upstream_timeout));

        let host_fallback = endpoint.host().to_string();
        let host = req.authority.as_deref().unwrap_or(&host_fallback);
        let mut raw = format!(
            "{} {} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {}\r\n",
            req.method,
            req.uri,
            req.body.len()
        );
        for (k, v) in &req.headers {
            if k.eq_ignore_ascii_case("host")
                || k.eq_ignore_ascii_case("content-length")
                || k.eq_ignore_ascii_case("connection")
                || k.eq_ignore_ascii_case("transfer-encoding")
            {
                continue;
            }
            raw.push_str(k);
            raw.push_str(": ");
            raw.push_str(v);
            raw.push_str("\r\n");
        }
        raw.push_str("Connection: close\r\n\r\n");
        stream.write_all(raw.as_bytes()).map_err(|_| ())?;
        if !req.body.is_empty() {
            stream.write_all(&req.body).map_err(|_| ())?;
        }

        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).map_err(|_| ())?;
        let Some(split) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            return Err(());
        };
        let head = std::str::from_utf8(&buf[..split]).map_err(|_| ())?;
        let mut lines = head.lines();
        let status = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or(())?;
        let mut resp_headers = Vec::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                resp_headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
            }
        }
        Ok((status, resp_headers, buf[split + 4..].to_vec()))
    }
}

impl Http3RequestHandler for SharedHttp3Bridge {
    fn handle(&self, req: Http3InboundRequest) -> Http3InboundResponse {
        let handle = self.store.acquire();
        let corr = CorrelationContext::for_request(handle.generation());
        let span = tracing::debug_span!(
            "http3.request",
            generation = handle.generation().value(),
            request_id = %corr.request_id().map(|id| id.to_string()).unwrap_or_default(),
            method = %req.method,
        );
        let _entered = span.enter();

        let req_headers = Self::build_header_map(&req.headers);
        let path_only = req.uri.split('?').next().unwrap_or(&req.uri);

        // 1. Shared cache lookup (if enabled).
        let mut cache_miss_key: Option<(CacheKey, bool, bool)> = None;
        if let Some((store, policy, metrics)) = &self.cache {
            let input = RequestCacheInput {
                method: &req.method,
                path: path_only,
                headers: &req_headers,
            };
            if let Some(reason) = evaluate_request_policy(policy, &input) {
                metrics.record(CacheTier::L1Memory, CacheOperation::Bypass, Duration::ZERO);
                tracing::trace!(reason = reason.as_str(), "http3 cache bypassed");
            } else {
                let authority = req.authority.as_deref().unwrap_or("localhost");
                let parts = CacheKeyParts::new(&req.scheme, authority, &req.method, &req.uri)
                    .with_namespace(self.config.cache_namespace.clone());
                if let Ok(key) = CacheKey::from_parts(&parts) {
                    let t0 = Instant::now();
                    match store.get(&key) {
                        Ok(CacheLookup::Found(entry)) => {
                            let now = self.clock.now_unix_secs();
                            match evaluate_lookup_decision(policy, &input, entry, now) {
                                CacheDecision::Hit { entry, age_secs } => {
                                    metrics.record(
                                        CacheTier::L1Memory,
                                        CacheOperation::Hit,
                                        t0.elapsed(),
                                    );
                                    let mut headers = entry.metadata.headers;
                                    headers.push(("age".to_owned(), age_secs.to_string()));
                                    headers.push(("x-taiz-cache".to_owned(), "HIT".to_owned()));
                                    self.attach_alt_svc(&mut headers);
                                    let body = if req.method.eq_ignore_ascii_case("HEAD") {
                                        Vec::new()
                                    } else {
                                        entry.body.to_vec()
                                    };
                                    metrics.record_bytes_served(body.len() as u64);
                                    return Http3InboundResponse {
                                        status: entry.metadata.status,
                                        headers,
                                        body,
                                    };
                                }
                                CacheDecision::NotModified { entry, age_secs } => {
                                    metrics.record(
                                        CacheTier::L1Memory,
                                        CacheOperation::Revalidate,
                                        t0.elapsed(),
                                    );
                                    let mut headers = entry.metadata.headers;
                                    headers.push(("age".to_owned(), age_secs.to_string()));
                                    headers.push((
                                        "x-taiz-cache".to_owned(),
                                        "REVALIDATED".to_owned(),
                                    ));
                                    self.attach_alt_svc(&mut headers);
                                    return Http3InboundResponse {
                                        status: 304,
                                        headers,
                                        body: Vec::new(),
                                    };
                                }
                                _ => {
                                    metrics.record(
                                        CacheTier::L1Memory,
                                        CacheOperation::Miss,
                                        t0.elapsed(),
                                    );
                                    cache_miss_key = Some((
                                        key,
                                        req_headers.contains_key(http::header::AUTHORIZATION),
                                        taiz_cache::CacheControl::from_headers(&req_headers)
                                            .no_store,
                                    ));
                                }
                            }
                        }
                        Ok(CacheLookup::NotFound) => {
                            metrics.record(CacheTier::L1Memory, CacheOperation::Miss, t0.elapsed());
                            cache_miss_key = Some((
                                key,
                                req_headers.contains_key(http::header::AUTHORIZATION),
                                taiz_cache::CacheControl::from_headers(&req_headers).no_store,
                            ));
                        }
                        Err(_) => {
                            // Fail open to upstream on cache backend errors.
                            metrics.record(
                                CacheTier::L1Memory,
                                CacheOperation::ProviderError,
                                t0.elapsed(),
                            );
                        }
                    }
                }
            }
        }

        // 2. Shared route matching (`SnapshotRouter`).
        let Ok(method) = HttpMethod::new(&req.method) else {
            return Http3InboundResponse::simple(400, b"invalid method".to_vec());
        };
        let Ok(route_req) = RoutingInput::new(method, req.authority.as_deref(), path_only, handle)
        else {
            return Http3InboundResponse::simple(400, b"invalid route input".to_vec());
        };
        let Ok(Some(resolved)) = self.router.resolve(&route_req) else {
            return Http3InboundResponse::simple(404, b"route not found".to_vec());
        };

        // 3. Shared load-balancing selection (`taiz-lb` + RAII lease).
        let sel_input = SelectionInput::new(resolved.candidates());
        let Ok(lease) = self.lb.acquire_lease(&sel_input) else {
            return Http3InboundResponse::simple(503, b"no eligible backend".to_vec());
        };
        let endpoint = lease.selection().candidate().endpoint().clone();

        // 4. Forward over HTTP/1.1 upstream.
        let forward = self.forward_http11(&endpoint, &req);
        let (status, mut resp_headers, body) = match forward {
            Ok(v) => {
                let _ = lease.complete(v.0);
                v
            }
            Err(()) => {
                let _ = lease.fail(taiz_lb::SelectionFailureClass::ConnectFailed, None);
                return Http3InboundResponse::simple(502, b"bad gateway".to_vec());
            }
        };

        // 5. Commit eligible upstream response to shared cache.
        if let (Some((store, policy, metrics)), Some((key, had_auth, req_no_store))) =
            (&self.cache, cache_miss_key)
        {
            let hmap = Self::build_header_map(&resp_headers);
            let resp_input = ResponseCacheInput {
                status,
                headers: &hmap,
                request_had_authorization: had_auth,
                request_no_store: req_no_store,
                body_len: body.len(),
                body_complete: true,
                namespace: &self.config.cache_namespace,
            };
            if let Ok(metadata) =
                evaluate_response_storage(policy, &resp_input, self.clock.now_unix_secs())
            {
                let entry = CacheEntry::new(metadata, Bytes::copy_from_slice(&body));
                let t0 = Instant::now();
                if store.put(key, entry).is_ok() {
                    metrics.record(CacheTier::L1Memory, CacheOperation::Write, t0.elapsed());
                    metrics.record_bytes_stored(body.len() as u64);
                } else {
                    metrics.record(
                        CacheTier::L1Memory,
                        CacheOperation::ProviderError,
                        t0.elapsed(),
                    );
                }
            }
        }

        resp_headers.push(("x-taiz-cache".to_owned(), "MISS".to_owned()));
        self.attach_alt_svc(&mut resp_headers);
        Http3InboundResponse {
            status,
            headers: resp_headers,
            body,
        }
    }
}
