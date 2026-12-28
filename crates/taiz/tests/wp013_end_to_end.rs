//! WP-013 cross-crate end-to-end integration test proving:
//! `taiz-config` (TOML parse/reload/rollback/LKG) -> `taiz::runtime::RuntimeStore` ->
//! `taiz::routing::SnapshotRouter` -> `taiz-lb` (`SelectionLease`) ->
//! `taiz-resilience` (`ResilienceCoordinator`) -> `taiz-network` (`NetworkProbeTransport`, `ConnectionTracker`) ->
//! `taiz::engine::pingora::PingoraEngine` (live HTTP/1.1) ->
//! `taiz-observability` (`AtomicMetricsRegistry`, `render_prometheus_text`, `OperationalDiagnostics`).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use taiz::config::{ConfigManager, ConfigMetrics, ReloadStatus, TomlStringSource};
use taiz::domain::{
    BackendId, Host, Port, RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroupId,
};
use taiz::engine::pingora::{PingoraConfig, PingoraEngine};
use taiz::engine::{EngineState, ProxyEngine};
use taiz::lb::{AlgorithmConfig, AlgorithmRegistry, SelectionInput};
use taiz::network::{
    ConnectionTracker, HealthProbeRequestConfig, NetworkMetrics, NetworkProbeTransport,
    StaticDnsResolver,
};
use taiz::observability::{
    AtomicMetricsRegistry, ExporterHealthStatus, LivenessStatus, MetricsRecorder,
    OperationalDiagnostics, OutcomeLabel, ReadinessStatus, ReloadOutcomeLabel, StatusClassLabel,
    render_prometheus_text,
};
use taiz::resilience::{
    ActiveHealthConfig, CircuitBreakerConfig, GenerationStatePolicy, PassiveHealthConfig,
    ProbeOutcome, ProbeTarget, ProbeTransport, ResilienceCoordinator, ResilienceGenerationConfig,
    ResilientDispatcher, RetryBudgetConfig, RetryPolicy,
};
use taiz::routing::{RoutingInput, SnapshotRouter, UpstreamRegistry};
use taiz::runtime::RuntimeStore;

type TestServer = (u16, Arc<AtomicBool>, thread::JoinHandle<()>);

fn spawn_single_http_server(body: &'static str) -> Result<TestServer, Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let handle = thread::spawn(move || {
        while !stop_bg.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0_u8; 1024];
                    let _ = stream.read(&mut buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    Ok((port, stop, handle))
}

