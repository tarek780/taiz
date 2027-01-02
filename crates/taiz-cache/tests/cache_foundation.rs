use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, header};
use taiz_cache::{
    CacheBypassReason, CacheClock, CacheDecision, CacheEntry, CacheError, CacheErrorCode, CacheKey,
    CacheKeyParts, CacheLookup, CacheMetadata, CacheMetrics, CachePolicy, CacheStore,
    CacheValidators, EvictionPolicy, FlightRole, ManualCacheClock, MemoryCacheConfig,
    MemoryCacheStore, NamespaceGeneration, NotStorableReason, PurgeRequest, PurgeTarget,
    RequestCacheInput, ResponseCacheInput, SingleFlight, SingleFlightConfig,
    evaluate_lookup_decision, evaluate_request_policy, evaluate_response_storage, execute_purge,
    format_http_date,
};

fn make_key(target: &str, vary: &[(&str, &str)]) -> CacheKey {
    let mut parts = CacheKeyParts::new("https", "Example.COM:443", "GET", target);
    for (k, v) in vary {
        parts = parts.with_vary(*k, *v);
    }
    CacheKey::from_parts(&parts).expect("valid key")
}

fn make_entry(stored_at: u64, ttl: u64, body: &[u8]) -> CacheEntry {
    CacheEntry::new(
        CacheMetadata {
            status: 200,
            headers: vec![("content-type".to_owned(), "text/plain".to_owned())],
            stored_at_unix_secs: stored_at,
            initial_age_secs: 0,
            freshness_lifetime_secs: ttl,
            stale_while_revalidate_secs: 0,
            stale_if_error_secs: 0,
            must_revalidate: false,
            requires_revalidation: false,
            validators: CacheValidators::default(),
            vary_headers: Vec::new(),
            tags: vec!["products".to_owned()],
            namespace: "default".to_owned(),
            version: 1,
        },
        Bytes::copy_from_slice(body),
    )
}

#[test]
fn http_semantics_no_store_private_smaxage_vary_set_cookie_and_auth() {
    let policy = CachePolicy {
        enabled: true,
        default_ttl_secs: 10,
        max_ttl_secs: 600,
        ..CachePolicy::default()
    };

    // no-store never stored
    let mut h = HeaderMap::new();
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, no-store, max-age=120"),
    );
    let err = evaluate_response_storage(
        &policy,
        &ResponseCacheInput {
            status: 200,
            headers: &h,
            request_had_authorization: false,
            request_no_store: false,
            body_len: 5,
            body_complete: true,
            namespace: "default",
        },
        1000,
    )
    .expect_err("no-store rejected");
    assert_eq!(err, NotStorableReason::NoStore);

    // private never stored
    let mut h = HeaderMap::new();
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=120"),
    );
    assert_eq!(
        evaluate_response_storage(
            &policy,
            &ResponseCacheInput {
                status: 200,
                headers: &h,
                request_had_authorization: false,
                request_no_store: false,
                body_len: 5,
                body_complete: true,
                namespace: "default",
            },
            1000,
        )
        .unwrap_err(),
        NotStorableReason::Private
    );

    // s-maxage overrides max-age in shared cache
    let mut h = HeaderMap::new();
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("max-age=30, s-maxage=300"),
    );
    let meta = evaluate_response_storage(
        &policy,
        &ResponseCacheInput {
            status: 200,
            headers: &h,
            request_had_authorization: false,
            request_no_store: false,
            body_len: 5,
            body_complete: true,
            namespace: "default",
        },
        1000,
    )
    .expect("storable");
    assert_eq!(meta.freshness_lifetime_secs, 300);

    // Vary: * rejected
    let mut h = HeaderMap::new();
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("max-age=60"),
    );
    h.insert(header::VARY, HeaderValue::from_static("*"));
    assert_eq!(
        evaluate_response_storage(
            &policy,
            &ResponseCacheInput {
                status: 200,
                headers: &h,
                request_had_authorization: false,
                request_no_store: false,
                body_len: 5,
                body_complete: true,
                namespace: "default",
            },
            1000,
        )
        .unwrap_err(),
        NotStorableReason::VaryStar
    );

    // Set-Cookie rejected
    let mut h = HeaderMap::new();
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("max-age=60"),
    );
    h.insert(header::SET_COOKIE, HeaderValue::from_static("sid=secret"));
    assert_eq!(
        evaluate_response_storage(
            &policy,
            &ResponseCacheInput {
                status: 200,
                headers: &h,
                request_had_authorization: false,
                request_no_store: false,
                body_len: 5,
                body_complete: true,
                namespace: "default",
            },
            1000,
        )
        .unwrap_err(),
        NotStorableReason::SetCookiePresent
    );

    // Authorization, Cookie, Range, no-cache, unsafe methods bypassed on request
    let mut req_h = HeaderMap::new();
    req_h.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("Bearer secret"),
    );
    assert_eq!(
        evaluate_request_policy(
            &policy,
            &RequestCacheInput {
                method: "GET",
                path: "/me",
                headers: &req_h,
            }
        ),
        Some(CacheBypassReason::AuthorizationPresent)
    );

    let mut req_h = HeaderMap::new();
    req_h.insert(header::COOKIE, HeaderValue::from_static("sid=1"));
    assert_eq!(
        evaluate_request_policy(
            &policy,
            &RequestCacheInput {
                method: "GET",
                path: "/me",
                headers: &req_h,
            }
        ),
        Some(CacheBypassReason::CookiePresent)
    );

    let mut req_h = HeaderMap::new();
    req_h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    assert_eq!(
        evaluate_request_policy(
            &policy,
            &RequestCacheInput {
                method: "GET",
                path: "/a",
                headers: &req_h,
            }
        ),
        Some(CacheBypassReason::RequestNoCache)
    );

    assert_eq!(
        evaluate_request_policy(
            &policy,
            &RequestCacheInput {
                method: "POST",
                path: "/a",
                headers: &HeaderMap::new(),
            }
        ),
        Some(CacheBypassReason::UnsafeMethod)
    );
}

