//! Private Cloudflare Pingora adapter implementing [`crate::engine::ProxyEngine`].
//!
//! All Pingora types (`Server`, `ProxyHttp`, `Session`, `HttpPeer`, `ShutdownSignal`,
//! `ExecutionPhase`, etc.) remain encapsulated inside this module and never appear in
//! public Taiz signatures.

pub mod cache_adapter;
pub mod config;
mod network_map;

use std::future::Future;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::os::fd::IntoRawFd;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll, Waker};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use pingora::ErrorType;
use pingora::http::{RequestHeader, ResponseHeader};
use pingora::prelude::{HttpPeer, ProxyHttp, Session, sleep};
use pingora::proxy::{FailToProxy, http_proxy_service};
use pingora::server::configuration::ServerConf;
use pingora::server::{
    ExecutionPhase, ListenFds, RunArgs, Server, ShutdownSignal, ShutdownSignalWatch,
};
use pingora::services::ServiceReadyNotifier;
use pingora::services::ServiceWithDependents;
use pingora::services::listening::Service as ListeningService;
use pingora::{Error as PingoraError, ErrorSource};
use taiz_domain::{Host, HttpMethod, Scheme, UpstreamEndpoint};

use crate::engine::{
    Capability, CapabilitySet, CapabilitySupport, EngineAction, EngineDescriptor, EngineError,
    EngineId, EngineState, ProxyEngine, ShutdownReceipt,
};
use crate::pipeline::{
    BodyStreamState, DispatchPlan, HeaderMetadata, PipelineError, PipelineErrorCode,
    PipelineObserver, RequestContext, RequestDescription, RequestDispatcher, RequestOutcome,
    UpstreamAttemptFailure, UpstreamAttemptOutcome,
};
use crate::runtime::{RuntimeHandle, RuntimeStore};

use cache_adapter::{
    CacheAdapterLookup, PendingCacheWrite, TaizCacheRuntime, write_cached_response,
};
pub use config::PingoraConfig;

const PINGORA_ENGINE_ID: &str = "pingora";
const PINGORA_VERSION: &str = "0.9.1";

#[derive(Clone)]
enum EngineWiring {
    SmokeOnly,
    Pipeline {
        store: RuntimeStore,
        dispatcher: Arc<dyn RequestDispatcher>,
        observer: Option<Arc<dyn PipelineObserver>>,
        cache: Option<Arc<TaizCacheRuntime>>,
    },
}

enum PreparedMode {
    SmokeTarget {
        _handle: RuntimeHandle,
        upstream_addr: SocketAddr,
    },
    Pipeline {
        _baseline_handle: RuntimeHandle,
        store: RuntimeStore,
        dispatcher: Arc<dyn RequestDispatcher>,
        observer: Option<Arc<dyn PipelineObserver>>,
        cache: Option<Arc<TaizCacheRuntime>>,
    },
}

/// Private Pingora `ProxyHttp` smoke implementation for `PingoraEngine::new` (WP-005).
struct SmokeProxy {
    upstream_addr: SocketAddr,
}

impl ProxyHttp for SmokeProxy {
    type CTX = ();

    fn new_ctx(&self) -> Self::CTX {}

    fn upstream_peer<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _session: &'life1 mut Session,
        _ctx: &'life2 mut Self::CTX,
    ) -> Pin<Box<dyn Future<Output = pingora::Result<Box<HttpPeer>>> + Send + 'async_trait>>
    where
        Self: 'async_trait,
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
    {
        let addr = self.upstream_addr;
        Box::pin(async move { Ok(Box::new(HttpPeer::new(addr, false, String::new()))) })
    }
}

/// Private per-request wrapper keeping cache capture state isolated from `RequestContext`.
struct PipelineCtx {
    inner: RequestContext,
    cache_miss: Option<(taiz_cache::CacheKey, bool, bool)>,
    cache_write: Option<PendingCacheWrite>,
}

/// Private Pingora `ProxyHttp` implementation driving the WP-006 HTTP/1.1 pipeline.
struct PipelineProxy {
    store: RuntimeStore,
    dispatcher: Arc<dyn RequestDispatcher>,
    observer: Option<Arc<dyn PipelineObserver>>,
    cache: Option<Arc<TaizCacheRuntime>>,
}

impl PipelineProxy {
    fn reject_with_pipeline_error(
        ctx: &mut RequestContext,
        err: &PipelineError,
    ) -> Box<PingoraError> {
        let code = err.code();
        ctx.record_error(code);
        let status = code.client_http_status().unwrap_or(500);
        PingoraError::explain(ErrorType::HTTPStatus(status), code.as_str())
    }

    fn handle_attempt_failure(
        &self,
        session: &Session,
        ctx: &mut RequestContext,
        failure: UpstreamAttemptFailure,
    ) -> bool {
        let response_committed = session.response_written().is_some();
        let (Some(req), Some(prev_plan)) = (ctx.request().cloned(), ctx.plan().cloned()) else {
            return false;
        };

        self.dispatcher.on_attempt_complete(
            &req,
            ctx.runtime_handle(),
            &prev_plan,
            UpstreamAttemptOutcome::Failed {
                failure,
                response_committed,
            },
        );

        // Enforce WP-009 safety floor at the Pingora adapter boundary regardless of policy:
        // never retry after downstream commit, downstream disconnect, or non-empty streaming bodies.
        if response_committed
            || failure == UpstreamAttemptFailure::DownstreamDisconnected
            || req.body_state() != BodyStreamState::Empty
        {
            return false;
        }

        match self.dispatcher.plan_retry(
            &req,
            ctx.runtime_handle(),
            &prev_plan,
            failure,
            response_committed,
            ctx.attempted_backends(),
        ) {
            Ok(Some(next_plan)) => {
                if validate_dispatch_plan(&next_plan).is_err() {
                    return false;
                }
                ctx.reset_for_retry(next_plan);
                true
            }
            Ok(None) | Err(_) => false,
        }
    }
}

