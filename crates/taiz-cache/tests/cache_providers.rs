use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use taiz_cache::{
    CacheClock, CacheEntry, CacheError, CacheErrorCode, CacheKey, CacheKeyParts, CacheLookup,
    CacheMetadata, CacheMetrics, CacheStore, CacheStoreCapabilities, CacheValidators,
    DiskCacheConfig, DiskCacheStore, EvictionPolicy, ManualCacheClock, MemoryCacheConfig,
    MemoryCacheStore, RevalidationGuard, TieredCache, TieredLookup, can_serve_stale_if_error,
    run_provider_conformance_suite,
};
use taiz_observability::CacheTier;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let id = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("taiz-cache-{label}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn entry(stored_at: u64, ttl: u64, swr: u64, sie: u64, body: &[u8]) -> CacheEntry {
    CacheEntry::new(
        CacheMetadata {
            status: 200,
            headers: vec![("content-type".to_owned(), "text/plain".to_owned())],
            stored_at_unix_secs: stored_at,
            initial_age_secs: 0,
            freshness_lifetime_secs: ttl,
            stale_while_revalidate_secs: swr,
            stale_if_error_secs: sie,
            must_revalidate: false,
            requires_revalidation: false,
            validators: CacheValidators::default(),
            vary_headers: Vec::new(),
            tags: Vec::new(),
            namespace: "default".to_owned(),
            version: 1,
        },
        Bytes::copy_from_slice(body),
    )
}

#[test]
fn memory_and_disk_stores_pass_shared_conformance_suite() {
    let clock = ManualCacheClock::new(1_000);
    let mem = MemoryCacheStore::with_clock(
        MemoryCacheConfig {
            max_entries: 64,
            max_bytes: 128 * 1024,
            max_object_bytes: 4096,
            eviction_policy: EvictionPolicy::Lru,
        },
        Arc::new(clock.clone()),
    );
    run_provider_conformance_suite(&mem, &clock);

    let dir = unique_temp_dir("conformance");
    let disk = DiskCacheStore::open_with_clock(
        DiskCacheConfig {
            root_dir: dir.clone(),
            max_bytes: 128 * 1024,
            max_object_bytes: 4096,
            eviction_policy: EvictionPolicy::Lru,
        },
        Arc::new(clock.clone()),
    )
    .expect("open disk cache");
    run_provider_conformance_suite(&disk, &clock);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn disk_cache_persists_across_reopen_and_heals_corrupt_entries() {
    let dir = unique_temp_dir("persist");
    let clock = Arc::new(ManualCacheClock::new(2_000));
    let key = CacheKey::from_parts(&CacheKeyParts::new("https", "a.test", "GET", "/doc")).unwrap();

    // Write valid entry + stale temp file
    {
        let disk = DiskCacheStore::open_with_clock(
            DiskCacheConfig {
                root_dir: dir.clone(),
                max_bytes: 64 * 1024,
                max_object_bytes: 4096,
                eviction_policy: EvictionPolicy::Lru,
            },
            clock.clone(),
        )
        .unwrap();
        disk.put(key.clone(), entry(2_000, 120, 0, 0, b"persisted-body"))
            .unwrap();
        fs::write(dir.join("stale.tmp"), b"incomplete").unwrap();
    }

    // Reopen: stale.tmp cleaned, valid entry recovered
    let reopened = DiskCacheStore::open_with_clock(
        DiskCacheConfig {
            root_dir: dir.clone(),
            max_bytes: 64 * 1024,
            max_object_bytes: 4096,
            eviction_policy: EvictionPolicy::Lru,
        },
        clock.clone(),
    )
    .unwrap();
    assert!(!dir.join("stale.tmp").exists());
    match reopened.get(&key).unwrap() {
        CacheLookup::Found(e) => assert_eq!(e.body, Bytes::from_static(b"persisted-body")),
        CacheLookup::NotFound => panic!("expected recovered disk entry"),
    }

    // Corrupt entry on disk -> returns Corruption error and self-heals file
    let path = dir.join(format!("{}.tzch", key.digest_hex()));
    let mut data = fs::read(&path).unwrap();
    let last = data.len() - 1;
    data[last] ^= 0xff;
    fs::write(&path, &data).unwrap();

    let err = reopened.get(&key).unwrap_err();
    assert_eq!(err.code, CacheErrorCode::Corruption);
    assert!(!path.exists(), "corrupt file must be deleted on self-heal");

    let _ = fs::remove_dir_all(&dir);
}

struct FailingStore;

impl CacheStore for FailingStore {
    fn name(&self) -> &'static str {
        "failing_l2"
    }
    fn capabilities(&self) -> CacheStoreCapabilities {
        CacheStoreCapabilities::default()
    }
    fn get(&self, _key: &CacheKey) -> Result<CacheLookup, CacheError> {
        Err(CacheError::new(
            CacheErrorCode::Unavailable,
            "simulated outage",
        ))
    }
    fn put(&self, _key: CacheKey, _entry: CacheEntry) -> Result<(), CacheError> {
        Err(CacheError::new(
            CacheErrorCode::Unavailable,
            "simulated outage",
        ))
    }
    fn delete(&self, _key: &CacheKey) -> Result<bool, CacheError> {
        Err(CacheError::new(
            CacheErrorCode::Unavailable,
            "simulated outage",
        ))
    }
    fn purge_namespace(&self, _namespace: &str) -> Result<u64, CacheError> {
        Err(CacheError::new(
            CacheErrorCode::Unavailable,
            "simulated outage",
        ))
    }
}