#[test]
fn etag_if_none_match_and_if_modified_since_revalidation() {
    let policy = CachePolicy {
        enabled: true,
        ..CachePolicy::default()
    };
    let mut entry = make_entry(1000, 60, b"payload");
    entry.metadata.validators = CacheValidators {
        etag: Some("\"abc\"".to_owned()),
        last_modified: Some(format_http_date(900)),
        last_modified_unix_secs: Some(900),
    };

    // Matching ETag -> 304 NotModified
    let mut h = HeaderMap::new();
    h.insert(header::IF_NONE_MATCH, HeaderValue::from_static("W/\"abc\""));
    assert!(matches!(
        evaluate_lookup_decision(
            &policy,
            &RequestCacheInput {
                method: "GET",
                path: "/x",
                headers: &h,
            },
            entry.clone(),
            1010
        ),
        CacheDecision::NotModified { age_secs: 10, .. }
    ));

    // Matching If-Modified-Since -> 304 NotModified
    let mut h = HeaderMap::new();
    h.insert(
        header::IF_MODIFIED_SINCE,
        HeaderValue::from_str(&format_http_date(950)).unwrap(),
    );
    assert!(matches!(
        evaluate_lookup_decision(
            &policy,
            &RequestCacheInput {
                method: "GET",
                path: "/x",
                headers: &h,
            },
            entry,
            1010
        ),
        CacheDecision::NotModified { .. }
    ));
}

#[test]
fn cache_key_normalization_vary_isolation_and_redacted_debug() {
    let k1 = make_key("/search?q=secret-token", &[("Accept-Encoding", "gzip")]);
    let k2 = make_key("/search?q=secret-token", &[("accept-encoding", "br")]);
    assert_ne!(k1, k2, "Vary variants must not collide");

    let k_norm = CacheKey::from_parts(
        &CacheKeyParts::new("HTTPS", "example.com", "get", "/search?q=secret-token")
            .with_vary("Accept-Encoding", "gzip"),
    )
    .unwrap();
    assert_eq!(
        k1, k_norm,
        "normalized default port/scheme/method must match"
    );

    let dbg = format!("{k1:?}");
    let disp = format!("{k1}");
    assert!(!dbg.contains("secret-token"));
    assert!(!disp.contains("secret-token"));
    assert!(!dbg.contains("gzip"));
}