impl ProxyHttp for PipelineProxy {
    type CTX = PipelineCtx;

    fn new_ctx(&self) -> Self::CTX {
        let handle = self.store.acquire();
        PipelineCtx {
            inner: RequestContext::new(handle, self.observer.clone()),
            cache_miss: None,
            cache_write: None,
        }
    }

    fn early_request_filter<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        session: &'life1 mut Session,
        ctx: &'life2 mut Self::CTX,
    ) -> Pin<Box<dyn Future<Output = pingora::Result<()>> + Send + 'async_trait>>
    where
        Self::CTX: Send + Sync,
        Self: Sync + 'async_trait,
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
    {
        let res = build_request_description(session.req_header(), ctx.inner.generation());
        Box::pin(async move {
            match res {
                Ok(desc) => {
                    ctx.inner.set_request(desc);
                    Ok(())
                }
                Err(err) => Err(Self::reject_with_pipeline_error(&mut ctx.inner, &err)),
            }
        })
    }

    fn request_filter<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        session: &'life1 mut Session,
        ctx: &'life2 mut Self::CTX,
    ) -> Pin<Box<dyn Future<Output = pingora::Result<bool>> + Send + 'async_trait>>
    where
        Self::CTX: Send + Sync,
        Self: Sync + 'async_trait,
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
    {
        let cache_lookup = self
            .cache
            .as_ref()
            .map(|c| c.lookup_request(session.req_header()));

        Box::pin(async move {
            if let Some(lookup) = cache_lookup {
                match lookup {
                    CacheAdapterLookup::Hit {
                        status,
                        headers,
                        body,
                        age_secs,
                        cache_status_header,
                    } => {
                        write_cached_response(
                            session,
                            status,
                            &headers,
                            body,
                            age_secs,
                            cache_status_header,
                        )
                        .await?;
                        return Ok(true);
                    }
                    CacheAdapterLookup::NotModified { headers, age_secs } => {
                        write_cached_response(
                            session,
                            304,
                            &headers,
                            bytes::Bytes::new(),
                            age_secs,
                            "REVALIDATED",
                        )
                        .await?;
                        return Ok(true);
                    }
                    CacheAdapterLookup::Miss {
                        key,
                        request_had_authorization,
                        request_no_store,
                    } => {
                        ctx.cache_miss = Some((key, request_had_authorization, request_no_store));
                    }
                    CacheAdapterLookup::Bypass => {}
                }
            }

            let plan_result = match ctx.inner.request() {
                Some(desc) => self
                    .dispatcher
                    .plan(desc, ctx.inner.runtime_handle())
                    .and_then(|plan| {
                        validate_dispatch_plan(&plan)?;
                        Ok(plan)
                    }),
                None => Err(PipelineError::InternalAdapterFailure {
                    reason: Arc::from("request description missing before dispatch"),
                }),
            };

            match plan_result {
                Ok(plan) => {
                    ctx.inner.set_plan(plan);
                    Ok(false)
                }
                Err(err) => Err(Self::reject_with_pipeline_error(&mut ctx.inner, &err)),
            }
        })
    }

    fn upstream_peer<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _session: &'life1 mut Session,
        ctx: &'life2 mut Self::CTX,
    ) -> Pin<Box<dyn Future<Output = pingora::Result<Box<HttpPeer>>> + Send + 'async_trait>>
    where
        Self: 'async_trait,
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
    {
        let mut retry_delay = None;
        let peer_result = match ctx.inner.plan() {
            Some(plan) => {
                retry_delay = plan.retry_delay();
                endpoint_to_socket_addr(plan.endpoint()).map(|addr| {
                    let mut peer = Box::new(HttpPeer::new(addr, false, String::new()));
                    peer.options.connection_timeout = plan.connect_timeout();
                    peer.options.read_timeout = plan.per_try_timeout();
                    peer.options.write_timeout = plan.per_try_timeout();
                    peer
                })
            }
            None => Err(PipelineError::NoDispatchPlan {
                reason: Arc::from("missing dispatch plan in request context"),
            }),
        };

        let mapped =
            peer_result.map_err(|err| Self::reject_with_pipeline_error(&mut ctx.inner, &err));
        Box::pin(async move {
            if let Some(delay) = retry_delay
                && !delay.is_zero()
            {
                sleep(delay).await;
            }
            mapped
        })
    }

    fn upstream_request_filter<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        _session: &'life1 mut Session,
        upstream_request: &'life2 mut RequestHeader,
        ctx: &'life3 mut Self::CTX,
    ) -> Pin<Box<dyn Future<Output = pingora::Result<()>> + Send + 'async_trait>>
    where
        Self::CTX: Send + Sync,
        Self: Sync + 'async_trait,
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
    {
        let update_res = if let Some(plan) = ctx.inner.plan()
            && !plan.preserve_host()
        {
            let host_value = format_endpoint_host_header(plan.endpoint());
            upstream_request.insert_header("Host", &host_value)
        } else {
            Ok(())
        };

        Box::pin(async move { update_res })
    }

    fn upstream_response_filter<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        _session: &'life1 mut Session,
        upstream_response: &'life2 mut ResponseHeader,
        ctx: &'life3 mut Self::CTX,
    ) -> Pin<Box<dyn Future<Output = pingora::Result<()>> + Send + 'async_trait>>
    where
        Self::CTX: Send + Sync,
        Self: Sync + 'async_trait,
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
    {
        let status = upstream_response.status.as_u16();
        ctx.inner.record_upstream_status(status);
        if let (Some(req), Some(plan)) = (ctx.inner.request(), ctx.inner.plan())
            && !ctx.inner.attempt_status_reported()
        {
            self.dispatcher.on_attempt_complete(
                req,
                ctx.inner.runtime_handle(),
                plan,
                UpstreamAttemptOutcome::ResponseHeaders { status },
            );
            ctx.inner.mark_attempt_status_reported();
        }
        strip_response_hop_by_hop_headers(upstream_response);
        if let (Some(cache), Some((key, had_auth, req_no_store))) =
            (self.cache.as_ref(), ctx.cache_miss.take())
        {
            ctx.cache_write = Some(cache.prepare_response_capture(
                key,
                had_auth,
                req_no_store,
                upstream_response,
            ));
        }
        Box::pin(async { Ok(()) })
    }

    fn upstream_response_body_filter(
        &self,
        _session: &mut Session,
        body: &mut Option<bytes::Bytes>,
        end_of_stream: bool,
        ctx: &mut Self::CTX,
    ) -> pingora::Result<Option<Duration>> {
        if let Some(cache) = self.cache.as_ref()
            && let Some(ref mut pending) = ctx.cache_write
        {
            if let Some(chunk) = body.as_ref() {
                cache.capture_body_chunk(pending, chunk);
            }
            if end_of_stream && let Some(done) = ctx.cache_write.take() {
                cache.commit_response(done, true);
            }
        }
        Ok(None)
    }

    fn fail_to_connect(
        &self,
        session: &mut Session,
        _peer: &HttpPeer,
        ctx: &mut Self::CTX,
        mut e: Box<PingoraError>,
    ) -> Box<PingoraError> {
        let code = if e.etype() == &ErrorType::ConnectTimedout {
            ctx.inner
                .record_error(PipelineErrorCode::UpstreamConnectFailed);
            UpstreamAttemptFailure::Timeout
        } else {
            ctx.inner
                .record_error(PipelineErrorCode::UpstreamConnectFailed);
            UpstreamAttemptFailure::ConnectFailed
        };
        let should_retry = self.handle_attempt_failure(session, &mut ctx.inner, code);
        e.set_retry(should_retry);
        e
    }

    fn error_while_proxy(
        &self,
        _peer: &HttpPeer,
        session: &mut Session,
        mut e: Box<PingoraError>,
        ctx: &mut Self::CTX,
        _client_reused: bool,
    ) -> Box<PingoraError> {
        // Drop any partial cache write on upstream error so corrupt bodies are never stored.
        ctx.cache_write = None;
        let code = classify_pingora_error(&e);
        ctx.inner.record_error(code);
        let failure = classify_attempt_failure(&e, code);
        let should_retry = self.handle_attempt_failure(session, &mut ctx.inner, failure);
        e.set_retry(should_retry);
        e
    }

    fn fail_to_proxy<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        session: &'life1 mut Session,
        e: &'life2 PingoraError,
        ctx: &'life3 mut Self::CTX,
    ) -> Pin<Box<dyn Future<Output = FailToProxy> + Send + 'async_trait>>
    where
        Self::CTX: Send + Sync,
        Self: Sync + 'async_trait,
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
    {
        ctx.cache_write = None;
        let code = ctx
            .inner
            .recorded_error()
            .unwrap_or_else(|| classify_pingora_error(e));
        ctx.inner.record_error(code);

        let status = match e.etype() {
            ErrorType::HTTPStatus(explicit) => *explicit,
            _ => code.client_http_status().unwrap_or(0),
        };

        Box::pin(async move {
            if status > 0 && session.response_written().is_none() {
                let _ = session.respond_error(status).await;
            }
            FailToProxy {
                error_code: status,
                can_reuse_downstream: false,
            }
        })
    }

    fn request_summary(&self, _session: &Session, ctx: &Self::CTX) -> String {
        match ctx.inner.request() {
            Some(req) => format!(
                "{} {} gen={}",
                req.method(),
                req.path(),
                ctx.inner.generation()
            ),
            None => format!("unparsed-request gen={}", ctx.inner.generation()),
        }
    }

    fn logging<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        session: &'life1 mut Session,
        e: Option<&'life2 PingoraError>,
        ctx: &'life3 mut Self::CTX,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'async_trait>>
    where
        Self::CTX: Send + Sync,
        Self: Sync + 'async_trait,
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
    {
        // Safety net: discard any incomplete cache accumulator at request end.
        ctx.cache_write = None;
        let req_bytes = session
            .upstream_body_bytes_sent()
            .map_or(ctx.inner.request_body_bytes(), |n| n as u64);
        let resp_bytes =
            (session.upstream_body_bytes_received() as u64).max(ctx.inner.response_body_bytes());

        let outcome = if let Some(err) = e {
            let code = ctx
                .inner
                .recorded_error()
                .unwrap_or_else(|| classify_pingora_error(err));
            if code == PipelineErrorCode::DownstreamDisconnected {
                RequestOutcome::DownstreamCancelled {
                    request_body_bytes: req_bytes,
                    response_body_bytes: resp_bytes,
                }
            } else {
                RequestOutcome::Failed {
                    code,
                    status: session
                        .response_written()
                        .map(|resp| resp.status.as_u16())
                        .or_else(|| code.client_http_status()),
                    request_body_bytes: req_bytes,
                    response_body_bytes: resp_bytes,
                }
            }
        } else if let Some(resp) = session.response_written() {
            let status = resp.status.as_u16();
            if ctx.inner.plan().is_none() {
                RequestOutcome::EarlyResponse { status }
            } else {
                RequestOutcome::Completed {
                    status,
                    request_body_bytes: req_bytes,
                    response_body_bytes: resp_bytes,
                }
            }
        } else {
            RequestOutcome::DownstreamCancelled {
                request_body_bytes: req_bytes,
                response_body_bytes: resp_bytes,
            }
        };

        ctx.inner.finalize(outcome);
        Box::pin(async {})
    }
}