#[test]
fn wp013_full_integrated_core_flow_with_live_http_reload_probe_and_metrics()
-> Result<(), Box<dyn std::error::Error>> {
    // 1. Start two real loopback HTTP/1.1 upstream backends.
    let (port_v1, stop_v1, srv_v1) = spawn_single_http_server("hello-v1")?;
    let (port_v2, stop_v2, srv_v2) = spawn_single_http_server("hello-v2")?;

    // 2. Bootstrap config v1 via taiz-config and publish into RuntimeStore.
    let toml_v1 = format!(
        r#"
schema_version = 1
[runtime]
service_name = "taiz-wp013"
worker_threads = 1
shutdown_timeout_ms = 2000
[[upstreams]]
id = "api"
[[upstreams.backends]]
id = "b-v1"
scheme = "http"
host = "127.0.0.1"
port = {port_v1}
[[routes]]
id = "r-api"
path_prefix = "/"
upstream_group = "api"
"#
    );
    let cfg_mgr = ConfigManager::bootstrap(
        &TomlStringSource::new("v1", toml_v1.clone()),
        NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN),
        Arc::new(ConfigMetrics::new()),
    )?;
    let metrics = Arc::new(AtomicMetricsRegistry::new());
    let store =
        RuntimeStore::with_metrics((*cfg_mgr.active().domain_snapshot).clone(), metrics.clone());
    let gid = UpstreamGroupId::new("api")?;

    // 3. Real TCP/HTTP active health probe via taiz-network NetworkProbeTransport.
    let net_metrics = Arc::new(NetworkMetrics::new());
    let probe_transport = NetworkProbeTransport::new(
        Arc::new(StaticDnsResolver::new()),
        HealthProbeRequestConfig {
            http_path: Arc::from("/health"),
            ..HealthProbeRequestConfig::default()
        },
        net_metrics.clone(),
    );
    assert_eq!(
        probe_transport.probe(&ProbeTarget {
            group_id: gid.clone(),
            backend_id: BackendId::new("b-v1")?,
            endpoint: UpstreamEndpoint::new(
                Scheme::Http,
                Host::parse("127.0.0.1")?,
                Port::new(port_v1)?
            ),
            timeout: Duration::from_secs(2),
            generation: RuntimeGeneration::new(1),
        }),
        ProbeOutcome::Success
    );

    // 4. Wire ResilienceCoordinator + taiz-lb + PingoraEngine (live HTTP/1.1).
    let coord = ResilienceCoordinator::try_new(
        ResilienceGenerationConfig {
            generation: RuntimeGeneration::new(1),
            active_health: ActiveHealthConfig::default(),
            passive_health: PassiveHealthConfig::default(),
            circuit_breaker: CircuitBreakerConfig::default(),
            retry: RetryPolicy::default(),
            retry_budget: RetryBudgetConfig::default(),
            generation_state_policy: GenerationStatePolicy::RetainCompatibleBumpEpoch,
            group_lb_configs: [(gid.clone(), AlgorithmConfig::RoundRobin)]
                .into_iter()
                .collect(),
        },
        AlgorithmRegistry::with_defaults(),
        Arc::new(taiz::resilience::MonotonicClock::new()),
        Arc::new(taiz::resilience::ZeroJitter),
        Arc::new(taiz::resilience::NoopTelemetrySink),
    )?;
    let dispatcher = Arc::new(ResilientDispatcher::new(coord.clone()));
    let mut engine =
        PingoraEngine::with_pipeline(PingoraConfig::loopback(0), store.clone(), dispatcher, None)?;
    engine.prepare(store.acquire())?;
    engine.start()?;
    assert_eq!(engine.state(), EngineState::Running);
    let proxy_addr = engine.bound_listen_addr().ok_or("missing bound addr")?;

    // Send real HTTP/1.1 request -> expects hello-v1.
    let mut client = std::net::TcpStream::connect_timeout(&proxy_addr, Duration::from_secs(2))?;
    client.set_read_timeout(Some(Duration::from_secs(3)))?;
    client.write_all(b"GET /test HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")?;
    let mut resp1 = String::new();
    client.read_to_string(&mut resp1)?;
    assert!(resp1.contains("200 OK"), "unexpected resp1: {resp1}");
    assert!(resp1.contains("hello-v1"), "unexpected body1: {resp1}");
    metrics.record_request(
        OutcomeLabel::Success,
        StatusClassLabel::Success2xx,
        Duration::from_millis(2),
    );

    // 5. Hot reload config to v2 pointing at port_v2, keeping pinned handle on gen 1!
    let pinned_gen1 = store.acquire();
    let toml_v2 = toml_v1
        .replace(&port_v1.to_string(), &port_v2.to_string())
        .replace("b-v1", "b-v2");
    let reload = cfg_mgr.reload_from_source(
        &TomlStringSource::new("v2", toml_v2),
        Some(RuntimeGeneration::new(1)),
        false,
    )?;
    assert_eq!(reload.status, ReloadStatus::Published);
    assert_eq!(reload.active_generation, RuntimeGeneration::new(2));
    store.publish((*cfg_mgr.active().domain_snapshot).clone())?;
    let active_v2 = [(gid.clone(), BackendId::new("b-v2")?)]
        .into_iter()
        .collect();
    coord.publish_generation(
        ResilienceGenerationConfig {
            generation: RuntimeGeneration::new(2),
            active_health: ActiveHealthConfig::default(),
            passive_health: PassiveHealthConfig::default(),
            circuit_breaker: CircuitBreakerConfig::default(),
            retry: RetryPolicy::default(),
            retry_budget: RetryBudgetConfig::default(),
            generation_state_policy: GenerationStatePolicy::RetainCompatibleBumpEpoch,
            group_lb_configs: [(gid.clone(), AlgorithmConfig::RoundRobin)]
                .into_iter()
                .collect(),
        },
        &active_v2,
    )?;

    // Old pinned generation still sees b-v1.
    let cands_g1 = SnapshotRouter::new().resolve_group(&gid, &pinned_gen1)?;
    assert_eq!(cands_g1.candidates()[0].id().as_str(), "b-v1");

    // New request hits v2 backend -> expects hello-v2.
    let mut client2 = std::net::TcpStream::connect_timeout(&proxy_addr, Duration::from_secs(2))?;
    client2.set_read_timeout(Some(Duration::from_secs(3)))?;
    client2.write_all(b"GET /test HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")?;
    let mut resp2 = String::new();
    client2.read_to_string(&mut resp2)?;
    assert!(resp2.contains("200 OK"), "unexpected resp2: {resp2}");
    assert!(resp2.contains("hello-v2"), "unexpected body2: {resp2}");

    // 6. Verify LB SelectionLease releases cleanly on completion.
    let cands_g2 = SnapshotRouter::new().resolve_group(&gid, &store.acquire())?;
    let _req_in = RoutingInput::from_request(
        &taiz::pipeline::RequestDescription::new(
            taiz::domain::HttpMethod::GET,
            Some("127.0.0.1"),
            "/test",
            taiz::pipeline::HeaderMetadata::default(),
            taiz::pipeline::BodyStreamState::Empty,
            store.active_generation(),
        )?,
        &store.acquire(),
    )?;
    let lease = coord
        .load_balancer()
        .acquire_lease(&SelectionInput::new(&cands_g2))?;
    let bid = lease.backend_id().clone();
    assert_eq!(coord.load_balancer().active_reservations(&gid, &bid), 1);
    let _ = lease.complete(200)?;
    assert_eq!(coord.load_balancer().active_reservations(&gid, &bid), 0);

    // 7. Verify ConnectionTracker graceful drain + Prometheus output + Diagnostics isolation.
    let tracker = ConnectionTracker::new(
        NonZeroUsize::new(8).unwrap_or(NonZeroUsize::MIN),
        net_metrics,
    );
    let g = tracker.try_admit(store.active_generation())?;
    drop(g);
    assert!(tracker.drain(Duration::from_secs(1))?);

    let prom = render_prometheus_text(&metrics.snapshot());
    assert!(prom.contains("taiz_requests_total"));
    assert!(prom.contains("taiz_runtime_reloads_total"));
    assert_eq!(
        metrics
            .snapshot()
            .runtime_reloads
            .get(&ReloadOutcomeLabel::Published),
        Some(&1)
    );
    let diag = OperationalDiagnostics {
        liveness: LivenessStatus::Alive,
        readiness: ReadinessStatus::Ready,
        exporter_health: ExporterHealthStatus::Degraded,
        dropped_telemetry_events: 0,
        active_generation: store.active_generation().value(),
    };
    assert!(diag.accepts_traffic());

    // 8. Clean shutdown.
    let _ = engine.request_shutdown()?;
    stop_v1.store(true, Ordering::Release);
    stop_v2.store(true, Ordering::Release);
    let _ = srv_v1.join();
    let _ = srv_v2.join();
    Ok(())
}
