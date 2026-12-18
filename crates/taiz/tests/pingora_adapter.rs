//! Contract, runtime, lifecycle, boundary, and live HTTP/1.1 smoke tests for `PingoraEngine` (WP-005).

use std::collections::BTreeSet;
use std::error::Error;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, PathPrefix, Port, Route, RouteId, RuntimeGeneration,
    Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::engine::{
    Capability, CapabilityCondition, CapabilityContext, CapabilityNegotiationStatus,
    CapabilityRequirement, CapabilitySet, CapabilitySupport, EngineAction, EngineError,
    EngineErrorCode, EngineState, PingoraConfig, PingoraEngine, ProxyEngine,
    negotiate_capabilities,
};
use taiz::runtime::RuntimeStore;

const IO_TIMEOUT: Duration = Duration::from_secs(5);

struct LocalFixtureUpstream {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    seen_rx: mpsc::Receiver<String>,
}

impl LocalFixtureUpstream {
    fn start(status_line: &'static str, body: &'static str) -> Result<Self, Box<dyn Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let (seen_tx, seen_rx) = mpsc::channel();

        let join = thread::Builder::new()
            .name("taiz-test-upstream".to_string())
            .spawn(move || {
                while !stop_flag.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                            let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                            let mut buf = [0_u8; 4096];
                            if let Ok(n) = stream.read(&mut buf)
                                && n > 0
                            {
                                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                                let _ = seen_tx.send(req);
                                let resp = format!(
                                    "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nX-Upstream: taiz-fixture\r\nConnection: close\r\n\r\n{body}",
                                    body.len()
                                );
                                let _ = stream.write_all(resp.as_bytes());
                                let _ = stream.flush();
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            })?;

        Ok(Self {
            addr,
            stop,
            join: Some(join),
            seen_rx,
        })
    }

    fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for LocalFixtureUpstream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn snapshot_for_endpoint(
    generation: u64,
    endpoint: UpstreamEndpoint,
) -> Result<DomainSnapshot, Box<dyn Error>> {
    let group_id = UpstreamGroupId::new(format!("smoke-group-{generation}"))?;
    let backend = Backend::new(BackendId::new("smoke-backend")?, endpoint);
    let group = UpstreamGroup::new(group_id.clone(), [backend])?;
    let route = Route::new(
        RouteId::new(format!("smoke-route-{generation}"))?,
        None,
        PathPrefix::root(),
        [],
        group_id,
    );
    Ok(DomainSnapshot::new(
        RuntimeGeneration::new(generation),
        [route],
        [group],
    )?)
}

fn send_http_request(addr: SocketAddr, path: &str) -> Result<String, Box<dyn Error>> {
    let mut stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;

    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes())?;
    stream.flush()?;

    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    Ok(String::from_utf8_lossy(&response).into_owned())
}

