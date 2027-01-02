//! Real WP-017 end-to-end HTTP/3 data-plane integration tests.
//!
//! Exercises live UDP QUIC + TLS 1.3 + ALPN `h3` (`QuinnH3Server`) routed through
//! Taiz's **shared** `RuntimeStore`, `SnapshotRouter`, `taiz-lb` (`LoadBalancer`),
//! `taiz-cache` (`MemoryCacheStore`), and `taiz-observability` to a real loopback
//! HTTP/1.1 upstream — verifying cache MISS/HIT, `413` body limit, `404` missing route,
//! `Alt-Svc` policy, and clean graceful shutdown.

#![cfg(feature = "http3")]

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use taiz::cache::{CacheMetrics, CachePolicy, MemoryCacheConfig, MemoryCacheStore};
use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, PathPrefix, Port, Route, RouteId, RuntimeGeneration,
    Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::http3_bridge::{Http3BridgeConfig, SharedHttp3Bridge};
use taiz::lb::{AlgorithmConfig, AlgorithmRegistry, GenerationPolicy, LoadBalancer};
use taiz::network::http3::{Http3Config, format_alt_svc_header};
use taiz::network::http3_quinn::{QuinnH3Server, http3_client_request};
use taiz::network::tls::{CertificateMetadata, RedactedPrivateKey, TlsMaterial};
use taiz::routing::SnapshotRouter;
use taiz::runtime::RuntimeStore;

fn run_openssl(args: &[&str]) {
    let out = Command::new("openssl").args(args).output().unwrap();
    assert!(
        out.status.success(),
        "openssl {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

struct EphemeralCert {
    dir: std::path::PathBuf,
    ca_pem: Vec<u8>,
    server_mat: TlsMaterial,
}

impl EphemeralCert {
    fn generate() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("taiz-wp017-{stamp}"));
        fs::create_dir_all(&dir).unwrap();

        let ca_key = dir.join("ca.key");
        let ca_crt = dir.join("ca.crt");
        let srv_key = dir.join("srv.key");
        let srv_csr = dir.join("srv.csr");
        let srv_crt = dir.join("srv.crt");
        let ext = dir.join("san.ext");
        fs::write(&ext, "subjectAltName=DNS:localhost,IP:127.0.0.1\n").unwrap();

        run_openssl(&[
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-keyout",
            ca_key.to_str().unwrap(),
            "-out",
            ca_crt.to_str().unwrap(),
            "-days",
            "2",
            "-subj",
            "/CN=Taiz-WP017-Test-CA",
        ]);
        run_openssl(&[
            "req",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-keyout",
            srv_key.to_str().unwrap(),
            "-out",
            srv_csr.to_str().unwrap(),
            "-subj",
            "/CN=localhost",
        ]);
        run_openssl(&[
            "x509",
            "-req",
            "-in",
            srv_csr.to_str().unwrap(),
            "-CA",
            ca_crt.to_str().unwrap(),
            "-CAkey",
            ca_key.to_str().unwrap(),
            "-CAcreateserial",
            "-out",
            srv_crt.to_str().unwrap(),
            "-days",
            "2",
            "-extfile",
            ext.to_str().unwrap(),
        ]);

        let meta = CertificateMetadata {
            fingerprint: Arc::from("wp017-localhost"),
            dns_names: vec![Arc::from("localhost")],
            expires_at: SystemTime::now() + Duration::from_secs(86_400),
        };
        let ca_pem = fs::read(&ca_crt).unwrap();
        let server_mat = TlsMaterial {
            cert_chain_pem: Arc::from(fs::read(&srv_crt).unwrap()),
            private_key: RedactedPrivateKey::try_new(fs::read(&srv_key).unwrap()).unwrap(),
            custom_ca_pem: None,
            metadata: meta,
        };
        Self {
            dir,
            ca_pem,
            server_mat,
        }
    }
}