#[test]
fn memory_store_deterministic_lru_eviction_expiry_and_purge() {
    let clock = Arc::new(ManualCacheClock::new(1000));
    let store = MemoryCacheStore::with_clock(
        MemoryCacheConfig {
            max_entries: 2,
            max_bytes: 16 * 1024,
            max_object_bytes: 4096,
            eviction_policy: EvictionPolicy::Lru,
        },
        clock.clone(),
    );
    assert_eq!(store.eviction_algorithm(), "lru");

    let k1 = make_key("/1", &[]);
    let k2 = make_key("/2", &[]);
    let k3 = make_key("/3", &[]);

    store.put(k1.clone(), make_entry(1000, 30, b"one")).unwrap();
    store.put(k2.clone(), make_entry(1000, 30, b"two")).unwrap();
    // Touch k1 so k2 becomes least-recently-used.
    assert!(matches!(store.get(&k1).unwrap(), CacheLookup::Found(_)));

    store
        .put(k3.clone(), make_entry(1000, 30, b"three"))
        .unwrap();
    assert_eq!(store.get(&k2).unwrap(), CacheLookup::NotFound);
    assert!(matches!(store.get(&k1).unwrap(), CacheLookup::Found(_)));
    assert_eq!(store.stats().evictions, 1);

    // Advance past TTL -> k1/k3 expire deterministically
    clock.advance(Duration::from_secs(31));
    assert_eq!(store.get(&k1).unwrap(), CacheLookup::NotFound);
    assert_eq!(store.purge_expired().unwrap(), 1);

    // Re-insert and purge by tag + namespace generation bump
    let now = clock.now_unix_secs();
    store
        .put(k1.clone(), make_entry(now, 60, b"fresh"))
        .unwrap();
    let res = execute_purge(
        &store,
        &PurgeRequest {
            target: PurgeTarget::Tag {
                namespace: "default".to_owned(),
                tag: "products".to_owned(),
            },
            dry_run: false,
        },
    )
    .unwrap();
    assert_eq!(res.removed, 1);

    let ns = NamespaceGeneration::new(1);
    assert_eq!(ns.bump(), 2);
}

#[test]
fn singleflight_coalesces_concurrent_requests_and_releases_on_drop() {
    let sf = SingleFlight::new(SingleFlightConfig {
        max_inflight_keys: 16,
        max_waiters_per_key: 8,
        wait_timeout: Duration::from_secs(2),
    });
    let key = make_key("/hot", &[]);
    let leader_count = Arc::new(AtomicUsize::new(0));

    let role1 = sf.acquire(key.clone()).unwrap();
    let FlightRole::Leader(leader) = role1 else {
        panic!("first caller must be leader");
    };
    leader_count.fetch_add(1, Ordering::Relaxed);

    let role2 = sf.acquire(key.clone()).unwrap();
    let FlightRole::Follower(follower) = role2 else {
        panic!("second caller must coalesce as follower");
    };

    let t = thread::spawn(move || follower.wait());
    thread::sleep(Duration::from_millis(20));
    leader.complete(Ok(make_entry(100, 60, b"coalesced")));

    let res = t.join().unwrap().expect("follower received leader entry");
    assert_eq!(res.body, Bytes::from_static(b"coalesced"));
    assert_eq!(leader_count.load(Ordering::Relaxed), 1);
    assert_eq!(sf.inflight_count(), 0);

    // Dropping leader without complete wakes followers cleanly with Cancelled error
    let FlightRole::Leader(dropped_leader) = sf.acquire(key.clone()).unwrap() else {
        panic!("expected leader");
    };
    let FlightRole::Follower(waiter) = sf.acquire(key).unwrap() else {
        panic!("expected follower");
    };
    let waiter_thread = thread::spawn(move || waiter.wait());
    thread::sleep(Duration::from_millis(15));
    drop(dropped_leader);
    let err = waiter_thread.join().unwrap().unwrap_err();
    assert_eq!(err.code, CacheErrorCode::Cancelled);

    // Metrics sanity
    let metrics = CacheMetrics::new(None);
    let snap = metrics.snapshot();
    assert_eq!(snap.hits, 0);
    let _check: CacheError = err;
}