#[test]
fn contract_descriptor_capabilities_and_public_api_boundary() -> Result<(), Box<dyn Error>> {
    let engine = PingoraEngine::new(PingoraConfig::loopback(0))?;
    let desc = engine.descriptor();

    assert_eq!(desc.id().as_str(), "pingora");
    assert!(!desc.id().as_str().contains("::"));
    assert!(!desc.display_name().is_empty());
    assert_eq!(desc.engine_version(), Some("0.9.1"));
    assert_eq!(desc.adapter_version(), Some(env!("CARGO_PKG_VERSION")));

    // Capabilities are deterministic, deduplicated, and conservative.
    let mut seen_caps = BTreeSet::new();
    for (cap, _) in engine.capabilities().iter() {
        assert!(seen_caps.insert(cap), "duplicate capability {cap:?}");
    }
    assert_eq!(seen_caps.len(), Capability::ALL.len());
    assert_eq!(
        engine.capabilities().get(Capability::Http11),
        &CapabilitySupport::Supported
    );
    for &cap in &[
        Capability::Http2,
        Capability::Http3,
        Capability::TlsTermination,
        Capability::TlsPassthrough,
        Capability::TcpProxy,
        Capability::UdpProxy,
        Capability::GracefulShutdown,
        Capability::RuntimeSnapshotReplacement,
        Capability::ListenerReconfiguration,
    ] {
        assert_eq!(
            engine.capabilities().get(cap),
            &CapabilitySupport::Unsupported
        );
    }

    // Negotiation succeeds for required Http11 + optional Http3, fails for required Http3.
    let ctx = CapabilityContext::for_current_platform();
    let ok = engine.validate_capabilities(
        &[
            CapabilityRequirement::required(Capability::Http11),
            CapabilityRequirement::optional(Capability::Http3),
        ],
        &ctx,
    )?;
    assert_eq!(
        ok.status(Capability::Http11),
        Some(CapabilityNegotiationStatus::Available)
    );
    assert_eq!(
        ok.status(Capability::Http3),
        Some(CapabilityNegotiationStatus::OptionalUnavailable)
    );

    let err = match engine
        .validate_capabilities(&[CapabilityRequirement::required(Capability::Http3)], &ctx)
    {
        Ok(_) => return Err("expected MissingRequiredCapability error".into()),
        Err(err) => err,
    };
    assert_eq!(err.code(), EngineErrorCode::MissingRequiredCapability);

    // Conditional capability check against WP-004 contract.
    let conditional_set = CapabilitySet::new().with(
        Capability::TlsTermination,
        CapabilitySupport::conditional(CapabilityCondition::RequiresTlsCredentials, None),
    );
    assert!(
        negotiate_capabilities(
            &conditional_set,
            &[CapabilityRequirement::required(Capability::TlsTermination)],
            &ctx
        )
        .is_err()
    );
    let mut tls_ctx = ctx;
    tls_ctx.tls_credentials_configured = true;
    assert!(
        negotiate_capabilities(
            &conditional_set,
            &[CapabilityRequirement::required(Capability::TlsTermination)],
            &tls_ctx
        )
        .is_ok()
    );

    // Source-level public API guard: no Pingora types in public items outside adapter internals,
    // and taiz-domain remains Pingora-free.
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let public_api_files = [
        manifest_dir.join("src/lib.rs"),
        manifest_dir.join("src/runtime.rs"),
        manifest_dir.join("src/engine/mod.rs"),
        manifest_dir.join("src/engine/descriptor.rs"),
        manifest_dir.join("src/engine/capability.rs"),
        manifest_dir.join("src/engine/lifecycle.rs"),
        manifest_dir.join("src/engine/error.rs"),
        manifest_dir.join("src/engine/pingora/config.rs"),
    ];
    for file in public_api_files {
        let content = std::fs::read_to_string(&file)?;
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                !trimmed.contains("pingora_core")
                    && !trimmed.contains("pingora_proxy")
                    && !trimmed.contains("HttpPeer")
                    && !trimmed.contains("ProxyHttp"),
                "Pingora type leaked into {}: {trimmed}",
                file.display()
            );
        }
    }

    let domain_cargo_path = manifest_dir.join("../taiz-domain/Cargo.toml");
    if domain_cargo_path.exists() {
        let domain_cargo = std::fs::read_to_string(domain_cargo_path)?;
        assert!(!domain_cargo.contains("pingora"));
    }

    Ok(())
}

