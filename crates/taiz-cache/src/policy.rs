//! HTTP cache eligibility, RFC 9111/5861 decision engine, and safe bypass rules (`WP-014`).

use std::collections::BTreeSet;

use http::HeaderMap;

use crate::entry::CacheEntry;
use crate::eviction::EvictionPolicy;
use crate::lookup::CacheDecision;
use crate::metadata::{
    CacheControl, CacheMetadata, CacheValidators, FreshnessState, compute_freshness_lifetime_secs,
    parse_vary_headers,
};

/// Typed reason a request bypassed cache lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CacheBypassReason {
    /// Cache feature is disabled.
    Disabled,
    /// HTTP method is not cacheable (only `GET`/`HEAD` by default).
    UnsafeMethod,
    /// Request carried `Cache-Control: no-store`.
    RequestNoStore,
    /// Request carried `Cache-Control: no-cache` (must revalidate with upstream).
    RequestNoCache,
    /// Request carried `Authorization` header (shared cache safety).
    AuthorizationPresent,
    /// Request carried `Cookie` header (shared cache safety).
    CookiePresent,
    /// Request carried `Range` header (partial responses not cached in v1).
    RangeRequest,
    /// Request matched an excluded path prefix.
    ExcludedPath,
    /// Cache provider encountered an error; failing open to upstream.
    ProviderError,
}

impl CacheBypassReason {
    /// Returns a bounded lowercase metric label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::UnsafeMethod => "unsafe_method",
            Self::RequestNoStore => "request_no_store",
            Self::RequestNoCache => "request_no_cache",
            Self::AuthorizationPresent => "authorization_present",
            Self::CookiePresent => "cookie_present",
            Self::RangeRequest => "range_request",
            Self::ExcludedPath => "excluded_path",
            Self::ProviderError => "provider_error",
        }
    }
}

/// Typed reason an upstream response was not stored in cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotStorableReason {
    /// Cache feature is disabled.
    Disabled,
    /// Response carried `Cache-Control: no-store`.
    NoStore,
    /// Response carried `Cache-Control: private` (never cached in shared cache).
    Private,
    /// Response status code is not allowed by policy.
    StatusNotCacheable,
    /// Response carried `Vary: *` (unmatchable variant).
    VaryStar,
    /// Response carried `Set-Cookie` (session leakage prevention).
    SetCookiePresent,
    /// Response is partial (`206`) or carried `Content-Range`.
    PartialResponse,
    /// Response body exceeded configured `max_object_bytes`.
    OversizedBody,
    /// Upstream response was incomplete or aborted before EOF.
    IncompleteBody,
    /// Computed freshness lifetime was zero and no validator allowed revalidation.
    ZeroFreshness,
    /// Request had `Authorization` and response did not explicitly allow shared caching.
    AuthorizationNotShared,
}

impl NotStorableReason {
    /// Returns a bounded lowercase metric label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::NoStore => "no_store",
            Self::Private => "private",
            Self::StatusNotCacheable => "status_not_cacheable",
            Self::VaryStar => "vary_star",
            Self::SetCookiePresent => "set_cookie_present",
            Self::PartialResponse => "partial_response",
            Self::OversizedBody => "oversized_body",
            Self::IncompleteBody => "incomplete_body",
            Self::ZeroFreshness => "zero_freshness",
            Self::AuthorizationNotShared => "authorization_not_shared",
        }
    }
}

/// Cache policy controlling eligibility, TTL clamps, and stale behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachePolicy {
    /// Enables cache lookup and storage.
    pub enabled: bool,
    /// Maximum object body size (bytes) accepted for storage.
    pub max_object_bytes: usize,
    /// Default TTL applied when upstream omits `s-maxage`, `max-age`, and `Expires`.
    pub default_ttl_secs: u64,
    /// Hard ceiling clamping upstream TTL values.
    pub max_ttl_secs: u64,
    /// Allowed cacheable HTTP methods (uppercase).
    pub cacheable_methods: BTreeSet<String>,
    /// Allowed cacheable HTTP status codes.
    pub cacheable_statuses: BTreeSet<u16>,
    /// Path prefixes excluded from caching.
    pub excluded_path_prefixes: Vec<String>,
    /// Allow `stale-while-revalidate` serving when permitted by response directives.
    pub allow_stale_while_revalidate: bool,
    /// Allow `stale-if-error` serving when permitted by response directives.
    pub allow_stale_if_error: bool,
    /// Reject caching responses carrying `Set-Cookie` (secure default: `true`).
    pub bypass_set_cookie: bool,
    /// Reject caching requests carrying `Cookie` (secure default: `true`).
    pub bypass_cookie: bool,
    /// Reject caching requests carrying `Authorization` (secure default: `true`).
    pub bypass_authorization: bool,
    /// Eviction policy.
    pub eviction_policy: EvictionPolicy,
}

