//! Comprehensive tests for WP-009 Health & Resilience Engine (`health-resilience-v1`).

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, HttpMethod, PathPrefix, Port, Route, RouteId,
    RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::engine::pingora::{PingoraConfig, PingoraEngine};
use taiz::engine::{EngineState, ProxyEngine};
use taiz::lb::AlgorithmConfig;
use taiz::pipeline::{BodyStreamState, HeaderMetadata, RequestDescription};
use taiz::resilience::{
    ActiveHealthConfig, ActiveProbeScheduler, BodyReplayability, CircuitBreakerConfig,
    CircuitBreakerRegistry, CircuitState, FixedPercentJitter, GenerationStatePolicy,
    HealthRegistry, HealthStatus, InitialHealthPolicy, ManualClock, NoRetryReason,
    PassiveHealthConfig, PassiveOutcome, ProbeOutcome, ProbeTarget, ProbeTransport,
    ResilienceCoordinator, ResilienceErrorCode, ResilienceEvent, ResilienceGenerationConfig,
    ResilienceTelemetrySink, ResilientDispatcher, RetryBudget, RetryBudgetConfig, RetryBudgetScope,
    RetryDecision, RetryDecisionEngine, RetryEvaluationInput, RetryFailureKind, RetryPolicy,
    RetryRequestInfo, TelemetryDeliveryError, TimeoutPolicy, ZeroJitter,
};

fn retry_req(req: &RequestDescription, body_is_replayable: bool) -> RetryRequestInfo {
    let body = match req.body_state() {
        BodyStreamState::Empty => BodyReplayability::Empty,
        _ if body_is_replayable => BodyReplayability::BufferedReplayable,
        _ => BodyReplayability::NonReplayableStream,
    };
    RetryRequestInfo {
        method: req.method().clone(),
        body,
    }
}
use taiz::routing::{SnapshotRouter, UpstreamCandidates, UpstreamRegistry};
use taiz::runtime::RuntimeStore;

const IO_TIMEOUT: Duration = Duration::from_secs(3);

fn endpoint(port: u16) -> Result<UpstreamEndpoint, Box<dyn Error>> {
    Ok(UpstreamEndpoint::new(
        Scheme::Http,
        Host::parse("127.0.0.1")?,
        Port::new(port)?,
    ))
}

fn candidates_for(
    group_name: &str,
    generation: u64,
    specs: &[(&str, u16)],
) -> Result<UpstreamCandidates, Box<dyn Error>> {
    let gid = UpstreamGroupId::new(group_name)?;
    let mut backends = Vec::with_capacity(specs.len());
    for (id, port) in specs {
        backends.push(Backend::new(BackendId::new(*id)?, endpoint(*port)?));
    }
    let group = UpstreamGroup::new(gid.clone(), backends)?;
    let route = Route::new(
        RouteId::new("route-0")?,
        None,
        PathPrefix::root(),
        [],
        gid.clone(),
    );
    let snap = DomainSnapshot::new(RuntimeGeneration::new(generation), [route], [group])?;
    let handle = RuntimeStore::new(snap).acquire();
    Ok(SnapshotRouter::new().resolve_group(&gid, &handle)?)
}

fn make_request(
    method: HttpMethod,
    body_state: BodyStreamState,
) -> Result<RequestDescription, Box<dyn Error>> {
    Ok(RequestDescription::new(
        method,
        Some("resilience.taiz.invalid"),
        "/api/items",
        HeaderMetadata::default(),
        body_state,
        RuntimeGeneration::new(1),
    )?)
}

struct FailingTelemetrySink;

impl ResilienceTelemetrySink for FailingTelemetrySink {
    fn record_event(&self, _event: &ResilienceEvent) -> Result<(), TelemetryDeliveryError> {
        Err(TelemetryDeliveryError)
    }
}

struct RecordingTelemetrySink {
    events: Mutex<Vec<ResilienceEvent>>,
}

impl RecordingTelemetrySink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            events: Mutex::new(Vec::new()),
        })
    }
}

impl ResilienceTelemetrySink for RecordingTelemetrySink {
    fn record_event(&self, event: &ResilienceEvent) -> Result<(), TelemetryDeliveryError> {
        if let Ok(mut guard) = self.events.lock() {
            guard.push(event.clone());
        }
        Ok(())
    }
}

struct BlockedProbeHook {
    backend_id: BackendId,
    gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
    entered_tx: mpsc::Sender<()>,
}

struct ScriptedProbeTransport {
    responses: Mutex<BTreeMap<BackendId, ProbeOutcome>>,
    blocked_backend: Option<BlockedProbeHook>,
    calls: Mutex<Vec<BackendId>>,
}

impl ScriptedProbeTransport {
    fn blocking_one(
        slow_id: BackendId,
        gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
        entered_tx: mpsc::Sender<()>,
    ) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(BTreeMap::new()),
            blocked_backend: Some(BlockedProbeHook {
                backend_id: slow_id,
                gate,
                entered_tx,
            }),
            calls: Mutex::new(Vec::new()),
        })
    }
}