#[test]
fn runtime_integration_rejects_incompatible_snapshots_and_preserves_lkg()
-> Result<(), Box<dyn Error>> {
    let valid_http = snapshot_for_endpoint(
        1,
        UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(18080)?),
    )?;
    let store = RuntimeStore::new(valid_http);
    let lease_1 = store.acquire();

    // HTTPS upstream rejected cleanly (no TLS provider enabled in WP-005).
    let https_store = RuntimeStore::new(snapshot_for_endpoint(
        2,
        UpstreamEndpoint::new(Scheme::Https, Host::parse("127.0.0.1")?, Port::new(18443)?),
    )?);
    let mut engine_https = PingoraEngine::new(PingoraConfig::loopback(0))?;
    assert!(matches!(
        engine_https.prepare(https_store.acquire()),
        Err(EngineError::PreparationFailed { .. })
    ));
    assert_eq!(engine_https.state(), EngineState::Failed);
    assert_eq!(store.active_generation(), RuntimeGeneration::new(1));

    // DNS host rejected cleanly without DNS lookup.
    let dns_store = RuntimeStore::new(snapshot_for_endpoint(
        3,
        UpstreamEndpoint::new(
            Scheme::Http,
            Host::parse("upstream.invalid")?,
            Port::new(8080)?,
        ),
    )?);
    let mut engine_dns = PingoraEngine::new(PingoraConfig::loopback(0))?;
    assert!(matches!(
        engine_dns.prepare(dns_store.acquire()),
        Err(EngineError::PreparationFailed { .. })
    ));
    assert_eq!(engine_dns.state(), EngineState::Failed);

    // Non-loopback listener disallowed by default loopback smoke config.
    let mut engine_non_loopback = PingoraEngine::new(
        PingoraConfig::new(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
            .with_allow_non_loopback_listener(false),
    )?;
    assert!(matches!(
        engine_non_loopback.prepare(store.acquire()),
        Err(EngineError::PreparationFailed { .. })
    ));

    // Valid snapshot prepares successfully, and RuntimeStore remains independent.
    let mut engine_ok = PingoraEngine::new(PingoraConfig::loopback(0))?;
    engine_ok.prepare(store.acquire())?;
    assert_eq!(engine_ok.state(), EngineState::Prepared);

    let next_snap = snapshot_for_endpoint(
        4,
        UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(18081)?),
    )?;
    store.publish(next_snap)?;
    assert_eq!(lease_1.generation(), RuntimeGeneration::new(1));
    assert_eq!(store.active_generation(), RuntimeGeneration::new(4));

    Ok(())
}

#[test]
fn lifecycle_transitions_and_bind_failure_semantics() -> Result<(), Box<dyn Error>> {
    let store = RuntimeStore::new(snapshot_for_endpoint(
        1,
        UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(18082)?),
    )?);

    // Invalid transitions before prepare/start.
    let mut engine = PingoraEngine::new(PingoraConfig::loopback(0))?;
    assert_eq!(engine.state(), EngineState::Created);
    assert_eq!(engine.bound_listen_addr(), None);
    assert!(matches!(
        engine.start(),
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Created,
            action: EngineAction::Start,
        })
    ));
    assert!(matches!(
        engine.request_shutdown(),
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Created,
            action: EngineAction::RequestShutdown,
        })
    ));

    engine.prepare(store.acquire())?;
    assert_eq!(engine.state(), EngineState::Prepared);
    assert_eq!(engine.bound_listen_addr(), None);
    assert!(matches!(
        engine.prepare(store.acquire()),
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Prepared,
            action: EngineAction::Prepare,
        })
    ));
    assert!(matches!(
        engine.request_shutdown(),
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Prepared,
            action: EngineAction::RequestShutdown,
        })
    ));

    // Port-in-use bind failure transitions to Failed and never reports Running.
    let occupied = TcpListener::bind("127.0.0.1:0")?;
    let occupied_port = occupied.local_addr()?.port();
    let mut fail_engine = PingoraEngine::new(PingoraConfig::loopback(occupied_port))?;
    fail_engine.prepare(store.acquire())?;
    let start_err = fail_engine.start();
    assert!(matches!(start_err, Err(EngineError::StartFailed { .. })));
    assert_eq!(fail_engine.state(), EngineState::Failed);
    assert_eq!(fail_engine.bound_listen_addr(), None);
    drop(occupied);

    Ok(())
}

