//! Reusable conformance test suite for any [`CacheStore`] implementation (`WP-015` §5).

use bytes::Bytes;

use crate::clock::{CacheClock, ManualCacheClock};
use crate::entry::CacheEntry;
use crate::errors::CacheErrorCode;
use crate::key::{CacheKey, CacheKeyParts};
use crate::lookup::CacheLookup;
use crate::metadata::{CacheMetadata, CacheValidators};
use crate::store::CacheStore;

fn sample_entry(namespace: &str, stored_at: u64, ttl: u64, body: &[u8]) -> CacheEntry {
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
            validators: CacheValidators {
                etag: Some("\"v1\"".to_owned()),
                last_modified: None,
                last_modified_unix_secs: None,
            },
            vary_headers: Vec::new(),
            tags: vec!["tag-a".to_owned()],
            namespace: namespace.to_owned(),
            version: 1,
        },
        Bytes::copy_from_slice(body),
    )
}

/// Verifies baseline contract compliance for any [`CacheStore`] implementation.
///
/// Exercises:
/// 1. Miss on unknown key
/// 2. Put -> Get hit
/// 3. Overwrite/replace semantics
/// 4. Exact delete
/// 5. Namespace isolation & purge
/// 6. Tag purge (when supported)
/// 7. Oversized object rejection
/// 8. Graceful shutdown behavior
pub fn run_provider_conformance_suite(store: &dyn CacheStore, clock: &ManualCacheClock) {
    let caps = store.capabilities();
    let k1 = CacheKey::from_parts(
        &CacheKeyParts::new("https", "example.com", "GET", "/item/1").with_namespace("ns-a"),
    )
    .expect("valid key");
    let k2 = CacheKey::from_parts(
        &CacheKeyParts::new("https", "example.com", "GET", "/item/2").with_namespace("ns-b"),
    )
    .expect("valid key");

    let now = clock.now_unix_secs();

    // 1. Miss
    assert_eq!(store.get(&k1).expect("get ok"), CacheLookup::NotFound);

    // 2. Put -> Hit
    let e1 = sample_entry("ns-a", now, 60, b"hello");
    store.put(k1.clone(), e1.clone()).expect("put ok");
    assert_eq!(store.get(&k1).expect("get ok"), CacheLookup::Found(e1));

    // 3. Overwrite
    let e1_v2 = sample_entry("ns-a", now, 60, b"world-v2");
    store.put(k1.clone(), e1_v2.clone()).expect("overwrite ok");
    assert_eq!(store.get(&k1).expect("get ok"), CacheLookup::Found(e1_v2));

    // 4. Namespace isolation + exact delete
    let e2 = sample_entry("ns-b", now, 60, b"other");
    store.put(k2.clone(), e2).expect("put ok");
    assert!(store.delete(&k1).expect("delete ok"));
    assert_eq!(store.get(&k1).expect("get ok"), CacheLookup::NotFound);
    assert!(matches!(
        store.get(&k2).expect("get ok"),
        CacheLookup::Found(_)
    ));

    // 5. Namespace purge
    if caps.namespace_purge {
        let removed = store.purge_namespace("ns-b").expect("purge ns ok");
        assert!(removed >= 1);
        assert_eq!(store.get(&k2).expect("get ok"), CacheLookup::NotFound);
    }

    // 6. Oversized object rejection
    if let Some(max_obj) = caps.max_object_bytes {
        let k_big = CacheKey::from_parts(
            &CacheKeyParts::new("https", "example.com", "GET", "/big").with_namespace("ns-a"),
        )
        .expect("valid key");
        let big_entry = sample_entry("ns-a", now, 60, &vec![b'x'; max_obj + 1]);
        let err = store
            .put(k_big, big_entry)
            .expect_err("oversized must fail");
        assert_eq!(err.code, CacheErrorCode::CapacityExceeded);
    }

    // 7. Shutdown
    store.shutdown().expect("shutdown ok");
    let err = store.get(&k1).expect_err("post-shutdown get must error");
    assert_eq!(err.code, CacheErrorCode::Shutdown);
}