fn build_request_description(
    req: &RequestHeader,
    generation: taiz_domain::RuntimeGeneration,
) -> Result<RequestDescription, PipelineError> {
    let method =
        HttpMethod::new(req.method.as_str()).map_err(|_| PipelineError::UnsupportedRequest {
            reason: Arc::from("invalid or unsupported HTTP method"),
        })?;

    let raw_target = String::from_utf8_lossy(req.raw_path());
    if let Some(scheme) = req.uri.scheme_str()
        && !scheme.eq_ignore_ascii_case("http")
    {
        return Err(PipelineError::UnsupportedRequest {
            reason: Arc::from("only HTTP request URI scheme is supported"),
        });
    }
    if !raw_target.starts_with('/')
        && let Some((raw_scheme, _)) = raw_target.split_once("://")
        && !raw_scheme.eq_ignore_ascii_case("http")
    {
        return Err(PipelineError::UnsupportedRequest {
            reason: Arc::from("only HTTP request URI scheme is supported"),
        });
    }

    let host_header = req
        .headers
        .get("host")
        .and_then(|val| val.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let uri_authority = req.uri.authority().map(|auth| auth.as_str());
    let authority = uri_authority.or(host_header);

    let path_and_query = if raw_target.is_empty() {
        req.uri
            .path_and_query()
            .map(|pq| pq.as_str().to_string())
            .unwrap_or_else(|| "/".to_string())
    } else {
        raw_target.into_owned()
    };

    let content_length = req
        .headers
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());

    let is_chunked = req
        .headers
        .get_all("transfer-encoding")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|v| v.to_ascii_lowercase().contains("chunked"));

    let expect_continue = req
        .headers
        .get("expect")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("100-continue"));

    let metadata = HeaderMetadata {
        header_count: req.headers.len(),
        has_host: authority.is_some(),
        content_length,
        is_chunked,
        expect_continue,
        has_authorization: req.headers.contains_key("authorization")
            || req.headers.contains_key("proxy-authorization"),
        has_cookie: req.headers.contains_key("cookie"),
    };

    let body_state = if is_chunked {
        BodyStreamState::Chunked
    } else if let Some(len) = content_length
        && len > 0
    {
        BodyStreamState::FixedLength(len)
    } else {
        BodyStreamState::Empty
    };

    RequestDescription::new(
        method,
        authority,
        path_and_query,
        metadata,
        body_state,
        generation,
    )
}