#[test]
fn tiered_cache_promotes_from_l3_and_fails_open_on_l2_outage() {
    let dir = unique_temp_dir("tiered");
    let clock = Arc::new(ManualCacheClock::new(3_000));
    let l1 = Arc::new(MemoryCacheStore::with_clock(
        MemoryCacheConfig::default(),
        clock.clone(),
    ));
    let l2: Arc<dyn CacheStore> = Arc::new(FailingStore);
    let l3 = Arc::new(
        DiskCacheStore::open_with_clock(
            DiskCacheConfig {
                root_dir: dir.clone(),
                max_bytes: 64 * 1024,
                max_object_bytes: 4096,
                eviction_policy: EvictionPolicy::Lru,
            },
            clock.clone(),
        )
        .unwrap(),
    );
    let metrics = CacheMetrics::new(None);
    let key = CacheKey::from_parts(&CacheKeyParts::new("https", "t.test", "GET", "/item")).unwrap();
    l3.put(key.clone(), entry(3_000, 60, 0, 0, b"from-l3"))
        .unwrap();

    let tiered = TieredCache::new(l1.clone(), Some(l2), Some(l3), metrics.clone(), true);
    // L2 errors, L3 serves hit and promotes into L1
    match tiered.get(&key) {
        TieredLookup::Hit { tier, entry } => {
            assert_eq!(tier, CacheTier::L3Persistent);
            assert_eq!(entry.body, Bytes::from_static(b"from-l3"));
        }
        TieredLookup::Miss => panic!("expected L3 hit"),
    }
    // Second lookup hits L1 directly
    match tiered.get(&key) {
        TieredLookup::Hit { tier, .. } => assert_eq!(tier, CacheTier::L1Memory),
        TieredLookup::Miss => panic!("expected promoted L1 hit"),
    }
    assert!(metrics.snapshot().provider_errors >= 1);

    // Revalidation guard + RFC 5861 stale-if-error
    let guard = RevalidationGuard::new(1);
    let slot = guard.try_claim(key.clone()).expect("first claim succeeds");
    assert!(guard.try_claim(key).is_none(), "duplicate claim blocked");
    drop(slot);
    assert_eq!(guard.active_count(), 0);

    let swr_entry = entry(3_000, 10, 5, 30, b"stale-ok");
    clock.advance(Duration::from_secs(20));
    assert!(can_serve_stale_if_error(
        true,
        &swr_entry,
        clock.now_unix_secs(),
        Some(503)
    ));
    assert!(!can_serve_stale_if_error(
        true,
        &swr_entry,
        clock.now_unix_secs(),
        Some(404)
    ));
    let _ = fs::remove_dir_all(&dir);
}