impl ProbeTransport for ScriptedProbeTransport {
    fn probe(&self, target: &ProbeTarget) -> ProbeOutcome {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(target.backend_id.clone());
        }
        if let Some(hook) = &self.blocked_backend
            && target.backend_id == hook.backend_id
        {
            let _ = hook.entered_tx.send(());
            let (lock, cv) = &*hook.gate;
            if let Ok(mut released) = lock.lock() {
                while !*released {
                    let Ok(next) = cv.wait(released) else {
                        break;
                    };
                    released = next;
                }
            }
            return ProbeOutcome::Timeout;
        }
        self.responses
            .lock()
            .ok()
            .and_then(|m| m.get(&target.backend_id).copied())
            .unwrap_or(ProbeOutcome::Success)
    }
}

struct LoopbackServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl LoopbackServer {
    fn start<F>(handler: F) -> Result<Self, Box<dyn Error>>
    where
        F: Fn(TcpStream) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handler = Arc::new(handler);

        let join = thread::spawn(move || {
            while !stop_flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                        let h = Arc::clone(&handler);
                        thread::spawn(move || h(stream));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            addr,
            stop,
            join: Some(join),
        })
    }

    fn port(&self) -> u16 {
        self.addr.port()
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(100));
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn free_closed_port() -> Result<u16, Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn read_http_head(stream: &mut TcpStream) -> String {
    let mut buf = [0_u8; 4096];
    let mut data = Vec::new();
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if data.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

fn send_raw_and_read_all(addr: SocketAddr, req: &[u8]) -> Result<String, Box<dyn Error>> {
    let mut stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(req)?;
    stream.flush()?;
    let mut out = Vec::new();
    stream.read_to_end(&mut out)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[test]
fn health_state_machine_thresholds_classification_epochs_and_cleanup() -> Result<(), Box<dyn Error>>
{
    let clock = Arc::new(ManualClock::at(Duration::from_secs(100)));
    let gid = UpstreamGroupId::new("g-health")?;
    let b1 = BackendId::new("b1")?;
    let b2 = BackendId::new("b2")?;
    let gen1 = RuntimeGeneration::new(1);

    // 1. Unknown/Initial RequireHealthy vs TreatUnknownAsEligible, plus telemetry outage tolerance.
    let active_strict = ActiveHealthConfig {
        healthy_threshold: NonZeroU32::new(2).ok_or("nz")?,
        unhealthy_threshold: NonZeroU32::new(2).ok_or("nz")?,
        initial_policy: InitialHealthPolicy::RequireHealthy,
        ..ActiveHealthConfig::default()
    };
    let passive_strict = PassiveHealthConfig {
        unhealthy_failure_threshold: NonZeroU32::new(2).ok_or("nz")?,
        initial_policy: InitialHealthPolicy::RequireHealthy,
        ..PassiveHealthConfig::default()
    };
    let reg = HealthRegistry::try_new(
        active_strict,
        passive_strict,
        GenerationStatePolicy::RetainCompatibleBumpEpoch,
        clock.clone(),
        Arc::new(FailingTelemetrySink),
    )?;

    assert_eq!(reg.inspect(&gid, &b1, gen1)?.0, HealthStatus::Unknown);
    assert!(!reg.is_eligible(&gid, &b1, gen1)?);

    // InfrastructureError is distinct from Timeout/FailedStatus: never heals and doesn't trip timeout count.
    let tok_infra = reg.issue_probe_token(&gid, &b1, gen1)?;
    assert_eq!(
        reg.record_probe_outcome(&tok_infra, ProbeOutcome::InfrastructureError)?,
        HealthStatus::Unknown
    );

    // Requires 2 consecutive Success probes to become Healthy.
    let tok1 = reg.issue_probe_token(&gid, &b1, gen1)?;
    assert_eq!(
        reg.record_probe_outcome(&tok1, ProbeOutcome::Success)?,
        HealthStatus::Unknown
    );
    let tok2 = reg.issue_probe_token(&gid, &b1, gen1)?;
    assert_eq!(
        reg.record_probe_outcome(&tok2, ProbeOutcome::Success)?,
        HealthStatus::Healthy
    );
    assert!(reg.is_eligible(&gid, &b1, gen1)?);

    // Passive classification: 500/503 do NOT trigger failure by default; client cancellations are neutral.
    for _ in 0..5 {
        assert_eq!(
            reg.record_passive_outcome(&gid, &b1, gen1, PassiveOutcome::ResponseStatus(503))?,
            HealthStatus::Healthy
        );
        assert_eq!(
            reg.record_passive_outcome(&gid, &b1, gen1, PassiveOutcome::ClientCancelled)?,
            HealthStatus::Healthy
        );
        assert_eq!(
            reg.record_passive_outcome(&gid, &b1, gen1, PassiveOutcome::ClientError)?,
            HealthStatus::Healthy
        );
    }

    // Interleaved passive ConnectFailed + Success resets consecutive failure count;
    // two consecutive ConnectFailed transitions Healthy -> Unhealthy.
    assert_eq!(
        reg.record_passive_outcome(&gid, &b1, gen1, PassiveOutcome::ConnectFailed)?,
        HealthStatus::Healthy
    );
    assert_eq!(
        reg.record_passive_outcome(&gid, &b1, gen1, PassiveOutcome::ResponseStatus(200))?,
        HealthStatus::Healthy
    );
    assert_eq!(
        reg.record_passive_outcome(&gid, &b1, gen1, PassiveOutcome::ConnectFailed)?,
        HealthStatus::Healthy
    );
    assert_eq!(
        reg.record_passive_outcome(&gid, &b1, gen1, PassiveOutcome::UpstreamTimeout)?,
        HealthStatus::Unhealthy
    );
    assert!(!reg.is_eligible(&gid, &b1, gen1)?);

    // Probe timeout counts toward active unhealthy_threshold.
    let tok_b2 = reg.issue_probe_token(&gid, &b2, gen1)?;
    assert_eq!(
        reg.record_probe_outcome(&tok_b2, ProbeOutcome::Timeout)?,
        HealthStatus::Unknown
    );
    assert_eq!(
        reg.record_probe_outcome(&tok_b2, ProbeOutcome::Timeout)?,
        HealthStatus::Unhealthy
    );

    // Explicit status passive list marks only listed status as unhealthy.
    let mut listed = BTreeSet::new();
    listed.insert(503);
    let reg_explicit = HealthRegistry::with_defaults(
        ActiveHealthConfig::default(),
        PassiveHealthConfig {
            unhealthy_failure_threshold: NonZeroU32::new(1).ok_or("nz")?,
            unhealthy_statuses: listed,
            ..PassiveHealthConfig::default()
        },
    )?;
    assert_eq!(
        reg_explicit.record_passive_outcome(
            &gid,
            &b1,
            gen1,
            PassiveOutcome::ResponseStatus(500)
        )?,
        HealthStatus::Unknown
    );
    assert_eq!(
        reg_explicit.record_passive_outcome(
            &gid,
            &b1,
            gen1,
            PassiveOutcome::ResponseStatus(503)
        )?,
        HealthStatus::Unhealthy
    );

    // Reconciling gen2 removes b2 (bounded cleanup) and bumps b1 epoch so old tok1 fails with StaleEpoch.
    let gen2 = RuntimeGeneration::new(2);
    let active_gen2 = [(gid.clone(), b1.clone())].into_iter().collect();
    let removed = reg.reconcile_backends(gen2, &active_gen2)?;
    assert_eq!(removed, 1);
    assert_eq!(reg.tracked_backend_count()?, 1);

    let stale_err = reg
        .record_probe_outcome(&tok1, ProbeOutcome::Success)
        .err()
        .ok_or("expected StaleEpoch")?;
    assert_eq!(stale_err.code(), ResilienceErrorCode::StaleEpoch);
    // Retained policy preserved Unhealthy for b1 across bump.
    assert_eq!(reg.inspect(&gid, &b1, gen2)?.0, HealthStatus::Unhealthy);

    // ResetOnNewGeneration policy resets status back to Unknown on gen2.
    let reg_reset = HealthRegistry::try_new(
        ActiveHealthConfig::default(),
        PassiveHealthConfig {
            unhealthy_failure_threshold: NonZeroU32::new(1).ok_or("nz")?,
            ..PassiveHealthConfig::default()
        },
        GenerationStatePolicy::ResetOnNewGeneration,
        clock,
        RecordingTelemetrySink::new(),
    )?;
    assert_eq!(
        reg_reset.record_passive_outcome(&gid, &b1, gen1, PassiveOutcome::ConnectFailed)?,
        HealthStatus::Unhealthy
    );
    reg_reset.reconcile_backends(gen2, &active_gen2)?;
    assert_eq!(reg_reset.inspect(&gid, &b1, gen2)?.0, HealthStatus::Unknown);

    Ok(())
}

#[test]
fn active_probe_scheduler_bounds_jitter_isolation_and_shutdown() -> Result<(), Box<dyn Error>> {
    let clock = Arc::new(ManualClock::at(Duration::from_secs(1)));
    let gid = UpstreamGroupId::new("g-probes")?;
    let gen1 = RuntimeGeneration::new(1);

    // 1. Validate clock interval + deterministic jitter scheduling (`50%` of `2s` = `1s` -> due at +6s).
    let cfg = ActiveHealthConfig {
        interval: Duration::from_secs(5),
        timeout: Duration::from_secs(1),
        healthy_threshold: NonZeroU32::new(1).ok_or("nz")?,
        unhealthy_threshold: NonZeroU32::new(1).ok_or("nz")?,
        max_jitter: Duration::from_secs(2),
        max_concurrent_probes: NonZeroUsize::new(2).ok_or("nz")?,
        max_queued_probes: NonZeroUsize::new(2).ok_or("nz")?,
        initial_policy: InitialHealthPolicy::TreatUnknownAsEligible,
    };
    let reg = Arc::new(HealthRegistry::try_new(
        cfg,
        PassiveHealthConfig::default(),
        GenerationStatePolicy::RetainCompatibleBumpEpoch,
        clock.clone(),
        RecordingTelemetrySink::new(),
    )?);

    let b1 = BackendId::new("b-fast")?;
    let b2 = BackendId::new("b-slow")?;
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let (entered_tx, entered_rx) = mpsc::channel();
    let transport = ScriptedProbeTransport::blocking_one(b2.clone(), Arc::clone(&gate), entered_tx);

    let scheduler = ActiveProbeScheduler::start(
        Arc::clone(&reg),
        Arc::clone(&transport) as Arc<dyn ProbeTransport>,
        clock.clone(),
        Arc::new(FixedPercentJitter::new(50)),
    )?;

    // Before first probe, `b1` is immediately due.
    assert!(scheduler.is_probe_due(&gid, &b1, gen1)?);

    // Schedule blocking slow probe on worker 1 (`b-slow`).
    scheduler.schedule_candidate(
        &gid,
        gen1,
        &taiz::routing::BackendCandidate::new(b2.clone(), endpoint(9002)?),
    )?;
    entered_rx.recv_timeout(IO_TIMEOUT)?;

    // Worker 2 handles `b-fast` immediately without being blocked by slow probe `b-slow`!
    scheduler.schedule_candidate(
        &gid,
        gen1,
        &taiz::routing::BackendCandidate::new(b1.clone(), endpoint(9001)?),
    )?;
    let deadline = std::time::Instant::now() + IO_TIMEOUT;
    while reg.inspect(&gid, &b1, gen1)?.0 != HealthStatus::Healthy
        && std::time::Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(reg.inspect(&gid, &b1, gen1)?.0, HealthStatus::Healthy);

    // After completion at t=1s, `due` with interval=5s and jitter=50% of 2s (1s) => t=7s.
    assert!(!scheduler.is_probe_due(&gid, &b1, gen1)?);
    clock.advance(Duration::from_secs(5)); // t=6s -> still before 7s
    assert!(!scheduler.is_probe_due(&gid, &b1, gen1)?);
    clock.advance(Duration::from_secs(1)); // t=7s -> due!
    assert!(scheduler.is_probe_due(&gid, &b1, gen1)?);

    // Bounded queue test: block 2nd worker too or verify bounded capacity enforcement on tight queue=1.
    let small_reg = Arc::new(HealthRegistry::with_defaults(
        ActiveHealthConfig {
            max_concurrent_probes: NonZeroUsize::new(1).ok_or("nz")?,
            max_queued_probes: NonZeroUsize::new(1).ok_or("nz")?,
            ..ActiveHealthConfig::default()
        },
        PassiveHealthConfig::default(),
    )?);
    let gate_small = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let (small_tx, small_rx) = mpsc::channel();
    let slow_only =
        ScriptedProbeTransport::blocking_one(b2.clone(), Arc::clone(&gate_small), small_tx);
    let small_sched = ActiveProbeScheduler::start_default(small_reg, slow_only)?;
    let cand_slow = taiz::routing::BackendCandidate::new(b2, endpoint(9002)?);
    // 1st picked up by worker 1 -> active.
    small_sched.schedule_candidate(&gid, gen1, &cand_slow)?;
    small_rx.recv_timeout(IO_TIMEOUT)?;
    // 2nd fills pending queue (cap=1).
    small_sched.schedule_candidate(&gid, gen1, &cand_slow)?;
    // 3rd must reject cleanly without unbounded growth.
    let full_err = small_sched
        .schedule_candidate(&gid, gen1, &cand_slow)
        .err()
        .ok_or("expected ProbeSchedulerRejected when bounded queue is full")?;
    assert_eq!(full_err.code(), ResilienceErrorCode::ProbeSchedulerRejected);

    // Shutdown drains within bound once workers release.
    {
        let (lock, cv) = &*gate;
        if let Ok(mut g) = lock.lock() {
            *g = true;
            cv.notify_all();
        }
    }
    {
        let (lock, cv) = &*gate_small;
        if let Ok(mut g) = lock.lock() {
            *g = true;
            cv.notify_all();
        }
    }
    assert!(scheduler.shutdown(IO_TIMEOUT)?);
    assert!(small_sched.shutdown(IO_TIMEOUT)?);

    // Reject further scheduling after shutdown.
    let post_stop = scheduler
        .schedule_candidate(
            &gid,
            gen1,
            &taiz::routing::BackendCandidate::new(b1, endpoint(9001)?),
        )
        .err()
        .ok_or("expected rejection after shutdown")?;
    assert_eq!(
        post_stop.code(),
        ResilienceErrorCode::ProbeSchedulerRejected
    );

    Ok(())
}

#[test]
fn circuit_breaker_states_concurrency_half_open_and_stale_epochs() -> Result<(), Box<dyn Error>> {
    let clock = Arc::new(ManualClock::at(Duration::from_secs(10)));
    let telemetry = RecordingTelemetrySink::new();
    let cfg = CircuitBreakerConfig {
        failure_threshold: NonZeroU32::new(2).ok_or("nz")?,
        failure_window: Duration::from_secs(10),
        open_duration: Duration::from_secs(5),
        half_open_max_trials: NonZeroU32::new(2).ok_or("nz")?,
        half_open_success_threshold: NonZeroU32::new(2).ok_or("nz")?,
        ..CircuitBreakerConfig::default()
    };
    let breakers = Arc::new(CircuitBreakerRegistry::try_new(
        cfg,
        GenerationStatePolicy::RetainCompatibleBumpEpoch,
        clock.clone(),
        telemetry,
    )?);

    let gid = UpstreamGroupId::new("g-cb")?;
    let b1 = BackendId::new("b1")?;
    let b2 = BackendId::new("b2")?;
    let gen1 = RuntimeGeneration::new(1);

    // Failure outside window expires properly.
    let p0 = breakers.try_acquire_permit(&gid, &b1, gen1)?;
    assert_eq!(
        breakers.record_outcome(&p0, PassiveOutcome::ConnectFailed)?,
        CircuitState::Closed
    );
    clock.advance(Duration::from_secs(11)); // older failure expired from 10s window
    let p1 = breakers.try_acquire_permit(&gid, &b1, gen1)?;
    assert_eq!(
        breakers.record_outcome(&p1, PassiveOutcome::ConnectFailed)?,
        CircuitState::Closed
    );

    // Stale permit captured BEFORE trip vs second failure that trips Closed -> Open (bumping epoch 1 -> 2).
    let stale_permit = breakers.try_acquire_permit(&gid, &b1, gen1)?;
    let trip_permit = breakers.try_acquire_permit(&gid, &b1, gen1)?;
    assert_eq!(
        breakers.record_outcome(&trip_permit, PassiveOutcome::ConnectFailed)?,
        CircuitState::Open
    );

    // Unrelated backend b2 remains completely Closed.
    assert_eq!(breakers.inspect(&gid, &b2, gen1)?.0, CircuitState::Closed);

    // Open denies admission before open_duration elapses.
    let open_err = breakers
        .try_acquire_permit(&gid, &b1, gen1)
        .err()
        .ok_or("expected CircuitOpen")?;
    assert_eq!(open_err.code(), ResilienceErrorCode::CircuitOpen);

    // Old-epoch late outcome cannot corrupt Open/newer state!
    let stale_res = breakers
        .record_outcome(&stale_permit, PassiveOutcome::ResponseStatus(200))
        .err()
        .ok_or("expected StaleEpoch")?;
    assert_eq!(stale_res.code(), ResilienceErrorCode::StaleEpoch);
    assert_eq!(breakers.inspect(&gid, &b1, gen1)?.0, CircuitState::Open);

    // Advance past open_duration -> HalfOpen, admitting strictly at most 2 concurrent trials across 8 threads.
    clock.advance(Duration::from_secs(5));
    assert_eq!(breakers.inspect(&gid, &b1, gen1)?.0, CircuitState::HalfOpen);

    let admitted = Arc::new(Mutex::new(Vec::new()));
    let mut joins = Vec::new();
    for _ in 0..8 {
        let cb = Arc::clone(&breakers);
        let g = gid.clone();
        let b = b1.clone();
        let bag = Arc::clone(&admitted);
        joins.push(thread::spawn(move || {
            if let Ok(permit) = cb.try_acquire_permit(&g, &b, gen1)
                && let Ok(mut guard) = bag.lock()
            {
                guard.push(permit);
            }
        }));
    }
    for j in joins {
        j.join().map_err(|_| "trial thread panicked")?;
    }

    let permits = admitted.lock().map_err(|_| "lock poisoned")?.clone();
    assert_eq!(
        permits.len(),
        2,
        "half_open_max_trials=2 must never be exceeded"
    );
    assert!(permits.iter().all(|p| p.is_half_open_trial));
    assert!(!breakers.is_eligible_for_routing(&gid, &b1, gen1)?);

    // Client cancellation releases trial slot neutrally without closing or reopening.
    assert_eq!(
        breakers.record_outcome(&permits[0], PassiveOutcome::ClientCancelled)?,
        CircuitState::HalfOpen
    );
    assert!(breakers.is_eligible_for_routing(&gid, &b1, gen1)?);

    // Failed trial reopens immediately.
    assert_eq!(
        breakers.record_outcome(&permits[1], PassiveOutcome::UpstreamTimeout)?,
        CircuitState::Open
    );

    // Advance again -> 2 successful trials close the circuit.
    clock.advance(Duration::from_secs(5));
    let t1 = breakers.try_acquire_permit(&gid, &b1, gen1)?;
    assert_eq!(
        breakers.record_outcome(&t1, PassiveOutcome::ResponseStatus(200))?,
        CircuitState::HalfOpen
    );
    let t2 = breakers.try_acquire_permit(&gid, &b1, gen1)?;
    assert_eq!(
        breakers.record_outcome(&t2, PassiveOutcome::ResponseStatus(200))?,
        CircuitState::Closed
    );

    Ok(())
}

#[test]
fn retry_failover_safety_budgets_deadlines_and_generation_isolation() -> Result<(), Box<dyn Error>>
{
    let clock = Arc::new(ManualClock::at(Duration::from_secs(0)));
    let gid = UpstreamGroupId::new("g-retry")?;
    let b1 = BackendId::new("b1")?;
    let budget = Arc::new(RetryBudget::new(
        RetryBudgetConfig {
            max_tokens: NonZeroU32::new(2).ok_or("nz")?,
            refill_per_second: 0,
            scope: RetryBudgetScope::PerBackend,
        },
        clock.clone(),
    ));
    let policy = RetryPolicy {
        max_attempts: NonZeroU32::new(3).ok_or("nz")?,
        retry_on_connect_failed: true,
        retry_on_timeout: false,
        retry_on_protocol_failure: false,
        initial_backoff: Duration::from_millis(50),
        max_backoff: Duration::from_millis(80),
        max_jitter: Duration::from_millis(20),
        timeouts: TimeoutPolicy {
            connect_timeout: Duration::from_millis(100),
            per_try_timeout: Duration::from_millis(200),
            overall_deadline: Duration::from_millis(500),
            probe_timeout: Duration::from_millis(50),
        },
        ..RetryPolicy::default()
    };
    let engine = RetryDecisionEngine::try_new(
        policy,
        Arc::clone(&budget),
        clock.clone(),
        Arc::new(FixedPercentJitter::new(50)), // +10ms deterministic jitter
    )?;

    let req_get = make_request(HttpMethod::GET, BodyStreamState::Empty)?;
    let req_post = make_request(HttpMethod::POST, BodyStreamState::Empty)?;
    let req_get_body = make_request(HttpMethod::GET, BodyStreamState::FixedLength(16))?;

    // 1. Downstream cancel never retries.
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get, true),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::DownstreamCancelled,
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Deny {
            reason: NoRetryReason::DownstreamCancelled
        }
    );

    // 2. Post-commit never retries.
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get, true),
            response_committed: true,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Deny {
            reason: NoRetryReason::ResponseAlreadyCommitted
        }
    );

    // 3. Non-retryable failure (e.g. 500 or unconfigured timeout) never retries.
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get, false),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ResponseStatus(500),
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Deny {
            reason: NoRetryReason::NonRetryableFailure
        }
    );

    // 4. Non-idempotent method (POST) never retries.
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_post, true),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Deny {
            reason: NoRetryReason::NonIdempotentMethod
        }
    );

    // 5. Non-replayable body never retries.
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get_body, false),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Deny {
            reason: NoRetryReason::BodyNotReplayable
        }
    );

    // 6. Attempt 1 approved with delay = 50ms + 10ms = 60ms, remaining = 440ms. Consumes token 1.
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get, false),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Approve {
            next_attempt: 2,
            delay: Duration::from_millis(60),
            remaining_deadline: Duration::from_millis(440),
        }
    );

    // 7. Attempt 2 approved with capped delay = 80ms + 10ms = 90ms. Consumes token 2.
    clock.advance(Duration::from_millis(100));
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get, false),
            response_committed: false,
            attempts_made: 2,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Approve {
            next_attempt: 3,
            delay: Duration::from_millis(90),
            remaining_deadline: Duration::from_millis(310),
        }
    );

    // 8. Attempt 3 hits max_attempts=3.
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get, false),
            response_committed: false,
            attempts_made: 3,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Deny {
            reason: NoRetryReason::MaxAttemptsReached
        }
    );

    // 9. Budget exhausted for `b1` stops retries on fresh requests (`b2` has independent budget).
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get, false),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::from_millis(100),
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b1),
        })?,
        RetryDecision::Deny {
            reason: NoRetryReason::RetryBudgetExhausted
        }
    );

    // 10. Elapsed deadline stops retries on `b2` cleanly without underflow.
    let b2 = BackendId::new("b2")?;
    clock.advance(Duration::from_secs(2));
    assert_eq!(
        engine.evaluate(&RetryEvaluationInput {
            request: retry_req(&req_get, false),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b2),
        })?,
        RetryDecision::Deny {
            reason: NoRetryReason::DeadlineExhausted
        }
    );

    Ok(())
}