fn validate_dispatch_plan(plan: &DispatchPlan) -> Result<(), PipelineError> {
    let endpoint = plan.endpoint();
    if endpoint.scheme() != Scheme::Http {
        return Err(PipelineError::UnsupportedUpstream {
            reason: Arc::from("HTTPS upstream is unsupported without an enabled TLS provider"),
        });
    }
    endpoint_to_socket_addr(endpoint).map(|_| ())
}

fn endpoint_to_socket_addr(endpoint: &UpstreamEndpoint) -> Result<SocketAddr, PipelineError> {
    let ip = match endpoint.host() {
        Host::Ipv4(v4) => IpAddr::V4(*v4),
        Host::Ipv6(v6) => IpAddr::V6(*v6),
        Host::Dns(_) => {
            return Err(PipelineError::UnsupportedUpstream {
                reason: Arc::from(
                    "DNS upstream resolution is deferred to WP-007+; provide an IP literal",
                ),
            });
        }
    };
    Ok(SocketAddr::new(ip, endpoint.port().get()))
}

fn format_endpoint_host_header(endpoint: &UpstreamEndpoint) -> String {
    match endpoint.host() {
        Host::Ipv6(v6) => format!("[{v6}]:{}", endpoint.port()),
        Host::Ipv4(_) | Host::Dns(_) => format!("{}:{}", endpoint.host(), endpoint.port()),
    }
}

