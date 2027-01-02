//! Adapter bridging `taiz-cache` into the Pingora `ProxyHttp` pipeline (`WP-014`, `WP-015`).
//!
//! Keeps all Pingora types encapsulated here while reusing `taiz-cache`'s engine-neutral
//! key builder, RFC 9111/5861 policy engine, bounded store, and redacted metrics.

use std::sync::Arc;
use std::time::Instant;

use bytes::{Bytes, BytesMut};
use http::{HeaderMap, HeaderName, HeaderValue};
use pingora::http::{RequestHeader, ResponseHeader};
use taiz_cache::{
    CacheBypassReason, CacheClock, CacheDecision, CacheEntry, CacheKey, CacheKeyParts, CacheLookup,
    CacheMetrics, CachePolicy, CacheStore, RequestCacheInput, ResponseCacheInput, SystemCacheClock,
    evaluate_lookup_decision, evaluate_request_policy, evaluate_response_storage,
};
use taiz_observability::{CacheOperation, CacheTier};

/// Engine-neutral runtime handle attaching a [`CacheStore`] and [`CachePolicy`] to `PipelineProxy`.
pub struct TaizCacheRuntime {
    store: Arc<dyn CacheStore>,
    policy: CachePolicy,
    clock: Arc<dyn CacheClock>,
    metrics: Arc<CacheMetrics>,
    namespace: String,
}

/// Per-request state carried between Pingora request and response hooks.
#[derive(Debug)]
pub struct PendingCacheWrite {
    /// Opaque cache key computed at lookup time.
    pub key: CacheKey,
    /// Whether the original request carried `Authorization`.
    pub request_had_authorization: bool,
    /// Whether the original request carried `Cache-Control: no-store`.
    pub request_no_store: bool,
    /// Upstream status code captured in `upstream_response_filter`.
    pub status: u16,
    /// Snapshot of upstream response headers captured in `upstream_response_filter`.
    pub headers: HeaderMap,
    /// Bounded body accumulator (`None` when exceeded `max_object_bytes` or aborted).
    pub body: Option<BytesMut>,
}

/// Result of evaluating an inbound request against [`TaizCacheRuntime`].
pub enum CacheAdapterLookup {
    /// Serve fresh cached response directly without contacting upstream.
    Hit {
        /// Cached HTTP status code.
        status: u16,
        /// Safe stored response headers.
        headers: Vec<(String, String)>,
        /// Response body (`empty` for `HEAD`).
        body: Bytes,
        /// Computed RFC 9111 `Age` header value.
        age_secs: u64,
        /// Header value for `X-Taiz-Cache` (`"HIT"` or `"STALE"`).
        cache_status_header: &'static str,
    },
    /// Serve `304 Not Modified` directly using stored validator.
    NotModified {
        /// Stored validator/cache headers.
        headers: Vec<(String, String)>,
        /// Computed `Age` header value.
        age_secs: u64,
    },
    /// Forward request upstream; caller should buffer up to `max_object_bytes` to store on EOF.
    Miss {
        /// Computed cache key.
        key: CacheKey,
        /// Whether request carried `Authorization`.
        request_had_authorization: bool,
        /// Whether request carried `Cache-Control: no-store`.
        request_no_store: bool,
    },
    /// Bypass cache completely (policy or fail-open provider error).
    Bypass,
}

impl TaizCacheRuntime {
    /// Creates a new cache runtime using [`SystemCacheClock`].
    #[must_use]
    pub fn new(
        store: Arc<dyn CacheStore>,
        policy: CachePolicy,
        metrics: Arc<CacheMetrics>,
        namespace: impl Into<String>,
    ) -> Arc<Self> {
        Self::with_clock(
            store,
            policy,
            Arc::new(SystemCacheClock),
            metrics,
            namespace,
        )
    }