#[test]
fn eligibility_separation_boundaries_and_generation_pinning() -> Result<(), Box<dyn Error>> {
    // 1. Verify zero Pingora / Tokio / Hyper / taiz_lb / unsafe / unwrap / expect in `crates/taiz-resilience/src/`.
    let res_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../taiz-resilience/src");
    for entry in fs::read_dir(&res_dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            let content = fs::read_to_string(&path)?;
            for forbidden in [
                "pingora", "tokio", "hyper", "taiz_lb", "unsafe", ".unwrap(", ".expect(",
            ] {
                assert!(
                    !content.contains(forbidden),
                    "forbidden token {forbidden:?} found in {}",
                    path.display()
                );
            }
        }
    }

    // 2. Healthy+Open circuit and Unhealthy+Closed circuit independence, plus WP-008 delegation.
    let gid = UpstreamGroupId::new("g-sep")?;
    let b1 = BackendId::new("b1")?;
    let b2 = BackendId::new("b2")?;
    let gen1 = RuntimeGeneration::new(1);

    let mut lb_map_g1 = BTreeMap::new();
    lb_map_g1.insert(gid.clone(), AlgorithmConfig::RoundRobin);

    let clock = Arc::new(ManualClock::at(Duration::from_secs(0)));
    let coord = ResilienceCoordinator::try_new(
        ResilienceGenerationConfig {
            generation: gen1,
            active_health: ActiveHealthConfig::default(),
            passive_health: PassiveHealthConfig::default(),
            circuit_breaker: CircuitBreakerConfig {
                failure_threshold: NonZeroU32::new(1).ok_or("nz")?,
                ..CircuitBreakerConfig::default()
            },
            retry: RetryPolicy::default(),
            retry_budget: RetryBudgetConfig::default(),
            generation_state_policy: GenerationStatePolicy::RetainCompatibleBumpEpoch,
            group_lb_configs: lb_map_g1.clone(),
        },
        taiz::lb::AlgorithmRegistry::with_defaults(),
        clock.clone(),
        Arc::new(ZeroJitter),
        Arc::new(FailingTelemetrySink),
    )?;

    // Mark b1 Healthy via probe, then trip its circuit Open -> Healthy + Open => excluded.
    let tok = coord.health().issue_probe_token(&gid, &b1, gen1)?;
    assert_eq!(
        coord
            .health()
            .record_probe_outcome(&tok, ProbeOutcome::Success)?,
        HealthStatus::Healthy
    );
    let perm = coord.breakers().try_acquire_permit(&gid, &b1, gen1)?;
    assert_eq!(
        coord
            .breakers()
            .record_outcome(&perm, PassiveOutcome::ConnectFailed)?,
        CircuitState::Open
    );
    assert_eq!(
        coord.health().inspect(&gid, &b1, gen1)?.0,
        HealthStatus::Healthy
    );
    assert_eq!(
        coord.breakers().inspect(&gid, &b1, gen1)?.0,
        CircuitState::Open
    );

    // b2 remains Unknown + Closed; selection picks b2 exclusively (never revives b1).
    let cands_g1 = candidates_for("g-sep", 1, &[("b1", 9001), ("b2", 9002)])?;
    for _ in 0..3 {
        let (sel, _) = coord.select_and_admit(&cands_g1, &[])?;
        assert_eq!(sel.backend_id(), &b2);
    }

    // Excluding b2 too yields typed NoEligibleBackends (never revives Open b1).
    let empty_err = coord
        .select_and_admit(&cands_g1, std::slice::from_ref(&b2))
        .err()
        .ok_or("expected NoEligibleBackends")?;
    assert_eq!(empty_err.code(), ResilienceErrorCode::NoEligibleBackends);

    // Publish gen2 with max_attempts=1 while gen1 retains max_attempts=2 for in-flight requests!
    let gen2 = RuntimeGeneration::new(2);
    let mut cfg_g2 = ResilienceGenerationConfig {
        generation: gen2,
        active_health: ActiveHealthConfig::default(),
        passive_health: PassiveHealthConfig::default(),
        circuit_breaker: CircuitBreakerConfig::default(),
        retry: RetryPolicy {
            max_attempts: NonZeroU32::new(1).ok_or("nz")?,
            ..RetryPolicy::default()
        },
        retry_budget: RetryBudgetConfig::default(),
        generation_state_policy: GenerationStatePolicy::RetainCompatibleBumpEpoch,
        group_lb_configs: lb_map_g1,
    };
    cfg_g2.retry.retry_on_connect_failed = true;
    let active_set = [(gid.clone(), b1.clone()), (gid.clone(), b2.clone())]
        .into_iter()
        .collect();
    coord.publish_generation(cfg_g2, &active_set)?;

    let req1 = make_request(HttpMethod::GET, BodyStreamState::Empty)?;
    let d1 = coord.evaluate_retry(
        gen1,
        &RetryEvaluationInput {
            request: retry_req(&req1, false),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b2),
        },
    )?;
    assert!(matches!(
        d1,
        RetryDecision::Approve {
            next_attempt: 2,
            ..
        }
    ));

    let d2 = coord.evaluate_retry(
        gen2,
        &RetryEvaluationInput {
            request: retry_req(&req1, false),
            response_committed: false,
            attempts_made: 1,
            request_started_at: Duration::ZERO,
            failure: RetryFailureKind::ConnectFailed,
            group_id: &gid,
            last_backend_id: Some(&b2),
        },
    )?;
    assert_eq!(
        d2,
        RetryDecision::Deny {
            reason: NoRetryReason::MaxAttemptsReached
        }
    );

    Ok(())
}