fn strip_response_hop_by_hop_headers(resp: &mut ResponseHeader) {
    let mut nominated: Vec<String> = Vec::new();
    for value in resp.headers.get_all("connection") {
        if let Ok(raw) = value.to_str() {
            for token in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let lower = token.to_ascii_lowercase();
                if !matches!(lower.as_str(), "content-length" | "transfer-encoding") {
                    nominated.push(lower);
                }
            }
        }
    }

    for name in nominated {
        resp.remove_header(&name);
    }

    resp.remove_header("connection");
    resp.remove_header("keep-alive");
    resp.remove_header("proxy-connection");
    resp.remove_header("proxy-authenticate");
    resp.remove_header("proxy-authorization");
    resp.remove_header("te");
    resp.remove_header("trailer");
    if resp.status.as_u16() != 101 {
        resp.remove_header("upgrade");
    }
}

fn classify_pingora_error(err: &PingoraError) -> PipelineErrorCode {
    match err.esource() {
        ErrorSource::Downstream => match err.etype() {
            ErrorType::ReadError | ErrorType::WriteError | ErrorType::ConnectionClosed => {
                PipelineErrorCode::DownstreamDisconnected
            }
            _ => PipelineErrorCode::MalformedRequest,
        },
        ErrorSource::Upstream => match err.etype() {
            ErrorType::ConnectTimedout
            | ErrorType::ConnectRefused
            | ErrorType::ConnectNoRoute
            | ErrorType::ConnectError
            | ErrorType::ConnectProxyFailure => PipelineErrorCode::UpstreamConnectFailed,
            _ => PipelineErrorCode::UpstreamProtocolFailed,
        },
        ErrorSource::Internal | ErrorSource::Unset => PipelineErrorCode::InternalAdapterFailure,
    }
}

fn classify_attempt_failure(err: &PingoraError, code: PipelineErrorCode) -> UpstreamAttemptFailure {
    if code == PipelineErrorCode::DownstreamDisconnected {
        return UpstreamAttemptFailure::DownstreamDisconnected;
    }
    match err.etype() {
        ErrorType::ConnectTimedout | ErrorType::ReadTimedout | ErrorType::WriteTimedout => {
            UpstreamAttemptFailure::Timeout
        }
        ErrorType::ConnectRefused
        | ErrorType::ConnectNoRoute
        | ErrorType::ConnectError
        | ErrorType::ConnectProxyFailure => UpstreamAttemptFailure::ConnectFailed,
        _ => UpstreamAttemptFailure::ProtocolFailed,
    }
}

/// Private bridge signaling Pingora `Server::run` to terminate without OS signals.
struct AdapterShutdownState {
    triggered: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl AdapterShutdownState {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            triggered: AtomicBool::new(false),
            waker: Mutex::new(None),
        })
    }

    fn trigger(&self) {
        self.triggered.store(true, Ordering::Release);
        if let Ok(mut guard) = self.waker.lock()
            && let Some(waker) = guard.take()
        {
            waker.wake();
        }
    }
}

struct AdapterShutdownWatch {
    state: Arc<AdapterShutdownState>,
}

struct AdapterShutdownFuture {
    state: Arc<AdapterShutdownState>,
}

impl Future for AdapterShutdownFuture {
    type Output = ShutdownSignal;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.state.triggered.load(Ordering::Acquire) {
            return Poll::Ready(ShutdownSignal::GracefulTerminate);
        }
        if let Ok(mut guard) = self.state.waker.lock() {
            *guard = Some(cx.waker().clone());
        }
        if self.state.triggered.load(Ordering::Acquire) {
            Poll::Ready(ShutdownSignal::GracefulTerminate)
        } else {
            Poll::Pending
        }
    }
}

impl ShutdownSignalWatch for AdapterShutdownWatch {
    fn recv<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = ShutdownSignal> + Send + 'async_trait>>
    where
        Self: 'async_trait,
        'life0: 'async_trait,
    {
        Box::pin(AdapterShutdownFuture {
            state: Arc::clone(&self.state),
        })
    }
}

/// Wraps Pingora's listening HTTP proxy service to adopt the pre-bound listener FD
/// and signal exact service startup readiness.
struct SmokeServiceHost<A> {
    inner: ListeningService<A>,
    prebound: Option<(String, TcpListener)>,
    service_started_tx: Option<mpsc::SyncSender<()>>,
}

impl<A> SmokeServiceHost<A> {
    fn new(
        inner: ListeningService<A>,
        bind_key: String,
        listener: TcpListener,
        service_started_tx: mpsc::SyncSender<()>,
    ) -> Self {
        Self {
            inner,
            prebound: Some((bind_key, listener)),
            service_started_tx: Some(service_started_tx),
        }
    }
}