impl Default for CachePolicy {
    fn default() -> Self {
        let mut cacheable_methods = BTreeSet::new();
        cacheable_methods.insert("GET".to_owned());
        cacheable_methods.insert("HEAD".to_owned());

        let mut cacheable_statuses = BTreeSet::new();
        for status in [200, 203, 204, 300, 301, 308, 404, 410] {
            cacheable_statuses.insert(status);
        }

        Self {
            enabled: false,
            max_object_bytes: 1024 * 1024, // 1 MiB
            default_ttl_secs: 0,
            max_ttl_secs: 3600,
            cacheable_methods,
            cacheable_statuses,
            excluded_path_prefixes: Vec::new(),
            allow_stale_while_revalidate: true,
            allow_stale_if_error: true,
            bypass_set_cookie: true,
            bypass_cookie: true,
            bypass_authorization: true,
            eviction_policy: EvictionPolicy::Lru,
        }
    }
}

/// Engine-neutral view of an inbound HTTP request for cache policy evaluation.
#[derive(Debug, Clone)]
pub struct RequestCacheInput<'a> {
    /// HTTP method (`"GET"`, `"HEAD"`, ...).
    pub method: &'a str,
    /// Request path (without query string for prefix exclusion checks).
    pub path: &'a str,
    /// Request headers.
    pub headers: &'a HeaderMap,
}

/// Engine-neutral view of an upstream HTTP response for cache storage evaluation.
#[derive(Debug, Clone)]
pub struct ResponseCacheInput<'a> {
    /// HTTP status code.
    pub status: u16,
    /// Response headers.
    pub headers: &'a HeaderMap,
    /// Whether the original request carried an `Authorization` header.
    pub request_had_authorization: bool,
    /// Whether the original request carried `Cache-Control: no-store`.
    pub request_no_store: bool,
    /// Body length in bytes.
    pub body_len: usize,
    /// True only when full body reached EOF cleanly with no transport error.
    pub body_complete: bool,
    /// Namespace isolating tenants/config versions.
    pub namespace: &'a str,
}

/// Evaluates whether an inbound request is eligible to query the cache.
#[must_use]
pub fn evaluate_request_policy(
    policy: &CachePolicy,
    req: &RequestCacheInput<'_>,
) -> Option<CacheBypassReason> {
    if !policy.enabled {
        return Some(CacheBypassReason::Disabled);
    }
    if !policy
        .cacheable_methods
        .contains(&req.method.to_ascii_uppercase())
    {
        return Some(CacheBypassReason::UnsafeMethod);
    }
    if policy
        .excluded_path_prefixes
        .iter()
        .any(|prefix| !prefix.is_empty() && req.path.starts_with(prefix))
    {
        return Some(CacheBypassReason::ExcludedPath);
    }
    if req.headers.contains_key(http::header::RANGE) {
        return Some(CacheBypassReason::RangeRequest);
    }
    if policy.bypass_authorization && req.headers.contains_key(http::header::AUTHORIZATION) {
        return Some(CacheBypassReason::AuthorizationPresent);
    }
    if policy.bypass_cookie && req.headers.contains_key(http::header::COOKIE) {
        return Some(CacheBypassReason::CookiePresent);
    }
    let cc = CacheControl::from_headers(req.headers);
    if cc.no_store {
        return Some(CacheBypassReason::RequestNoStore);
    }
    if cc.no_cache {
        return Some(CacheBypassReason::RequestNoCache);
    }
    None
}

/// Evaluates a stored [`CacheEntry`] against the current request and clock timestamp.
#[must_use]
pub fn evaluate_lookup_decision(
    policy: &CachePolicy,
    req: &RequestCacheInput<'_>,
    entry: CacheEntry,
    now_unix_secs: u64,
) -> CacheDecision {
    let age_secs = entry.metadata.current_age_secs(now_unix_secs);
    match entry.metadata.freshness_at(now_unix_secs) {
        FreshnessState::Fresh { .. } => {
            if matches_conditional_request(req.headers, &entry.metadata.validators) {
                CacheDecision::NotModified { entry, age_secs }
            } else {
                CacheDecision::Hit { entry, age_secs }
            }
        }
        FreshnessState::StaleWhileRevalidate { .. } if policy.allow_stale_while_revalidate => {
            if matches_conditional_request(req.headers, &entry.metadata.validators) {
                CacheDecision::NotModified { entry, age_secs }
            } else {
                CacheDecision::Stale {
                    entry,
                    age_secs,
                    trigger_background_revalidate: true,
                }
            }
        }
        FreshnessState::Stale { .. } | FreshnessState::StaleWhileRevalidate { .. } => {
            CacheDecision::Miss {
                stale_entry: Some(entry),
            }
        }
    }
}