#[test]
fn live_pingora_failover_no_post_commit_retry_and_no_nonidempotent_retry()
-> Result<(), Box<dyn Error>> {
    // `b1` is a closed dead port (immediate TCP connect refused -> safe pre-commit failover).
    // `b2` is a live healthy HTTP/1.1 upstream returning `200 OK` on `/ok` and dropping mid-body on `/commit-drop`.
    let dead_port = free_closed_port()?;
    let b2_hits = Arc::new(AtomicUsize::new(0));
    let live_server = LoopbackServer::start({
        let hits = Arc::clone(&b2_hits);
        move |mut stream| {
            let head = read_http_head(&mut stream);
            hits.fetch_add(1, Ordering::Relaxed);
            if head.contains("GET /commit-drop") {
                // Commit response headers (`200 OK`, Content-Length: 500) then abruptly close without body!
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\npart");
                let _ = stream.flush();
                return;
            }
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nfrom-live2",
            );
            let _ = stream.flush();
        }
    })?;

    let pool_id = UpstreamGroupId::new("resilient-pool")?;
    let b1 = BackendId::new("b1")?;
    let b2 = BackendId::new("b2")?;

    let snap = DomainSnapshot::new(
        RuntimeGeneration::new(1),
        [Route::new(
            RouteId::new("r1")?,
            Some(Host::parse("edge.taiz.invalid")?),
            PathPrefix::root(),
            [],
            pool_id.clone(),
        )],
        [UpstreamGroup::new(
            pool_id.clone(),
            [
                Backend::new(b1.clone(), endpoint(dead_port)?),
                Backend::new(b2.clone(), endpoint(live_server.port())?),
            ],
        )?],
    )?;
    let store = RuntimeStore::new(snap);

    let mut lb_cfgs = BTreeMap::new();
    lb_cfgs.insert(pool_id.clone(), AlgorithmConfig::RoundRobin);

    let coord = ResilienceCoordinator::with_defaults(ResilienceGenerationConfig {
        generation: RuntimeGeneration::new(1),
        active_health: ActiveHealthConfig::default(),
        passive_health: PassiveHealthConfig {
            unhealthy_failure_threshold: NonZeroU32::new(5).ok_or("nz")?,
            ..PassiveHealthConfig::default()
        },
        circuit_breaker: CircuitBreakerConfig {
            failure_threshold: NonZeroU32::new(10).ok_or("nz")?,
            ..CircuitBreakerConfig::default()
        },
        retry: RetryPolicy {
            max_attempts: NonZeroU32::new(2).ok_or("nz")?,
            retry_on_connect_failed: true,
            retry_on_timeout: false,
            retry_on_protocol_failure: false,
            ..RetryPolicy::default()
        },
        retry_budget: RetryBudgetConfig::default(),
        generation_state_policy: GenerationStatePolicy::RetainCompatibleBumpEpoch,
        group_lb_configs: lb_cfgs,
    })?;

    let dispatcher = Arc::new(ResilientDispatcher::new(Arc::clone(&coord)));
    let mut engine =
        PingoraEngine::with_pipeline(PingoraConfig::loopback(0), store.clone(), dispatcher, None)?;
    engine.prepare(store.acquire())?;
    engine.start()?;
    assert_eq!(engine.state(), EngineState::Running);
    let addr = engine
        .bound_listen_addr()
        .ok_or("expected bound listen address")?;

    // 1. First GET request selects `b1` (dead port -> ConnectFailed), safely fails over to `b2`, returns `200 OK`.
    let failover_resp = send_raw_and_read_all(
        addr,
        b"GET /ok HTTP/1.1\r\nHost: edge.taiz.invalid\r\nConnection: close\r\n\r\n",
    )?;
    assert!(
        failover_resp.starts_with("HTTP/1.1 200 OK\r\n"),
        "expected failover 200 OK, got: {failover_resp:?}"
    );
    assert!(failover_resp.ends_with("from-live2"));
    assert_eq!(b2_hits.load(Ordering::Relaxed), 1);

    // 2. Round Robin picks `b2` now (200 OK), so next request picks `b1` again -> send POST `/nonidemp`!
    // First advance RR cursor past `b2`:
    let ok2 = send_raw_and_read_all(
        addr,
        b"GET /ok HTTP/1.1\r\nHost: edge.taiz.invalid\r\nConnection: close\r\n\r\n",
    )?;
    assert!(ok2.ends_with("from-live2"));
    assert_eq!(b2_hits.load(Ordering::Relaxed), 2);

    // Now cursor is at `b1` (dead). POST must NOT retry/failover to `b2`, returning `502` while `b2_hits` stays 2.
    let post_resp = send_raw_and_read_all(
        addr,
        b"POST /nonidemp HTTP/1.1\r\nHost: edge.taiz.invalid\r\nConnection: close\r\n\r\n",
    )?;
    assert!(
        post_resp.starts_with("HTTP/1.1 502 "),
        "POST should not failover: {post_resp:?}"
    );
    assert_eq!(b2_hits.load(Ordering::Relaxed), 2);

    // 3. Cursor is now at `b2`. Request `/commit-drop` commits `200 OK` headers then drops mid-body: must NOT retry!
    let commit_drop = send_raw_and_read_all(
        addr,
        b"GET /commit-drop HTTP/1.1\r\nHost: edge.taiz.invalid\r\nConnection: close\r\n\r\n",
    )?;
    assert!(commit_drop.starts_with("HTTP/1.1 200 OK\r\n"));
    assert_eq!(b2_hits.load(Ordering::Relaxed), 3);

    assert_eq!(engine.request_shutdown()?.state(), EngineState::Stopped);
    Ok(())
}