impl<A> ServiceWithDependents for SmokeServiceHost<A>
where
    A: pingora::apps::ServerApp + Send + Sync + 'static,
{
    fn start_service<'life0, 'async_trait>(
        &'life0 mut self,
        fds: Option<ListenFds>,
        shutdown: pingora::server::ShutdownWatch,
        listeners_per_fd: usize,
        ready_notifier: ServiceReadyNotifier,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'async_trait>>
    where
        Self: 'async_trait,
        'life0: 'async_trait,
    {
        if let Some((bind_key, listener)) = self.prebound.take() {
            if let Some(fds_arc) = fds.as_ref() {
                fds_arc.lock().add(bind_key, listener.into_raw_fd());
            } else {
                drop(listener);
            }
        }
        let tx = self.service_started_tx.take();
        let fut = pingora::services::Service::start_service(
            &mut self.inner,
            fds,
            shutdown,
            listeners_per_fd,
        );
        Box::pin(async move {
            ready_notifier.notify_ready();
            if let Some(sender) = tx {
                let _ = sender.try_send(());
            }
            fut.await;
        })
    }

    fn name(&self) -> &str {
        pingora::services::Service::name(&self.inner)
    }

    fn threads(&self) -> Option<usize> {
        pingora::services::Service::threads(&self.inner)
    }

    fn listen_addresses(&self) -> Option<Vec<String>> {
        pingora::services::Service::listen_addresses(&self.inner)
    }
}

struct RunningOwner {
    bound_addr: SocketAddr,
    shutdown: Arc<AdapterShutdownState>,
    terminated_rx: mpsc::Receiver<Result<(), String>>,
    join_handle: Option<JoinHandle<()>>,
}

/// Product-owned Pingora engine adapter implementing [`ProxyEngine`].
///
/// Hosts either the WP-005 smoke proxy (`PingoraEngine::new`) or the WP-006
/// HTTP/1.1 request/response pipeline (`PingoraEngine::with_pipeline`) inside
/// a dedicated Pingora owner thread.
pub struct PingoraEngine {
    config: PingoraConfig,
    descriptor: EngineDescriptor,
    capabilities: CapabilitySet,
    state: EngineState,
    wiring: EngineWiring,
    prepared: Option<PreparedMode>,
    running: Option<RunningOwner>,
}

impl PingoraEngine {
    /// Constructs a new [`PingoraEngine`] in WP-005 smoke-target mode (`EngineState::Created`).
    pub fn new(config: PingoraConfig) -> Result<Self, EngineError> {
        Self::build(config, EngineWiring::SmokeOnly)
    }

    /// Constructs a new [`PingoraEngine`] wired to the WP-006 HTTP/1.1 pipeline.
    ///
    /// Snapshot publication remains exclusively owned by `store` (WP-003); each
    /// incoming request acquires one [`RuntimeHandle`] from `store` at admission.
    pub fn with_pipeline(
        config: PingoraConfig,
        store: RuntimeStore,
        dispatcher: Arc<dyn RequestDispatcher>,
        observer: Option<Arc<dyn PipelineObserver>>,
    ) -> Result<Self, EngineError> {
        Self::build(
            config,
            EngineWiring::Pipeline {
                store,
                dispatcher,
                observer,
                cache: None,
            },
        )
    }

    /// Attaches an optional [`TaizCacheRuntime`] to a pipeline-mode [`PingoraEngine`].
    ///
    /// When absent (the default), proxy behavior is completely unchanged with zero cache overhead.
    #[must_use]
    pub fn with_cache(mut self, cache: Arc<TaizCacheRuntime>) -> Self {
        if let EngineWiring::Pipeline { cache: slot, .. } = &mut self.wiring {
            *slot = Some(cache);
        }
        self
    }

    fn build(config: PingoraConfig, wiring: EngineWiring) -> Result<Self, EngineError> {
        let id = EngineId::new(PINGORA_ENGINE_ID)?;
        let descriptor = EngineDescriptor::new(
            id,
            "Cloudflare Pingora Adapter",
            Some(PINGORA_VERSION),
            Some(env!("CARGO_PKG_VERSION")),
        )?;

        // Conservative, evidence-based capability declarations:
        // HTTP/1.1 is supported and tested; all other capabilities remain Unsupported.
        let capabilities =
            CapabilitySet::new().with(Capability::Http11, CapabilitySupport::Supported);

        Ok(Self {
            config,
            descriptor,
            capabilities,
            state: EngineState::Created,
            wiring,
            prepared: None,
            running: None,
        })
    }

    /// Returns the actual bound listener address while running.
    #[must_use]
    pub fn bound_listen_addr(&self) -> Option<SocketAddr> {
        self.running.as_ref().map(|r| r.bound_addr)
    }

    fn validate_listener_policy(&self) -> Result<(), EngineError> {
        if !self.config.allow_non_loopback_listener()
            && !self.config.listen_addr().ip().is_loopback()
        {
            return Err(EngineError::PreparationFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from(
                    "configuration requires a loopback listener address unless non-loopback is explicitly allowed",
                ),
            });
        }
        Ok(())
    }

    fn extract_smoke_target(&self, handle: &RuntimeHandle) -> Result<PreparedMode, EngineError> {
        self.validate_listener_policy()?;

        let snapshot = handle.snapshot();
        let Some(group) = snapshot.upstream_groups().next() else {
            return Err(EngineError::PreparationFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from("snapshot must contain at least one upstream group"),
            });
        };

        let Some(backend) = group.backends().first() else {
            return Err(EngineError::PreparationFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from("upstream group contains no backends"),
            });
        };

        let endpoint = backend.endpoint();
        if endpoint.scheme() != Scheme::Http {
            return Err(EngineError::PreparationFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from(
                    "HTTPS upstream requires a TLS provider, which is not enabled in WP-005",
                ),
            });
        }

        let ip = match endpoint.host() {
            Host::Ipv4(v4) => IpAddr::V4(*v4),
            Host::Ipv6(v6) => IpAddr::V6(*v6),
            Host::Dns(_) => {
                return Err(EngineError::PreparationFailed {
                    engine_id: self.descriptor.id().clone(),
                    message: Arc::from(
                        "WP-005 smoke adapter requires an IP literal upstream host; DNS resolution is deferred",
                    ),
                });
            }
        };

        Ok(PreparedMode::SmokeTarget {
            _handle: handle.clone(),
            upstream_addr: SocketAddr::new(ip, endpoint.port().get()),
        })
    }

    fn stop_running_owner(&mut self, timeout: Duration) -> Result<(), EngineError> {
        let Some(mut running) = self.running.take() else {
            return Ok(());
        };

        running.shutdown.trigger();
        match running.terminated_rx.recv_timeout(timeout) {
            Ok(Ok(())) => {
                if let Some(handle) = running.join_handle.take()
                    && handle.join().is_err()
                {
                    self.state = EngineState::Failed;
                    return Err(EngineError::ShutdownFailed {
                        engine_id: self.descriptor.id().clone(),
                        message: Arc::from("Pingora owner thread panicked during shutdown"),
                    });
                }
                self.state = EngineState::Stopped;
                Ok(())
            }
            Ok(Err(msg)) => {
                if let Some(handle) = running.join_handle.take() {
                    let _ = handle.join();
                }
                self.state = EngineState::Failed;
                Err(EngineError::ShutdownFailed {
                    engine_id: self.descriptor.id().clone(),
                    message: Arc::from(msg),
                })
            }
            Err(_) => {
                self.state = EngineState::Failed;
                Err(EngineError::ShutdownFailed {
                    engine_id: self.descriptor.id().clone(),
                    message: Arc::from("timed out waiting for Pingora server to terminate"),
                })
            }
        }
    }
}