    /// Creates a new cache runtime with an injectable [`CacheClock`] (for deterministic tests).
    #[must_use]
    pub fn with_clock(
        store: Arc<dyn CacheStore>,
        policy: CachePolicy,
        clock: Arc<dyn CacheClock>,
        metrics: Arc<CacheMetrics>,
        namespace: impl Into<String>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            policy,
            clock,
            metrics,
            namespace: namespace.into(),
        })
    }

    /// Returns the active [`CacheMetrics`] handle.
    #[must_use]
    pub fn metrics(&self) -> &Arc<CacheMetrics> {
        &self.metrics
    }

    /// Returns the active [`CachePolicy`].
    #[must_use]
    pub const fn policy(&self) -> &CachePolicy {
        &self.policy
    }

    /// Evaluates an inbound Pingora [`RequestHeader`] against policy and L1/tiered store.
    ///
    /// Fails open to [`CacheAdapterLookup::Bypass`] on any store error or invalid key.
    pub fn lookup_request(&self, req_header: &RequestHeader) -> CacheAdapterLookup {
        let method = req_header.method.as_str();
        let target = req_header
            .uri
            .path_and_query()
            .map_or("/", http::uri::PathAndQuery::as_str);
        let path = req_header.uri.path();
        let headers = convert_headers(&req_header.headers);

        let input = RequestCacheInput {
            method,
            path,
            headers: &headers,
        };
        if let Some(reason) = evaluate_request_policy(&self.policy, &input) {
            self.metrics.record(
                CacheTier::L1Memory,
                CacheOperation::Bypass,
                Default::default(),
            );
            tracing::trace!(reason = reason.as_str(), "cache request bypassed");
            return CacheAdapterLookup::Bypass;
        }

        let authority = headers
            .get(http::header::HOST)
            .and_then(|v| v.to_str().ok())
            .or_else(|| req_header.uri.authority().map(http::uri::Authority::as_str))
            .unwrap_or("localhost");
        let scheme = req_header.uri.scheme_str().unwrap_or("http");
        let parts = CacheKeyParts::new(scheme, authority, method, target)
            .with_namespace(self.namespace.clone());
        let Ok(key) = CacheKey::from_parts(&parts) else {
            self.metrics.record(
                CacheTier::L1Memory,
                CacheOperation::Bypass,
                Default::default(),
            );
            return CacheAdapterLookup::Bypass;
        };

        let request_had_authorization = headers.contains_key(http::header::AUTHORIZATION);
        let request_no_store = taiz_cache::CacheControl::from_headers(&headers).no_store;

        let t0 = Instant::now();
        let lookup = match self.store.get(&key) {
            Ok(l) => l,
            Err(err) => {
                // Fail open: never let a cache error break request forwarding.
                self.metrics.record(
                    CacheTier::L1Memory,
                    CacheOperation::ProviderError,
                    t0.elapsed(),
                );
                tracing::warn!(
                    error_code = err.code.as_str(),
                    "cache lookup failed; failing open to upstream"
                );
                return CacheAdapterLookup::Bypass;
            }
        };

        let CacheLookup::Found(entry) = lookup else {
            self.metrics
                .record(CacheTier::L1Memory, CacheOperation::Miss, t0.elapsed());
            return CacheAdapterLookup::Miss {
                key,
                request_had_authorization,
                request_no_store,
            };
        };

        let now = self.clock.now_unix_secs();
        match evaluate_lookup_decision(&self.policy, &input, entry, now) {
            CacheDecision::Hit { entry, age_secs } => {
                self.metrics
                    .record(CacheTier::L1Memory, CacheOperation::Hit, t0.elapsed());
                let is_head = method.eq_ignore_ascii_case("HEAD");
                let body = if is_head { Bytes::new() } else { entry.body };
                self.metrics.record_bytes_served(body.len() as u64);
                CacheAdapterLookup::Hit {
                    status: entry.metadata.status,
                    headers: entry.metadata.headers,
                    body,
                    age_secs,
                    cache_status_header: "HIT",
                }
            }
            CacheDecision::Stale {
                entry, age_secs, ..
            } => {
                self.metrics.record(
                    CacheTier::L1Memory,
                    CacheOperation::StaleServed,
                    t0.elapsed(),
                );
                let is_head = method.eq_ignore_ascii_case("HEAD");
                let body = if is_head { Bytes::new() } else { entry.body };
                self.metrics.record_bytes_served(body.len() as u64);
                CacheAdapterLookup::Hit {
                    status: entry.metadata.status,
                    headers: entry.metadata.headers,
                    body,
                    age_secs,
                    cache_status_header: "STALE",
                }
            }
            CacheDecision::NotModified { entry, age_secs } => {
                self.metrics.record(
                    CacheTier::L1Memory,
                    CacheOperation::Revalidate,
                    t0.elapsed(),
                );
                CacheAdapterLookup::NotModified {
                    headers: entry.metadata.headers,
                    age_secs,
                }
            }
            CacheDecision::Miss { .. } | CacheDecision::Bypass(_) => {
                self.metrics
                    .record(CacheTier::L1Memory, CacheOperation::Miss, t0.elapsed());
                CacheAdapterLookup::Miss {
                    key,
                    request_had_authorization,
                    request_no_store,
                }
            }
            CacheDecision::Store | CacheDecision::NotStorable(_) => CacheAdapterLookup::Bypass,
        }
    }

    /// Initializes a bounded [`PendingCacheWrite`] from upstream response headers.
    pub fn prepare_response_capture(
        &self,
        key: CacheKey,
        request_had_authorization: bool,
        request_no_store: bool,
        resp_header: &ResponseHeader,
    ) -> PendingCacheWrite {
        let headers = convert_headers(&resp_header.headers);
        PendingCacheWrite {
            key,
            request_had_authorization,
            request_no_store,
            status: resp_header.status.as_u16(),
            headers,
            body: Some(BytesMut::new()),
        }
    }

    /// Appends a streamed body chunk up to `max_object_bytes`. Drops accumulator on overflow.
    pub fn capture_body_chunk(&self, pending: &mut PendingCacheWrite, chunk: &[u8]) {
        let Some(ref mut buf) = pending.body else {
            return;
        };
        if buf.len().saturating_add(chunk.len()) > self.policy.max_object_bytes {
            pending.body = None;
            return;
        }
        buf.extend_from_slice(chunk);
    }

    /// Validates and commits a completed upstream response into the backing store.
    ///
    /// Silently skips non-storable responses and fails open on store errors.
    pub fn commit_response(&self, pending: PendingCacheWrite, body_complete: bool) {
        let Some(buf) = pending.body else {
            return;
        };
        let body = buf.freeze();
        let resp_input = ResponseCacheInput {
            status: pending.status,
            headers: &pending.headers,
            request_had_authorization: pending.request_had_authorization,
            request_no_store: pending.request_no_store,
            body_len: body.len(),
            body_complete,
            namespace: &self.namespace,
        };
        let now = self.clock.now_unix_secs();
        let metadata = match evaluate_response_storage(&self.policy, &resp_input, now) {
            Ok(m) => m,
            Err(reason) => {
                tracing::trace!(reason = reason.as_str(), "response not storable");
                return;
            }
        };

        let body_len = body.len() as u64;
        let entry = CacheEntry::new(metadata, body);
        let t0 = Instant::now();
        match self.store.put(pending.key, entry) {
            Ok(()) => {
                self.metrics
                    .record(CacheTier::L1Memory, CacheOperation::Write, t0.elapsed());
                self.metrics.record_bytes_stored(body_len);
            }
            Err(err) => {
                self.metrics.record(
                    CacheTier::L1Memory,
                    CacheOperation::ProviderError,
                    t0.elapsed(),
                );
                tracing::warn!(
                    error_code = err.code.as_str(),
                    "cache store write failed; continuing without caching"
                );
            }
        }
    }
}

