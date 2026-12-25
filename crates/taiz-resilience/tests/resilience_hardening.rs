//! Hardening tests for `taiz-resilience`: bulkhead & static concurrency limits,
//! priority/deadline load shedding, statistical outlier detection & max-ejection guard,
//! fallback contracts, rate-limit admission hook, hedged-request safety validator,
//! and cancellation-safe circuit-breaker leases.

use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::Arc;
use std::time::Duration;

use taiz_domain::{BackendId, HttpMethod, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::{AtomicMetricsRegistry, CorrelationContext, OperationScope};
use taiz_resilience::{
    BodyReplayability, BulkheadConfig, BulkheadRegistry, BulkheadScope, CircuitBreakerConfig,
    CircuitBreakerRegistry, CircuitState, FallbackPolicy, FallbackProvider, FallbackProviderKind,
    FallbackRequestContext, FallbackResponse, FallbackRouter, GenerationStatePolicy,
    HedgedRequestPolicy, HedgingSafetyInput, HedgingSafetyViolation, LoadMetricsSnapshot,
    LoadShedDecision, LoadShedder, LoadSheddingConfig, ManualClock, NoopRateLimitGate,
    NoopTelemetrySink, OutlierDetectionConfig, OutlierDetector, OutlierObservation, OutlierStatus,
    PassiveOutcome, RateLimitContext, RateLimitDecision, RateLimitGate, RequestPriority,
    ResilienceErrorCode, RetryPolicy, StaticFallbackProvider, validate_hedging_preconditions,
};

#[test]
fn bulkhead_enforces_per_scope_limits_and_releases_on_drop()
-> Result<(), Box<dyn std::error::Error>> {
    let limit = NonZeroUsize::new(2).unwrap_or(NonZeroUsize::MIN);
    let metrics = Arc::new(AtomicMetricsRegistry::new());
    let reg = BulkheadRegistry::with_observability(
        BulkheadConfig::with_static_limit(limit),
        metrics.clone(),
        Arc::new(taiz_observability::NoopTelemetrySink),
    );
    let trace_id = CorrelationContext::for_background(OperationScope::Resilience, None).trace_id();
    let scope_a = BulkheadScope::UpstreamGroup(UpstreamGroupId::new("grp-a")?);
    let scope_b = BulkheadScope::UpstreamGroup(UpstreamGroupId::new("grp-b")?);

    let p1 = reg
        .try_acquire(scope_a.clone(), trace_id)?
        .expect("permit 1");
    let p2 = reg
        .try_acquire(scope_a.clone(), trace_id)?
        .expect("permit 2");
    assert_eq!(reg.inflight_for(&scope_a)?, 2);

    // Scope A saturated; Scope B isolated and still admits.
    let err = reg
        .try_acquire(scope_a.clone(), trace_id)
        .expect_err("scope A full");
    assert_eq!(err.code(), ResilienceErrorCode::BulkheadRejected);
    let pb = reg
        .try_acquire(scope_b.clone(), trace_id)?
        .expect("scope B ok");
    assert_eq!(reg.inflight_for(&scope_b)?, 1);

    // Drop releases p1 without double-release.
    drop(p1);
    assert_eq!(reg.inflight_for(&scope_a)?, 1);
    p2.complete(Duration::from_millis(12), true);
    assert_eq!(reg.inflight_for(&scope_a)?, 0);
    drop(pb);
    assert_eq!(reg.inflight_for(&scope_b)?, 0);
    assert_eq!(metrics.snapshot().bulkhead_inflight, 0);
    Ok(())
}

#[test]
fn load_shedder_respects_priority_tiers_and_deadline_pressure()
-> Result<(), Box<dyn std::error::Error>> {
    let shedder = LoadShedder::try_new(LoadSheddingConfig {
        enabled: true,
        best_effort_shed_percent: 60,
        normal_shed_percent: 80,
        high_shed_percent: 95,
        min_remaining_deadline: Duration::from_millis(10),
    })?;
    let trace_id = CorrelationContext::for_background(OperationScope::Resilience, None).trace_id();
    let cap = NonZeroUsize::new(100).unwrap_or(NonZeroUsize::MIN);

    // At 75% utilization: BestEffort shed, Normal admitted.
    assert!(matches!(
        shedder.evaluate(
            LoadMetricsSnapshot {
                inflight: 75,
                capacity: cap,
                priority: RequestPriority::BestEffort,
                remaining_deadline: Some(Duration::from_millis(100)),
            },
            trace_id
        ),
        LoadShedDecision::Shed { .. }
    ));
    assert_eq!(
        shedder.evaluate(
            LoadMetricsSnapshot {
                inflight: 75,
                capacity: cap,
                priority: RequestPriority::Normal,
                remaining_deadline: Some(Duration::from_millis(100)),
            },
            trace_id
        ),
        LoadShedDecision::Admit
    );

    // At 98% utilization: High shed, Critical still admitted.
    assert!(matches!(
        shedder.evaluate(
            LoadMetricsSnapshot {
                inflight: 98,
                capacity: cap,
                priority: RequestPriority::High,
                remaining_deadline: Some(Duration::from_millis(100)),
            },
            trace_id
        ),
        LoadShedDecision::Shed { .. }
    ));
    assert_eq!(
        shedder.evaluate(
            LoadMetricsSnapshot {
                inflight: 98,
                capacity: cap,
                priority: RequestPriority::Critical,
                remaining_deadline: Some(Duration::from_millis(100)),
            },
            trace_id
        ),
        LoadShedDecision::Admit
    );

    // Deadline too short sheds even Critical requests.
    assert!(matches!(
        shedder.evaluate(
            LoadMetricsSnapshot {
                inflight: 10,
                capacity: cap,
                priority: RequestPriority::Critical,
                remaining_deadline: Some(Duration::from_millis(2)),
            },
            trace_id
        ),
        LoadShedDecision::Shed {
            reason: "deadline_too_short"
        }
    ));
    Ok(())
}

#[test]
fn outlier_detector_ejects_5xx_guards_all_backends_and_recovers()
-> Result<(), Box<dyn std::error::Error>> {
    let clock = Arc::new(ManualClock::at(Duration::from_secs(0)));
    let cfg = OutlierDetectionConfig {
        enabled: true,
        min_samples: NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN),
        window_samples: NonZeroUsize::new(10).unwrap_or(NonZeroUsize::MIN),
        max_5xx_percent: 50,
        latency_deviation_permille: NonZeroU32::new(3_000),
        min_latency_floor: Duration::from_millis(50),
        base_ejection_duration: Duration::from_secs(5),
        max_ejection_duration: Duration::from_secs(30),
        max_ejection_percent: 50,
        generation_policy: GenerationStatePolicy::RetainCompatibleBumpEpoch,
    };
    let detector = OutlierDetector::try_new(cfg, clock.clone())?;
    let gid = UpstreamGroupId::new("api")?;
    let b1 = BackendId::new("b-1")?;
    let b2 = BackendId::new("b-2")?;
    let generation = RuntimeGeneration::new(1);

    let e1 = detector.issue_epoch(&gid, &b1, generation)?;
    let e2 = detector.issue_epoch(&gid, &b2, generation)?;

    // Feed healthy baseline to b2 so group size is 2.
    for _ in 0..4 {
        let _ = detector.record_observation(
            &gid,
            &b2,
            OutlierObservation {
                status: Some(200),
                is_server_failure: false,
                latency: Duration::from_millis(20),
                generation,
                epoch: e2,
            },
        )?;
    }

    // Feed 5xx failures to b1 -> ejected after min_samples=4.
    for _ in 0..3 {
        let s = detector.record_observation(
            &gid,
            &b1,
            OutlierObservation {
                status: Some(503),
                is_server_failure: true,
                latency: Duration::from_millis(20),
                generation,
                epoch: e1,
            },
        )?;
        assert_eq!(s, OutlierStatus::Active);
    }
    let ejected = detector.record_observation(
        &gid,
        &b1,
        OutlierObservation {
            status: Some(503),
            is_server_failure: true,
            latency: Duration::from_millis(20),
            generation,
            epoch: e1,
        },
    )?;
    assert!(matches!(ejected, OutlierStatus::Ejected { .. }));
    assert!(!detector.is_eligible(&gid, &b1, generation)?);

    // Even if b2 starts returning 5xx, max_ejection_percent=50% prevents ejecting ALL backends.
    for _ in 0..6 {
        let s = detector.record_observation(
            &gid,
            &b2,
            OutlierObservation {
                status: Some(500),
                is_server_failure: true,
                latency: Duration::from_millis(20),
                generation,
                epoch: e2,
            },
        )?;
        assert_eq!(s, OutlierStatus::Active);
    }

    // Advancing clock beyond ejection duration recovers b1 cleanly.
    clock.advance(Duration::from_secs(6));
    assert_eq!(
        detector.inspect(&gid, &b1, generation)?,
        OutlierStatus::Active
    );
    assert!(detector.is_eligible(&gid, &b1, generation)?);

    // Stale epoch is rejected.
    let mut active = std::collections::BTreeSet::new();
    active.insert((gid.clone(), b1.clone()));
    active.insert((gid.clone(), b2.clone()));
    let _ = detector.reconcile_backends(RuntimeGeneration::new(2), &active)?;
    let stale = detector.record_observation(
        &gid,
        &b1,
        OutlierObservation {
            status: Some(503),
            is_server_failure: true,
            latency: Duration::from_millis(20),
            generation: RuntimeGeneration::new(2),
            epoch: e1,
        },
    );
    assert_eq!(stale.unwrap_err().code(), ResilienceErrorCode::StaleEpoch);
    Ok(())
}

