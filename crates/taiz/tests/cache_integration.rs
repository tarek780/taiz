use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use taiz::cache::{CacheMetrics, CachePolicy, MemoryCacheConfig, MemoryCacheStore};
use taiz::config::{ConfigManager, ConfigMetrics, TomlStringSource};
use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, Port, RuntimeGeneration, Scheme, UpstreamEndpoint,
    UpstreamGroup, UpstreamGroupId,
};
use taiz::engine::ProxyEngine;
use taiz::engine::pingora::cache_adapter::TaizCacheRuntime;
use taiz::engine::pingora::{PingoraConfig, PingoraEngine};
use taiz::pipeline::{DispatchPlan, PipelineError, RequestDescription, RequestDispatcher};
use taiz::runtime::{RuntimeHandle, RuntimeStore};

struct StaticDispatcher {
    endpoint: UpstreamEndpoint,
}

impl RequestDispatcher for StaticDispatcher {
    fn plan(
        &self,
        _request: &RequestDescription,
        _runtime: &RuntimeHandle,
    ) -> Result<DispatchPlan, PipelineError> {
        Ok(DispatchPlan::new(self.endpoint.clone()))
    }
}

fn spawn_counting_upstream() -> (SocketAddr, Arc<AtomicUsize>, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind upstream");
    let addr = listener.local_addr().expect("upstream addr");
    listener.set_nonblocking(true).expect("nonblocking");
    let hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let hits_c = Arc::clone(&hits);
    let stop_c = Arc::clone(&stop);

    thread::spawn(move || {
        while !stop_c.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let count = hits_c.fetch_add(1, Ordering::SeqCst) + 1;
                    let (body, cc, extra) = if req.contains("GET /no-store ") {
                        (format!("nocache-{count}"), "no-store", "")
                    } else if req.contains("GET /private ") {
                        (format!("priv-{count}"), "private, max-age=60", "")
                    } else if req.contains("GET /cookie ") {
                        (
                            format!("cookie-{count}"),
                            "public, max-age=60",
                            "Set-Cookie: sid=secret\r\n",
                        )
                    } else {
                        (
                            format!("cached-{count}"),
                            "public, max-age=60",
                            "ETag: \"v1\"\r\n",
                        )
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: {cc}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    (addr, hits, stop)
}

fn http_get(addr: SocketAddr, path: &str, extra_headers: &str) -> String {
    let mut stream = TcpStream::connect(addr).expect("connect proxy");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("timeout");
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra_headers}Connection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).expect("write request");
    let mut out = String::new();
    stream.read_to_string(&mut out).expect("read response");
    out
}

#[test]
fn live_pingora_http11_cache_hit_miss_304_and_safety_rules() {
    let (up_addr, up_hits, stop) = spawn_counting_upstream();

    let ep = UpstreamEndpoint::new(
        Scheme::Http,
        Host::parse("127.0.0.1").unwrap(),
        Port::new(up_addr.port()).unwrap(),
    );
    let backend = Backend::new(BackendId::new("b1").unwrap(), ep.clone());
    let group = UpstreamGroup::new(UpstreamGroupId::new("g1").unwrap(), vec![backend]).unwrap();
    let snap = DomainSnapshot::new(RuntimeGeneration::INITIAL, vec![], vec![group]).unwrap();
    let store = RuntimeStore::new(snap);
    let dispatcher = Arc::new(StaticDispatcher { endpoint: ep });

    let cache_store = Arc::new(MemoryCacheStore::new(MemoryCacheConfig::default()));
    let cache_policy = CachePolicy {
        enabled: true,
        ..CachePolicy::default()
    };
    let cache_metrics = CacheMetrics::new(None);
    let cache_rt = TaizCacheRuntime::new(cache_store, cache_policy, cache_metrics.clone(), "e2e");

    let mut engine =
        PingoraEngine::with_pipeline(PingoraConfig::loopback(0), store.clone(), dispatcher, None)
            .unwrap()
            .with_cache(cache_rt);
    engine.prepare(store.acquire()).unwrap();
    engine.start().unwrap();
    let proxy_addr = engine.bound_listen_addr().unwrap();

    // 1. Miss -> hits upstream once
    let r1 = http_get(proxy_addr, "/public", "");
    assert!(r1.starts_with("HTTP/1.1 200"));
    assert!(r1.contains("cached-1"));
    assert_eq!(up_hits.load(Ordering::SeqCst), 1);

    // 2. Hit -> served from cache without calling upstream!
    let r2 = http_get(proxy_addr, "/public", "");
    assert!(r2.starts_with("HTTP/1.1 200"));
    assert!(r2.contains("cached-1"));
    assert!(r2.to_ascii_lowercase().contains("x-taiz-cache: hit"));
    assert_eq!(up_hits.load(Ordering::SeqCst), 1);

    // 3. Conditional ETag request -> 304 without calling upstream!
    let r3 = http_get(proxy_addr, "/public", "If-None-Match: \"v1\"\r\n");
    assert!(r3.starts_with("HTTP/1.1 304"));
    assert_eq!(up_hits.load(Ordering::SeqCst), 1);

    // 4. no-store never cached
    let _ = http_get(proxy_addr, "/no-store", "");
    let _ = http_get(proxy_addr, "/no-store", "");
    assert_eq!(up_hits.load(Ordering::SeqCst), 3);

    // 5. private never cached
    let _ = http_get(proxy_addr, "/private", "");
    let _ = http_get(proxy_addr, "/private", "");
    assert_eq!(up_hits.load(Ordering::SeqCst), 5);

    // 6. Set-Cookie never cached
    let _ = http_get(proxy_addr, "/cookie", "");
    let _ = http_get(proxy_addr, "/cookie", "");
    assert_eq!(up_hits.load(Ordering::SeqCst), 7);

    let snap_m = cache_metrics.snapshot();
    assert_eq!(snap_m.hits, 1);
    assert_eq!(snap_m.revalidations, 1);
    assert!(snap_m.stores >= 1);

    let _ = engine.request_shutdown();
    stop.store(true, Ordering::Relaxed);
}

#[test]
fn config_cache_section_validates_and_classifies_reload() {
    let valid_toml = r#"
schema_version = 1

[runtime]
service_name = "taiz-cache-test"
worker_threads = 1
shutdown_timeout_ms = 2000

[cache]
enabled = true
namespace = "prod"
provider = "memory_l1"
eviction_policy = "lru"
max_entries = 1024
max_bytes = 1048576
max_object_bytes = 65536
default_ttl_secs = 30
max_ttl_secs = 300
"#;
    let mgr = ConfigManager::bootstrap(
        &TomlStringSource::new("v1", valid_toml),
        NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN),
        Arc::new(ConfigMetrics::new()),
    )
    .expect("valid cache config");
    assert!(mgr.active().config.cache.enabled);

    let invalid_toml = r#"
schema_version = 1

[cache]
enabled = true
provider = "memory_l1"
eviction_policy = "lru"
max_entries = 0
max_bytes = 100
max_object_bytes = 200
default_ttl_secs = 60
max_ttl_secs = 10
"#;
    assert!(
        mgr.reload_from_source(&TomlStringSource::new("v2", invalid_toml), None, false)
            .is_err()
    );
}