/// Returns `true` if request `If-None-Match` or `If-Modified-Since` matches `validators`.
#[must_use]
pub fn matches_conditional_request(req_headers: &HeaderMap, validators: &CacheValidators) -> bool {
    if let Some(inm) = req_headers
        .get(http::header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        return validators.matches_if_none_match(inm);
    }
    if let Some(ims) = req_headers
        .get(http::header::IF_MODIFIED_SINCE)
        .and_then(|v| v.to_str().ok())
    {
        return validators.matches_if_modified_since(ims);
    }
    false
}

/// Evaluates whether an upstream response may be stored, returning safe [`CacheMetadata`] on success.
pub fn evaluate_response_storage(
    policy: &CachePolicy,
    resp: &ResponseCacheInput<'_>,
    now_unix_secs: u64,
) -> Result<CacheMetadata, NotStorableReason> {
    if !policy.enabled {
        return Err(NotStorableReason::Disabled);
    }
    if resp.request_no_store {
        return Err(NotStorableReason::NoStore);
    }
    if !resp.body_complete {
        return Err(NotStorableReason::IncompleteBody);
    }
    if resp.body_len > policy.max_object_bytes {
        return Err(NotStorableReason::OversizedBody);
    }
    if resp.status == 206 || resp.headers.contains_key(http::header::CONTENT_RANGE) {
        return Err(NotStorableReason::PartialResponse);
    }
    if !policy.cacheable_statuses.contains(&resp.status) {
        return Err(NotStorableReason::StatusNotCacheable);
    }
    if policy.bypass_set_cookie && resp.headers.contains_key(http::header::SET_COOKIE) {
        return Err(NotStorableReason::SetCookiePresent);
    }

    let cc = CacheControl::from_headers(resp.headers);
    if cc.no_store {
        return Err(NotStorableReason::NoStore);
    }
    if cc.private {
        return Err(NotStorableReason::Private);
    }
    if resp.request_had_authorization && !(cc.public || cc.s_maxage.is_some() || cc.must_revalidate)
    {
        return Err(NotStorableReason::AuthorizationNotShared);
    }

    let Some(vary_headers) = parse_vary_headers(resp.headers) else {
        return Err(NotStorableReason::VaryStar);
    };

    let freshness_lifetime_secs = compute_freshness_lifetime_secs(
        &cc,
        resp.headers,
        policy.default_ttl_secs,
        policy.max_ttl_secs,
    );
    let validators = CacheValidators::from_headers(resp.headers);
    let has_validator = validators.etag.is_some() || validators.last_modified.is_some();
    if freshness_lifetime_secs == 0 && !cc.no_cache && !has_validator {
        return Err(NotStorableReason::ZeroFreshness);
    }

    let initial_age_secs = resp
        .headers
        .get(http::header::AGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);

    let safe_headers = extract_storable_headers(resp.headers);

    Ok(CacheMetadata {
        status: resp.status,
        headers: safe_headers,
        stored_at_unix_secs: now_unix_secs,
        initial_age_secs,
        freshness_lifetime_secs,
        stale_while_revalidate_secs: cc.stale_while_revalidate.unwrap_or(0),
        stale_if_error_secs: cc.stale_if_error.unwrap_or(0),
        must_revalidate: cc.must_revalidate || cc.proxy_revalidate,
        requires_revalidation: cc.no_cache,
        validators,
        vary_headers,
        tags: Vec::new(),
        namespace: resp.namespace.to_owned(),
        version: 1,
    })
}

fn extract_storable_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, val) in headers {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "connection"
                | "keep-alive"
                | "proxy-authenticate"
                | "proxy-authorization"
                | "te"
                | "trailer"
                | "transfer-encoding"
                | "upgrade"
                | "set-cookie"
        ) {
            continue;
        }
        if let Ok(s) = val.to_str() {
            out.push((lower, s.to_owned()));
        }
    }
    out
}
