use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use bytes::Bytes;
use taiz_cache::{
    CacheEntry, CacheKey, CacheKeyParts, CacheLookup, CacheMetadata, CacheStore, CacheValidators,
    EvictionPolicy, HttpExternalCacheConfig, HttpExternalCacheStore, ManualCacheClock,
    MemoryCacheConfig, MemoryCacheStore,
};

fn key(path: &str) -> CacheKey {
    CacheKey::from_parts(&CacheKeyParts::new("https", "ext.test", "GET", path)).unwrap()
}

fn entry(stored_at: u64, ttl: u64, body: &[u8]) -> CacheEntry {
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
            tags: Vec::new(),
            namespace: "default".to_owned(),
            version: 1,
        },
        Bytes::copy_from_slice(body),
    )
}

#[test]
fn fifo_lfu_and_clock_eviction_algorithms_behave_deterministically() {
    let clock = Arc::new(ManualCacheClock::new(1_000));

    // FIFO: hitting k1 does NOT protect it from eviction.
    let fifo = MemoryCacheStore::with_clock(
        MemoryCacheConfig {
            max_entries: 2,
            max_bytes: 64 * 1024,
            max_object_bytes: 4096,
            eviction_policy: EvictionPolicy::Fifo,
        },
        clock.clone(),
    );
    assert_eq!(fifo.eviction_algorithm(), "fifo");
    let (k1, k2, k3) = (key("/1"), key("/2"), key("/3"));
    fifo.put(k1.clone(), entry(1_000, 60, b"1")).unwrap();
    fifo.put(k2.clone(), entry(1_000, 60, b"2")).unwrap();
    let _ = fifo.get(&k1).unwrap();
    fifo.put(k3.clone(), entry(1_000, 60, b"3")).unwrap();
    assert_eq!(fifo.get(&k1).unwrap(), CacheLookup::NotFound);
    assert!(matches!(fifo.get(&k2).unwrap(), CacheLookup::Found(_)));

    // LFU: hitting k1 twice protects it; k2 (freq=1) is evicted.
    let lfu = MemoryCacheStore::with_clock(
        MemoryCacheConfig {
            max_entries: 2,
            max_bytes: 64 * 1024,
            max_object_bytes: 4096,
            eviction_policy: EvictionPolicy::Lfu,
        },
        clock.clone(),
    );
    assert_eq!(lfu.eviction_algorithm(), "lfu");
    lfu.put(k1.clone(), entry(1_000, 60, b"1")).unwrap();
    lfu.put(k2.clone(), entry(1_000, 60, b"2")).unwrap();
    let _ = lfu.get(&k1).unwrap();
    let _ = lfu.get(&k1).unwrap();
    lfu.put(k3.clone(), entry(1_000, 60, b"3")).unwrap();
    assert!(matches!(lfu.get(&k1).unwrap(), CacheLookup::Found(_)));
    assert_eq!(lfu.get(&k2).unwrap(), CacheLookup::NotFound);

    // CLOCK: evicts cleanly without exceeding capacity.
    let clk = MemoryCacheStore::with_clock(
        MemoryCacheConfig {
            max_entries: 2,
            max_bytes: 64 * 1024,
            max_object_bytes: 4096,
            eviction_policy: EvictionPolicy::Clock,
        },
        clock,
    );
    assert_eq!(clk.eviction_algorithm(), "clock");
    clk.put(k1, entry(1_000, 60, b"1")).unwrap();
    clk.put(k2, entry(1_000, 60, b"2")).unwrap();
    clk.put(k3, entry(1_000, 60, b"3")).unwrap();
    assert_eq!(clk.stats().entries, 2);
    assert_eq!(clk.stats().evictions, 1);
}