impl Drop for PingoraEngine {
    fn drop(&mut self) {
        if self.running.is_some() {
            let timeout = self.config.shutdown_timeout();
            let _ = self.stop_running_owner(timeout);
        }
    }
}

impl ProxyEngine for PingoraEngine {
    fn descriptor(&self) -> &EngineDescriptor {
        &self.descriptor
    }

    fn capabilities(&self) -> &CapabilitySet {
        &self.capabilities
    }

    fn state(&self) -> EngineState {
        self.state
    }

    fn prepare(&mut self, handle: RuntimeHandle) -> Result<(), EngineError> {
        if self.state != EngineState::Created {
            return Err(EngineError::InvalidLifecycleTransition {
                from: self.state,
                action: EngineAction::Prepare,
            });
        }

        let prepared_result = match &self.wiring {
            EngineWiring::SmokeOnly => self.extract_smoke_target(&handle),
            EngineWiring::Pipeline {
                store,
                dispatcher,
                observer,
                cache,
            } => self
                .validate_listener_policy()
                .map(|()| PreparedMode::Pipeline {
                    _baseline_handle: handle,
                    store: store.clone(),
                    dispatcher: Arc::clone(dispatcher),
                    observer: observer.clone(),
                    cache: cache.clone(),
                }),
        };

        match prepared_result {
            Ok(prepared) => {
                self.prepared = Some(prepared);
                self.state = EngineState::Prepared;
                Ok(())
            }
            Err(err) => {
                self.state = EngineState::Failed;
                Err(err)
            }
        }
    }

    fn start(&mut self) -> Result<(), EngineError> {
        if self.state != EngineState::Prepared {
            return Err(EngineError::InvalidLifecycleTransition {
                from: self.state,
                action: EngineAction::Start,
            });
        }

        let Some(prepared) = self.prepared.as_ref() else {
            self.state = EngineState::Failed;
            return Err(EngineError::StartFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from("missing prepared engine state"),
            });
        };

        let std_listener = match TcpListener::bind(self.config.listen_addr()) {
            Ok(listener) => listener,
            Err(err) => {
                self.state = EngineState::Failed;
                return Err(EngineError::StartFailed {
                    engine_id: self.descriptor.id().clone(),
                    message: Arc::from(format!("failed to bind listener: {err}")),
                });
            }
        };