/// Converts Pingora's `http::HeaderMap` into a cloned `http::HeaderMap` (handles same-version
/// or cross-version `http` crates cleanly).
fn convert_headers(src: &HeaderMap) -> HeaderMap {
    let mut out = HeaderMap::with_capacity(src.len());
    for (name, val) in src {
        if let (Ok(hname), Ok(hval)) = (
            HeaderName::from_bytes(name.as_str().as_bytes()),
            HeaderValue::from_bytes(val.as_bytes()),
        ) {
            out.append(hname, hval);
        }
    }
    out
}

/// Writes a cached HTTP response directly to a Pingora session.
pub async fn write_cached_response(
    session: &mut pingora::prelude::Session,
    status: u16,
    headers: &[(String, String)],
    body: Bytes,
    age_secs: u64,
    cache_status_header: &'static str,
) -> pingora::Result<()> {
    let mut resp = ResponseHeader::build(status, Some(headers.len() + 3))?;
    for (name, val) in headers {
        if name.eq_ignore_ascii_case("content-length") || name.eq_ignore_ascii_case("age") {
            continue;
        }
        let _ = resp.append_header(name.clone(), val.as_str());
    }
    let _ = resp.insert_header("Content-Length", body.len().to_string());
    let _ = resp.insert_header("Age", age_secs.to_string());
    let _ = resp.insert_header("X-Taiz-Cache", cache_status_header);
    session
        .write_response_header(Box::new(resp), body.is_empty())
        .await?;
    if !body.is_empty() {
        session.write_response_body(Some(body), true).await?;
    }
    Ok(())
}

/// Helper to keep `CacheBypassReason` referenced cleanly if unused in feature subsets.
#[allow(dead_code)]
const _UNUSED_REASON_CHECK: CacheBypassReason = CacheBypassReason::Disabled;