fn spawn_kv_http_server() -> (SocketAddr, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let data: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));

    thread::spawn(move || {
        while !stop_c.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    loop {
                        match s.read(&mut tmp) {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&tmp[..n]);
                                if let Some(split) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                    let head = String::from_utf8_lossy(&buf[..split]);
                                    let cl = head
                                        .lines()
                                        .find_map(|l| {
                                            let lower = l.to_ascii_lowercase();
                                            lower
                                                .strip_prefix("content-length:")
                                                .and_then(|v| v.trim().parse::<usize>().ok())
                                        })
                                        .unwrap_or(0);
                                    if buf.len() >= split + 4 + cl {
                                        break;
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let Some(split) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&buf[..split]);
                    let first = head.lines().next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let path = parts.next().unwrap_or("").to_owned();
                    let body = &buf[split + 4..];

                    let mut map = data.lock().unwrap();
                    let resp = match method {
                        "PUT" => {
                            map.insert(path, body.to_vec());
                            b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                .to_vec()
                        }
                        "GET" => match map.get(&path) {
                            Some(val) => {
                                let mut r = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    val.len()
                                )
                                .into_bytes();
                                r.extend_from_slice(val);
                                r
                            }
                            None => {
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                    .to_vec()
                            }
                        },
                        "DELETE" => {
                            if map.remove(&path).is_some() {
                                b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                            } else {
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                            }
                        }
                        _ => b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    };
                    let _ = s.write_all(&resp);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    (addr, stop)
}

#[test]
fn http_external_cache_store_round_trip_and_shutdown() {
    let (addr, stop) = spawn_kv_http_server();
    let clock = Arc::new(ManualCacheClock::new(2_000));
    let store = HttpExternalCacheStore::with_clock(
        HttpExternalCacheConfig {
            addr,
            timeout: Duration::from_secs(2),
            max_object_bytes: 64 * 1024,
        },
        clock,
    );
    let k = key("/remote/doc");
    assert_eq!(store.get(&k).unwrap(), CacheLookup::NotFound);

    let e = entry(2_000, 60, b"from-external-http");
    store.put(k.clone(), e.clone()).unwrap();
    assert_eq!(store.get(&k).unwrap(), CacheLookup::Found(e));
    assert!(store.delete(&k).unwrap());
    assert_eq!(store.get(&k).unwrap(), CacheLookup::NotFound);

    store.shutdown().unwrap();
    assert!(store.get(&k).is_err());
    stop.store(true, Ordering::Relaxed);
}

#[cfg(feature = "redis")]
#[test]
fn redis_cache_store_live_integration_and_outage_isolation() {
    use std::net::TcpStream;
    use std::process::{Child, Command, Stdio};
    use taiz_cache::{RedisCacheConfig, RedisCacheStore};

    struct RedisGuard(Child);
    impl Drop for RedisGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    // Reserve a free loopback port.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new("redis-server")
        .args([
            "--bind",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--save",
            "",
            "--appendonly",
            "no",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn local redis-server");
    let _guard = RedisGuard(child);

    // Wait briefly until redis accepts TCP connections.
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    for _ in 0..40 {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(50)).is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    let clock = Arc::new(ManualCacheClock::new(5_000));
    let url = format!("redis://127.0.0.1:{port}/");
    let cfg = RedisCacheConfig::new(url);
    assert!(format!("{cfg:?}").contains("<redacted>"));
    let store = RedisCacheStore::with_clock(cfg, clock).unwrap();

    let k = key("/redis/item");
    assert_eq!(store.get(&k).unwrap(), CacheLookup::NotFound);

    let e = entry(5_000, 60, b"hello-redis");
    store.put(k.clone(), e.clone()).unwrap();
    assert_eq!(store.get(&k).unwrap(), CacheLookup::Found(e));

    let removed = store.purge_namespace("default").unwrap();
    assert_eq!(removed, 1);
    assert_eq!(store.get(&k).unwrap(), CacheLookup::NotFound);

    store.shutdown().unwrap();
    assert!(store.get(&k).is_err());

    // Dead Redis port returns Unavailable error without panicking.
    let dead = RedisCacheStore::new(RedisCacheConfig::new("redis://127.0.0.1:1/")).unwrap();
    assert!(dead.get(&k).is_err());
}