struct MockCachedProvider;

impl FallbackProvider for MockCachedProvider {
    fn kind(&self) -> FallbackProviderKind {
        FallbackProviderKind::Cached
    }

    fn try_provide(
        &self,
        _ctx: &FallbackRequestContext,
    ) -> Result<Option<FallbackResponse>, taiz_resilience::ResilienceError> {
        Ok(Some(FallbackResponse {
            provider_kind: FallbackProviderKind::Cached,
            status: 200,
            headers: std::collections::BTreeMap::new(),
            body: Arc::from(*b"cached"),
            is_valid_for_request: true,
        }))
    }
}

#[test]
fn fallback_router_enforces_method_commit_and_auth_rules() -> Result<(), Box<dyn std::error::Error>>
{
    let policy = FallbackPolicy {
        enabled: true,
        allow_cached_for_authenticated_requests: false,
        allow_static: true,
        ..FallbackPolicy::default()
    };
    let static_provider = Arc::new(StaticFallbackProvider::try_new(
        503,
        "text/plain",
        b"degraded".as_slice(),
    )?);
    let router = FallbackRouter::new(policy, vec![Arc::new(MockCachedProvider), static_provider]);
    let gid = UpstreamGroupId::new("web")?;

    // Unauthenticated GET may receive cached fallback.
    let resp = router
        .resolve(&FallbackRequestContext {
            group_id: gid.clone(),
            method: HttpMethod::GET,
            response_already_committed: false,
            has_credentials: false,
        })?
        .expect("cached fallback");
    assert_eq!(resp.provider_kind, FallbackProviderKind::Cached);

    // Authenticated GET skips cached fallback and falls through to static fallback.
    let resp_auth = router
        .resolve(&FallbackRequestContext {
            group_id: gid.clone(),
            method: HttpMethod::GET,
            response_already_committed: false,
            has_credentials: true,
        })?
        .expect("static fallback");
    assert_eq!(resp_auth.provider_kind, FallbackProviderKind::Static);

    // Non-idempotent POST never gets fallback by default.
    assert!(
        router
            .resolve(&FallbackRequestContext {
                group_id: gid.clone(),
                method: HttpMethod::POST,
                response_already_committed: false,
                has_credentials: false,
            })?
            .is_none()
    );

    // Already-committed response refuses fallback.
    let err = router
        .resolve(&FallbackRequestContext {
            group_id: gid,
            method: HttpMethod::GET,
            response_already_committed: true,
            has_credentials: false,
        })
        .unwrap_err();
    assert_eq!(err.code(), ResilienceErrorCode::FallbackUnavailable);
    Ok(())
}