impl Drop for EphemeralCert {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn spawn_http11_upstream() -> (SocketAddr, Arc<AtomicUsize>, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let hits_c = Arc::clone(&hits);
    let stop_c = Arc::clone(&stop);

    thread::spawn(move || {
        while !stop_c.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let _ = s.read(&mut buf);
                    let n = hits_c.fetch_add(1, Ordering::SeqCst) + 1;
                    let body = format!("h3-via-shared-pipeline-{n}");
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: public, max-age=60\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes());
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

#[test]
fn http3_shared_pipeline_routes_caches_enforces_limits_and_shuts_down() {
    assert_eq!(format_alt_svc_header(443, 3600, false), None);
    assert_eq!(
        format_alt_svc_header(443, 3600, true).as_deref(),
        Some("h3=\":443\"; ma=3600")
    );

    let pki = EphemeralCert::generate();
    let (up_addr, up_hits, stop_up) = spawn_http11_upstream();

    let gid = UpstreamGroupId::new("api").unwrap();
    let ep = UpstreamEndpoint::new(
        Scheme::Http,
        Host::parse("127.0.0.1").unwrap(),
        Port::new(up_addr.port()).unwrap(),
    );
    let backend = Backend::new(BackendId::new("b1").unwrap(), ep);
    let group = UpstreamGroup::new(gid.clone(), vec![backend]).unwrap();
    let route = Route::new(
        RouteId::new("r-api").unwrap(),
        None,
        PathPrefix::new("/api").unwrap(),
        vec![],
        gid.clone(),
    );
    let snap = DomainSnapshot::new(RuntimeGeneration::INITIAL, vec![route], vec![group]).unwrap();
    let store = RuntimeStore::new(snap);
    let router = Arc::new(SnapshotRouter::new());

    let registry = AlgorithmRegistry::with_defaults();
    let policy = GenerationPolicy::try_new(
        RuntimeGeneration::INITIAL,
        &registry,
        [(gid, AlgorithmConfig::RoundRobin)],
    )
    .unwrap();
    let lb = Arc::new(LoadBalancer::new(policy));

    let cache_store = Arc::new(MemoryCacheStore::new(MemoryCacheConfig::default()));
    let cache_policy = CachePolicy {
        enabled: true,
        ..CachePolicy::default()
    };
    let cache_metrics = CacheMetrics::new(None);

    let bridge = SharedHttp3Bridge::new(
        store,
        router,
        lb,
        Some((cache_store, cache_policy, cache_metrics.clone())),
        Http3BridgeConfig {
            upstream_timeout: Duration::from_secs(3),
            alt_svc_port: Some(8443),
            alt_svc_max_age_secs: 3600,
            alt_svc_enabled: true,
            cache_namespace: "h3-e2e".to_owned(),
        },
    );

    let mut h3_cfg = Http3Config::inbound_default("127.0.0.1:0".parse().unwrap());
    h3_cfg.max_request_body_bytes = 256;
    h3_cfg.max_active_connections = 8;

    let server = QuinnH3Server::start(&h3_cfg, &pki.server_mat, bridge).unwrap();
    let addr = server.local_addr();

    // 1. First GET -> 200 MISS, upstream called once, Alt-Svc advertised.
    let r1 = http3_client_request(
        addr,
        "localhost",
        "GET",
        "/api/hello",
        &[],
        Vec::new(),
        &pki.ca_pem,
    )
    .unwrap();
    assert_eq!(r1.status, 200);
    assert_eq!(r1.body, "h3-via-shared-pipeline-1");
    assert_eq!(up_hits.load(Ordering::SeqCst), 1);
    assert!(
        r1.headers
            .iter()
            .any(|(k, v)| k == "x-taiz-cache" && v == "MISS")
    );
    assert!(
        r1.headers
            .iter()
            .any(|(k, v)| k == "alt-svc" && v == "h3=\":8443\"; ma=3600")
    );

    // 2. Second identical GET -> 200 HIT from shared taiz-cache, upstream NOT called!
    let r2 = http3_client_request(
        addr,
        "localhost",
        "GET",
        "/api/hello",
        &[],
        Vec::new(),
        &pki.ca_pem,
    )
    .unwrap();
    assert_eq!(r2.status, 200);
    assert_eq!(r2.body, "h3-via-shared-pipeline-1");
    assert_eq!(up_hits.load(Ordering::SeqCst), 1);
    assert!(
        r2.headers
            .iter()
            .any(|(k, v)| k == "x-taiz-cache" && v == "HIT")
    );

    // 3. Missing route -> 404 via shared SnapshotRouter.
    let r3 = http3_client_request(
        addr,
        "localhost",
        "GET",
        "/missing",
        &[],
        Vec::new(),
        &pki.ca_pem,
    )
    .unwrap();
    assert_eq!(r3.status, 404);

    // 4. Oversized body (> 256 bytes) rejected with 413.
    let r4 = http3_client_request(
        addr,
        "localhost",
        "POST",
        "/api/upload",
        &[],
        vec![b'a'; 512],
        &pki.ca_pem,
    )
    .unwrap();
    assert_eq!(r4.status, 413);

    let stats = server.stats();
    assert!(stats.requests_completed >= 3);
    assert_eq!(stats.requests_rejected_limits, 1);

    assert_eq!(cache_metrics.snapshot().hits, 1);
    assert!(server.shutdown());
    stop_up.store(true, Ordering::Relaxed);
}