        if let Err(err) = std_listener.set_nonblocking(true) {
            self.state = EngineState::Failed;
            return Err(EngineError::StartFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from(format!("failed to configure non-blocking listener: {err}")),
            });
        }

        let bound_addr = match std_listener.local_addr() {
            Ok(addr) => addr,
            Err(err) => {
                self.state = EngineState::Failed;
                return Err(EngineError::StartFailed {
                    engine_id: self.descriptor.id().clone(),
                    message: Arc::from(format!("failed to query bound listener address: {err}")),
                });
            }
        };

        // Hard safety ceiling for Pingora's retry loop; unless `RequestDispatcher::plan_retry`
        // explicitly authorizes a safe pre-commit failover, `set_retry(false)` stops on attempt 1.
        let server_conf = ServerConf {
            daemon: false,
            threads: self.config.worker_threads().get(),
            grace_period_seconds: Some(0),
            graceful_shutdown_timeout_seconds: Some(1),
            max_retries: 16,
            ..ServerConf::default()
        };

        let mut server = Server::new_with_opt_and_conf(None, server_conf);
        server.bootstrap();

        let bind_key = bound_addr.to_string();
        let (service_started_tx, service_started_rx) = mpsc::sync_channel(1);

        match prepared {
            PreparedMode::SmokeTarget { upstream_addr, .. } => {
                let mut proxy_service = http_proxy_service(
                    &server.configuration,
                    SmokeProxy {
                        upstream_addr: *upstream_addr,
                    },
                );
                proxy_service.threads = Some(self.config.worker_threads().get());
                proxy_service.add_tcp(&bind_key);
                let wrapped = SmokeServiceHost::new(
                    proxy_service,
                    bind_key,
                    std_listener,
                    service_started_tx,
                );
                server.add_service(wrapped);
            }
            PreparedMode::Pipeline {
                store,
                dispatcher,
                observer,
                cache,
                ..
            } => {
                let mut proxy_service = http_proxy_service(
                    &server.configuration,
                    PipelineProxy {
                        store: store.clone(),
                        dispatcher: Arc::clone(dispatcher),
                        observer: observer.clone(),
                        cache: cache.clone(),
                    },
                );
                proxy_service.threads = Some(self.config.worker_threads().get());
                proxy_service.add_tcp(&bind_key);
                let wrapped = SmokeServiceHost::new(
                    proxy_service,
                    bind_key,
                    std_listener,
                    service_started_tx,
                );
                server.add_service(wrapped);
            }
        }

        let mut phase_rx = server.watch_execution_phase();
        let shutdown_state = AdapterShutdownState::new();
        let shutdown_watch = Box::new(AdapterShutdownWatch {
            state: Arc::clone(&shutdown_state),
        });
        let (terminated_tx, terminated_rx) = mpsc::sync_channel(1);

        let join_result = thread::Builder::new()
            .name("taiz-pingora-owner".to_string())
            .spawn(move || {
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                    server.run(RunArgs {
                        shutdown_signal: shutdown_watch,
                    });
                }));
                let outcome = match res {
                    Ok(()) => Ok(()),
                    Err(_) => Err("Pingora server owner thread panicked".to_string()),
                };
                let _ = terminated_tx.send(outcome);
            });

        let join_handle = match join_result {
            Ok(h) => h,
            Err(err) => {
                self.state = EngineState::Failed;
                return Err(EngineError::StartFailed {
                    engine_id: self.descriptor.id().clone(),
                    message: Arc::from(format!("failed to spawn Pingora owner thread: {err}")),
                });
            }
        };

        let deadline = Instant::now() + self.config.startup_timeout();
        let mut service_started = false;
        let mut phase_running = false;

        while Instant::now() < deadline {
            if !service_started && service_started_rx.try_recv().is_ok() {
                service_started = true;
            }
            while let Ok(phase) = phase_rx.try_recv() {
                if matches!(phase, ExecutionPhase::Running) {
                    phase_running = true;
                }
            }
            if service_started && phase_running {
                self.running = Some(RunningOwner {
                    bound_addr,
                    shutdown: shutdown_state,
                    terminated_rx,
                    join_handle: Some(join_handle),
                });
                self.state = EngineState::Running;
                return Ok(());
            }

            if let Ok(outcome) = terminated_rx.try_recv() {
                let _ = join_handle.join();
                self.state = EngineState::Failed;
                let msg = match outcome {
                    Ok(()) => "Pingora server terminated before reaching Running state".to_string(),
                    Err(e) => e,
                };
                return Err(EngineError::StartFailed {
                    engine_id: self.descriptor.id().clone(),
                    message: Arc::from(msg),
                });
            }

            thread::sleep(Duration::from_millis(5));
        }

        shutdown_state.trigger();
        let _ = terminated_rx.recv_timeout(self.config.shutdown_timeout());
        let _ = join_handle.join();
        self.state = EngineState::Failed;
        Err(EngineError::StartFailed {
            engine_id: self.descriptor.id().clone(),
            message: Arc::from("timed out waiting for Pingora server readiness"),
        })
    }

    fn request_shutdown(&mut self) -> Result<ShutdownReceipt, EngineError> {
        match self.state {
            EngineState::Running => {
                let timeout = self.config.shutdown_timeout();
                self.stop_running_owner(timeout)?;
                Ok(ShutdownReceipt::new(EngineState::Stopped, false, false))
            }
            EngineState::ShutdownRequested | EngineState::Stopped => {
                Ok(ShutdownReceipt::new(self.state, false, true))
            }
            other => Err(EngineError::InvalidLifecycleTransition {
                from: other,
                action: EngineAction::RequestShutdown,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::{AdapterShutdownState, EngineWiring, PingoraConfig, PingoraEngine, RunningOwner};
    use crate::engine::{EngineError, EngineState, ProxyEngine};

    #[test]
    fn owner_thread_panic_propagates_to_shutdown_failure() -> Result<(), Box<dyn Error>> {
        let mut engine = PingoraEngine::build(PingoraConfig::loopback(0), EngineWiring::SmokeOnly)?;
        let shutdown = AdapterShutdownState::new();
        let (tx, rx) = mpsc::sync_channel(1);
        let shutdown_clone = std::sync::Arc::clone(&shutdown);

        let join_handle = thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                while !shutdown_clone
                    .triggered
                    .load(std::sync::atomic::Ordering::Acquire)
                {
                    thread::sleep(Duration::from_millis(2));
                }
                panic!("simulated owner thread panic");
            }));
            let outcome = match res {
                Ok(()) => Ok(()),
                Err(_) => Err("Pingora server owner thread panicked".to_string()),
            };
            let _ = tx.send(outcome);
        });

        engine.state = EngineState::Running;
        engine.running = Some(RunningOwner {
            bound_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            shutdown,
            terminated_rx: rx,
            join_handle: Some(join_handle),
        });

        let err = match engine.request_shutdown() {
            Ok(_) => return Err("expected ShutdownFailed on panicked owner thread".into()),
            Err(err) => err,
        };
        assert!(matches!(err, EngineError::ShutdownFailed { .. }));
        assert_eq!(engine.state(), EngineState::Failed);
        assert_eq!(engine.bound_listen_addr(), None);

        Ok(())
    }
}
