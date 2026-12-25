//! Hardening tests for `taiz-lb`: RAII `SelectionLease` lifecycle, feedback delivery,
//! cancellation/drop-without-execute safety, and telemetry failure isolation.

use std::sync::Arc;
use std::thread;

use taiz_domain::{
    Backend, BackendId, Host, Port, RuntimeGeneration, Scheme, UpstreamCandidates,
    UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz_lb::{
    AlgorithmConfig, AlgorithmRegistry, AllEligibleFilter, GenerationPolicy, LoadBalancer,
    SelectionFailureClass, SelectionInput, SelectionOutcomeKind,
};
use taiz_observability::{
    AtomicMetricsRegistry, MetricsRecorder, ObservabilityError, TelemetryEvent, TelemetrySink,
};

struct FailingTelemetrySink;

impl TelemetrySink for FailingTelemetrySink {
    fn try_emit(&self, _event: TelemetryEvent) -> Result<(), ObservabilityError> {
        Err(ObservabilityError::ExporterFailed {
            operation: "export_batch",
            reason: Arc::from("simulated collector outage"),
            source: None,
        })
    }
}

fn sample_candidates(
    group_name: &str,
    ids: &[&str],
    generation: u64,
) -> Result<UpstreamCandidates, Box<dyn std::error::Error>> {
    let mut backends = Vec::with_capacity(ids.len());
    for (idx, id) in ids.iter().enumerate() {
        let port = Port::new(9000 + u16::try_from(idx)?)?;
        let ep = UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, port);
        backends.push(Backend::new(BackendId::new(*id)?, ep));
    }
    let gid = UpstreamGroupId::new(group_name)?;
    let group = UpstreamGroup::new(gid, backends)?;
    Ok(UpstreamCandidates::from_group(
        &group,
        RuntimeGeneration::new(generation),
    )?)
}

#[test]
fn selection_lease_tracks_active_reservations_and_releases_on_every_exit()
-> Result<(), Box<dyn std::error::Error>> {
    let candidates = sample_candidates("api", &["b-1", "b-2"], 1)?;
    let reg = AlgorithmRegistry::with_defaults();
    let policy = GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &reg,
        [(candidates.group_id().clone(), AlgorithmConfig::RoundRobin)],
    )?;
    let metrics = Arc::new(AtomicMetricsRegistry::new());
    let sink: Arc<dyn TelemetrySink> = Arc::new(FailingTelemetrySink);
    let lb = LoadBalancer::with_observability(
        policy,
        Arc::new(AllEligibleFilter),
        metrics.clone() as Arc<dyn MetricsRecorder>,
        sink,
    );

    // 1. Completed lease increments then decrements cleanly.
    let lease1 = lb.acquire_lease(&SelectionInput::new(&candidates))?;
    let bid1 = lease1.backend_id().clone();
    assert_eq!(lease1.backend_active_reservations(), 1);
    assert_eq!(lb.active_reservations(candidates.group_id(), &bid1), 1);
    assert_eq!(metrics.snapshot().active_request_reservations, 1);

    let fb1 = lease1.complete(200)?;
    assert_eq!(fb1.outcome, SelectionOutcomeKind::Completed);
    assert_eq!(fb1.status_code, Some(200));
    assert_eq!(lb.active_reservations(candidates.group_id(), &bid1), 0);
    assert_eq!(metrics.snapshot().active_request_reservations, 0);

    // 2. Failed lease records failure class and releases reservation.
    let lease2 = lb.acquire_lease(&SelectionInput::new(&candidates))?;
    let bid2 = lease2.backend_id().clone();
    let fb2 = lease2.fail(SelectionFailureClass::ConnectFailed, None)?;
    assert_eq!(fb2.outcome, SelectionOutcomeKind::Failed);
    assert_eq!(
        fb2.failure_class,
        Some(SelectionFailureClass::ConnectFailed)
    );
    assert_eq!(lb.active_reservations(candidates.group_id(), &bid2), 0);

    // 3. Timed-out lease releases reservation.
    let lease3 = lb.acquire_lease(&SelectionInput::new(&candidates))?;
    let bid3 = lease3.backend_id().clone();
    let fb3 = lease3.timeout()?;
    assert_eq!(fb3.outcome, SelectionOutcomeKind::TimedOut);
    assert_eq!(lb.active_reservations(candidates.group_id(), &bid3), 0);

    // 4. Cancelled lease releases reservation.
    let lease4 = lb.acquire_lease(&SelectionInput::new(&candidates))?;
    let bid4 = lease4.backend_id().clone();
    let fb4 = lease4.cancel()?;
    assert_eq!(fb4.outcome, SelectionOutcomeKind::Cancelled);
    assert_eq!(lb.active_reservations(candidates.group_id(), &bid4), 0);

    // 5. Dropped-without-execute lease releases reservation as NotExecuted (no leak!).
    let lease5 = lb.acquire_lease(&SelectionInput::new(&candidates))?;
    let bid5 = lease5.backend_id().clone();
    assert_eq!(lb.active_reservations(candidates.group_id(), &bid5), 1);
    drop(lease5);
    assert_eq!(lb.active_reservations(candidates.group_id(), &bid5), 0);
    assert_eq!(metrics.snapshot().active_request_reservations, 0);

    // 6. Explicit abort_unexecuted releases reservation.
    let lease6 = lb.acquire_lease(&SelectionInput::new(&candidates))?;
    let bid6 = lease6.backend_id().clone();
    let fb6 = lease6.abort_unexecuted()?;
    assert_eq!(fb6.outcome, SelectionOutcomeKind::NotExecuted);
    assert_eq!(lb.active_reservations(candidates.group_id(), &bid6), 0);

    // Ensure failing telemetry sink NEVER broke LB accounting.
    let feedback_total: u64 = metrics.snapshot().selection_feedback.values().sum();
    assert!(feedback_total >= 5);
    Ok(())
}

#[test]
fn concurrent_selection_leases_never_leak_or_underflow_reservations()
-> Result<(), Box<dyn std::error::Error>> {
    let candidates = sample_candidates("pool", &["a", "b", "c"], 1)?;
    let reg = AlgorithmRegistry::with_defaults();
    let policy = GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &reg,
        [(candidates.group_id().clone(), AlgorithmConfig::RoundRobin)],
    )?;
    let metrics = Arc::new(AtomicMetricsRegistry::new());
    let lb = Arc::new(LoadBalancer::with_observability(
        policy,
        Arc::new(AllEligibleFilter),
        metrics.clone() as Arc<dyn MetricsRecorder>,
        Arc::new(FailingTelemetrySink),
    ));

    let mut handles = Vec::new();
    for worker in 0..8_usize {
        let lb_c = Arc::clone(&lb);
        let cand_c = candidates.clone();
        handles.push(thread::spawn(move || {
            for iter in 0..200_usize {
                let lease = lb_c
                    .acquire_lease(&SelectionInput::new(&cand_c))
                    .expect("selection succeeds");
                if (worker + iter) % 4 == 0 {
                    // Drop unexecuted to stress RAII release.
                    drop(lease);
                } else {
                    let _ = lease.complete(200);
                }
            }
        }));
    }

    for h in handles {
        h.join().expect("worker joined");
    }

    for id in ["a", "b", "c"] {
        assert_eq!(
            lb.active_reservations(candidates.group_id(), &BackendId::new(id)?),
            0
        );
    }
    assert_eq!(metrics.snapshot().active_request_reservations, 0);
    Ok(())
}