#[test]
fn rate_limit_hook_and_hedge_safety_contract_hold() -> Result<(), Box<dyn std::error::Error>> {
    let gate = NoopRateLimitGate;
    let ctx = RateLimitContext {
        generation: RuntimeGeneration::new(1),
        route_id: None,
        group_id: UpstreamGroupId::new("svc")?,
        scope_key: Arc::from("default"),
    };
    assert_eq!(gate.check(&ctx)?, RateLimitDecision::Allow);

    let retry = RetryPolicy::default();
    let disabled = HedgedRequestPolicy::default();
    disabled.validate_with_retry(&retry)?;
    assert_eq!(
        validate_hedging_preconditions(
            &disabled,
            &HedgingSafetyInput {
                method: HttpMethod::GET,
                body: BodyReplayability::Empty,
                remaining_deadline: Duration::from_secs(1),
                available_concurrency_budget: 2,
                attempts_started: 1,
                transport_supports_branch_cancellation: true,
            }
        ),
        Err(HedgingSafetyViolation::PolicyDisabled)
    );

    let enabled = HedgedRequestPolicy {
        enabled: true,
        ..HedgedRequestPolicy::default()
    };
    enabled.validate_with_retry(&retry)?;
    assert_eq!(
        validate_hedging_preconditions(
            &enabled,
            &HedgingSafetyInput {
                method: HttpMethod::POST,
                body: BodyReplayability::Empty,
                remaining_deadline: Duration::from_secs(1),
                available_concurrency_budget: 2,
                attempts_started: 1,
                transport_supports_branch_cancellation: true,
            }
        ),
        Err(HedgingSafetyViolation::NonIdempotentMethod)
    );
    assert!(
        validate_hedging_preconditions(
            &enabled,
            &HedgingSafetyInput {
                method: HttpMethod::GET,
                body: BodyReplayability::Empty,
                remaining_deadline: Duration::from_secs(1),
                available_concurrency_budget: 2,
                attempts_started: 1,
                transport_supports_branch_cancellation: true,
            }
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn admission_lease_drop_releases_half_open_trial_slot_neutrally()
-> Result<(), Box<dyn std::error::Error>> {
    let clock = Arc::new(ManualClock::at(Duration::from_secs(0)));
    let cfg = CircuitBreakerConfig {
        failure_threshold: NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN),
        open_duration: Duration::from_secs(5),
        half_open_max_trials: NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN),
        ..CircuitBreakerConfig::default()
    };
    let breakers = Arc::new(CircuitBreakerRegistry::try_new(
        cfg,
        GenerationStatePolicy::RetainCompatibleBumpEpoch,
        clock.clone(),
        Arc::new(NoopTelemetrySink),
    )?);
    let gid = UpstreamGroupId::new("api")?;
    let bid = BackendId::new("b-1")?;
    let generation = RuntimeGeneration::new(1);

    let p = breakers.try_acquire_lease(&gid, &bid, generation)?;
    assert_eq!(
        p.record_outcome(PassiveOutcome::ConnectFailed)?,
        CircuitState::Open
    );

    clock.advance(Duration::from_secs(6));
    let lease = breakers.try_acquire_lease(&gid, &bid, generation)?;
    assert!(lease.permit().is_half_open_trial);
    assert_eq!(breakers.inspect(&gid, &bid, generation)?.2, 1);

    // Dropping without finalizing releases trial slot neutrally!
    drop(lease);
    let (state, _, active_trials) = breakers.inspect(&gid, &bid, generation)?;
    assert_eq!(state, CircuitState::HalfOpen);
    assert_eq!(active_trials, 0);
    Ok(())
}