#[test]
fn live_http11_smoke_proxy_and_clean_shutdown() -> Result<(), Box<dyn Error>> {
    let upstream = LocalFixtureUpstream::start("200 OK", "hello-from-taiz-upstream")?;
    let upstream_ep = UpstreamEndpoint::new(
        Scheme::Http,
        Host::Ipv4(Ipv4Addr::LOCALHOST),
        Port::new(upstream.addr().port())?,
    );
    let store = RuntimeStore::new(snapshot_for_endpoint(1, upstream_ep)?);

    let mut engine = PingoraEngine::new(PingoraConfig::loopback(0))?;
    engine.prepare(store.acquire())?;
    engine.start()?;
    assert_eq!(engine.state(), EngineState::Running);

    // Repeated start rejected while Running.
    assert!(matches!(
        engine.start(),
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Running,
            action: EngineAction::Start,
        })
    ));

    let listen_addr = engine
        .bound_listen_addr()
        .ok_or("expected bound listener address while Running")?;

    let response = send_http_request(listen_addr, "/smoke-check")?;
    assert!(
        response.starts_with("HTTP/1.1 200 OK\r\n"),
        "unexpected response: {response:?}"
    );
    assert!(
        response.contains("x-upstream: taiz-fixture")
            || response.contains("X-Upstream: taiz-fixture")
    );
    assert!(response.ends_with("hello-from-taiz-upstream"));

    let seen_req = upstream.seen_rx.recv_timeout(IO_TIMEOUT)?;
    assert!(seen_req.starts_with("GET /smoke-check HTTP/1.1\r\n"));

    // Stop engine and verify listener no longer accepts connections; repeated shutdown is idempotent.
    let receipt = engine.request_shutdown()?;
    assert_eq!(receipt.state(), EngineState::Stopped);
    assert!(!receipt.already_requested());
    assert!(!receipt.connections_drained());
    assert_eq!(engine.state(), EngineState::Stopped);
    assert_eq!(engine.bound_listen_addr(), None);

    let repeat_receipt = engine.request_shutdown()?;
    assert_eq!(repeat_receipt.state(), EngineState::Stopped);
    assert!(repeat_receipt.already_requested());

    let connect_after_stop = TcpStream::connect_timeout(&listen_addr, Duration::from_millis(500));
    assert!(
        connect_after_stop.is_err(),
        "listener should not accept connections after shutdown"
    );

    Ok(())
}

#[test]
fn live_http11_upstream_connection_failure_returns_502() -> Result<(), Box<dyn Error>> {
    // Allocate an ephemeral port and immediately close it so upstream connection fails with ECONNREFUSED.
    let closed_port = {
        let tmp = TcpListener::bind("127.0.0.1:0")?;
        tmp.local_addr()?.port()
    };

    let upstream_ep = UpstreamEndpoint::new(
        Scheme::Http,
        Host::Ipv4(Ipv4Addr::LOCALHOST),
        Port::new(closed_port)?,
    );
    let store = RuntimeStore::new(snapshot_for_endpoint(1, upstream_ep)?);

    let mut engine = PingoraEngine::new(PingoraConfig::loopback(0))?;
    engine.prepare(store.acquire())?;
    engine.start()?;

    let listen_addr = engine
        .bound_listen_addr()
        .ok_or("expected bound listener address")?;
    let response = send_http_request(listen_addr, "/unreachable")?;
    assert!(
        response.starts_with("HTTP/1.1 502 "),
        "expected 502 Bad Gateway on refused upstream, got: {response:?}"
    );

    let receipt = engine.request_shutdown()?;
    assert_eq!(receipt.state(), EngineState::Stopped);

    Ok(())
}

#[test]
fn dropping_running_engine_stops_listener_without_leak() -> Result<(), Box<dyn Error>> {
    let upstream = LocalFixtureUpstream::start("200 OK", "ok")?;
    let upstream_ep = UpstreamEndpoint::new(
        Scheme::Http,
        Host::Ipv4(Ipv4Addr::LOCALHOST),
        Port::new(upstream.addr().port())?,
    );
    let store = RuntimeStore::new(snapshot_for_endpoint(1, upstream_ep)?);

    let listen_addr = {
        let mut engine = PingoraEngine::new(PingoraConfig::loopback(0))?;
        engine.prepare(store.acquire())?;
        engine.start()?;
        engine
            .bound_listen_addr()
            .ok_or("expected bound listener address")?
    };

    assert!(
        TcpStream::connect_timeout(&listen_addr, Duration::from_millis(500)).is_err(),
        "listener should be closed after PingoraEngine drop"
    );

    Ok(())
}
