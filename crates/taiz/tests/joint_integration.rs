//! Cross-package integration tests covering WP-002 + WP-003 + WP-004 (`INTEGRATION-TESTS.md`).

use std::error::Error;
use std::sync::Arc;

use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, PathPrefix, Port, Route, RouteId, RuntimeGeneration,
    Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::engine::{
    Capability, CapabilityCondition, CapabilityContext, CapabilityNegotiationStatus,
    CapabilityRequirement, CapabilitySet, CapabilitySupport, EngineAction, EngineDescriptor,
    EngineError, EngineErrorCode, EngineId, EngineState, ProxyEngine, ShutdownReceipt,
};
use taiz::runtime::{RuntimeHandle, RuntimePublishError, RuntimeStore};

#[derive(Debug, Clone, Copy, Default)]
struct SimFailures {
    prepare: bool,
    start: bool,
    shutdown: bool,
}

#[derive(Debug)]
struct JointFakeEngine {
    descriptor: EngineDescriptor,
    capabilities: CapabilitySet,
    state: EngineState,
    retained: Option<RuntimeHandle>,
    failures: SimFailures,
}

impl JointFakeEngine {
    fn new(capabilities: CapabilitySet, failures: SimFailures) -> Result<Self, Box<dyn Error>> {
        let descriptor = EngineDescriptor::new(
            EngineId::new("joint-fake-engine")?,
            "Joint Test Fake Engine",
            Some("1.0.0"),
            Some("0.1.1"),
        )?;
        Ok(Self {
            descriptor,
            capabilities,
            state: EngineState::Created,
            retained: None,
            failures,
        })
    }

    fn retained_handle(&self) -> Option<&RuntimeHandle> {
        self.retained.as_ref()
    }
}

impl ProxyEngine for JointFakeEngine {
    fn descriptor(&self) -> &EngineDescriptor {
        &self.descriptor
    }

    fn capabilities(&self) -> &CapabilitySet {
        &self.capabilities
    }

    fn state(&self) -> EngineState {
        self.state
    }

    fn prepare(&mut self, handle: RuntimeHandle) -> Result<(), EngineError> {
        if self.state != EngineState::Created {
            return Err(EngineError::InvalidLifecycleTransition {
                from: self.state,
                action: EngineAction::Prepare,
            });
        }
        if self.failures.prepare {
            self.state = EngineState::Failed;
            return Err(EngineError::PreparationFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from("simulated prepare failure"),
            });
        }
        self.retained = Some(handle);
        self.state = EngineState::Prepared;
        Ok(())
    }

    fn start(&mut self) -> Result<(), EngineError> {
        if self.state != EngineState::Prepared {
            return Err(EngineError::InvalidLifecycleTransition {
                from: self.state,
                action: EngineAction::Start,
            });
        }
        if self.failures.start {
            self.state = EngineState::Failed;
            return Err(EngineError::StartFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from("simulated start failure"),
            });
        }
        self.state = EngineState::Running;
        Ok(())
    }

    fn request_shutdown(&mut self) -> Result<ShutdownReceipt, EngineError> {
        match self.state {
            EngineState::Running => {
                if self.failures.shutdown {
                    self.state = EngineState::Failed;
                    return Err(EngineError::ShutdownFailed {
                        engine_id: self.descriptor.id().clone(),
                        message: Arc::from("simulated shutdown failure"),
                    });
                }
                self.state = EngineState::ShutdownRequested;
                Ok(ShutdownReceipt::new(
                    EngineState::ShutdownRequested,
                    false,
                    false,
                ))
            }
            EngineState::ShutdownRequested | EngineState::Stopped => {
                Ok(ShutdownReceipt::new(self.state, false, true))
            }
            other => Err(EngineError::InvalidLifecycleTransition {
                from: other,
                action: EngineAction::RequestShutdown,
            }),
        }
    }
}

fn build_snapshot(generation: u64, marker: &str) -> Result<DomainSnapshot, Box<dyn Error>> {
    let group_id = UpstreamGroupId::new(format!("group-{marker}"))?;
    let endpoint = UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(8080)?);
    let backend = Backend::new(BackendId::new(format!("backend-{marker}"))?, endpoint);
    let group = UpstreamGroup::new(group_id.clone(), [backend])?;
    let route = Route::new(
        RouteId::new(format!("route-{marker}"))?,
        Some(Host::parse(&format!("{marker}.example.com"))?),
        PathPrefix::new(format!("/{marker}"))?,
        [],
        group_id,
    );
    Ok(DomainSnapshot::new(
        RuntimeGeneration::new(generation),
        [route],
        [group],
    )?)
}

fn snapshot_marker(handle: &RuntimeHandle) -> &str {
    handle.snapshot().routes()[0].id().as_str()
}

#[test]
fn scenario_1_domain_to_runtime_to_engine() -> Result<(), Box<dyn Error>> {
    let snap_a = build_snapshot(10, "alpha")?;
    let store = RuntimeStore::new(snap_a);
    let handle_a = store.acquire();

    let caps = CapabilitySet::new()
        .with(Capability::Http11, CapabilitySupport::Supported)
        .with(Capability::GracefulShutdown, CapabilitySupport::Supported);
    let mut engine = JointFakeEngine::new(caps, SimFailures::default())?;

    engine.validate_capabilities(
        &[
            CapabilityRequirement::required(Capability::Http11),
            CapabilityRequirement::required(Capability::GracefulShutdown),
        ],
        &CapabilityContext::for_current_platform(),
    )?;
    engine.prepare(handle_a)?;
    assert_eq!(engine.state(), EngineState::Prepared);

    let retained = engine
        .retained_handle()
        .ok_or("expected retained handle after prepare")?;
    assert_eq!(retained.generation(), RuntimeGeneration::new(10));
    assert_eq!(snapshot_marker(retained), "route-alpha");
    assert!(!engine.descriptor().id().as_str().contains("::"));

    Ok(())
}

#[test]
fn scenario_2_snapshot_replacement_does_not_mutate_retained_engine_input()
-> Result<(), Box<dyn Error>> {
    let store = RuntimeStore::new(build_snapshot(10, "alpha")?);
    let handle_a = store.acquire();

    let caps = CapabilitySet::new().with(Capability::Http11, CapabilitySupport::Supported);
    let mut engine = JointFakeEngine::new(caps, SimFailures::default())?;
    engine.prepare(handle_a.clone())?;

    // Publish Snapshot B exclusively through RuntimeStore.
    store.publish(build_snapshot(11, "beta")?)?;
    let handle_b = store.acquire();

    assert_eq!(handle_a.generation(), RuntimeGeneration::new(10));
    assert_eq!(snapshot_marker(&handle_a), "route-alpha");

    assert_eq!(handle_b.generation(), RuntimeGeneration::new(11));
    assert_eq!(snapshot_marker(&handle_b), "route-beta");

    let retained = engine
        .retained_handle()
        .ok_or("expected retained handle on engine")?;
    assert_eq!(retained.generation(), RuntimeGeneration::new(10));
    assert_eq!(snapshot_marker(retained), "route-alpha");

    Ok(())
}

#[test]
fn scenario_3_rejected_publication_preserves_runtime_observed_by_engine()
-> Result<(), Box<dyn Error>> {
    let store = RuntimeStore::new(build_snapshot(11, "beta")?);
    let caps = CapabilitySet::new().with(Capability::Http11, CapabilitySupport::Supported);
    let mut engine = JointFakeEngine::new(caps, SimFailures::default())?;

    engine.prepare(store.acquire())?;

    let err = match store.publish(build_snapshot(11, "stale-equal")?) {
        Ok(_) => return Err("expected stale equal generation to fail".into()),
        Err(err) => err,
    };
    assert_eq!(
        err,
        RuntimePublishError::GenerationNotNewer {
            active: RuntimeGeneration::new(11),
            candidate: RuntimeGeneration::new(11),
        }
    );

    let fresh = store.acquire();
    assert_eq!(fresh.generation(), RuntimeGeneration::new(11));
    assert_eq!(snapshot_marker(&fresh), "route-beta");
    assert_eq!(engine.state(), EngineState::Prepared);

    let retained = engine
        .retained_handle()
        .ok_or("expected retained handle on engine")?;
    assert_eq!(retained.generation(), RuntimeGeneration::new(11));
    assert_eq!(snapshot_marker(retained), "route-beta");

    Ok(())
}

#[test]
fn scenario_4_capability_negotiation_independent_of_domain_and_runtime()
-> Result<(), Box<dyn Error>> {
    let caps = CapabilitySet::new()
        .with(Capability::Http11, CapabilitySupport::Supported)
        .with(Capability::GracefulShutdown, CapabilitySupport::Supported)
        .with(
            Capability::TlsTermination,
            CapabilitySupport::conditional(
                CapabilityCondition::RequiresTlsCredentials,
                Some("requires TLS certificate and private key"),
            ),
        );
    let engine = JointFakeEngine::new(caps, SimFailures::default())?;

    let ok = engine.validate_capabilities(
        &[
            CapabilityRequirement::required(Capability::Http11),
            CapabilityRequirement::optional(Capability::Http3),
        ],
        &CapabilityContext::for_current_platform(),
    )?;
    assert_eq!(
        ok.status(Capability::Http11),
        Some(CapabilityNegotiationStatus::Available)
    );
    assert_eq!(
        ok.status(Capability::Http3),
        Some(CapabilityNegotiationStatus::OptionalUnavailable)
    );

    let missing = match engine.validate_capabilities(
        &[CapabilityRequirement::required(Capability::Http3)],
        &CapabilityContext::for_current_platform(),
    ) {
        Ok(_) => return Err("expected MissingRequiredCapability error".into()),
        Err(err) => err,
    };
    assert_eq!(missing.code(), EngineErrorCode::MissingRequiredCapability);

    let unmet = match engine.validate_capabilities(
        &[CapabilityRequirement::required(Capability::TlsTermination)],
        &CapabilityContext::for_current_platform(),
    ) {
        Ok(_) => return Err("expected UnmetConditionalCapability error".into()),
        Err(err) => err,
    };
    assert_eq!(unmet.code(), EngineErrorCode::UnmetConditionalCapability);

    let mut tls_ctx = CapabilityContext::for_current_platform();
    tls_ctx.tls_credentials_configured = true;
    let met = engine.validate_capabilities(
        &[CapabilityRequirement::required(Capability::TlsTermination)],
        &tls_ctx,
    )?;
    assert_eq!(
        met.status(Capability::TlsTermination),
        Some(CapabilityNegotiationStatus::Available)
    );

    Ok(())
}

#[test]
fn scenario_5_lifecycle_failure_semantics() -> Result<(), Box<dyn Error>> {
    let store = RuntimeStore::new(build_snapshot(1, "init")?);
    let caps = CapabilitySet::new().with(Capability::Http11, CapabilitySupport::Supported);

    // Prepare failure.
    let mut e_prep = JointFakeEngine::new(
        caps.clone(),
        SimFailures {
            prepare: true,
            ..SimFailures::default()
        },
    )?;
    assert!(matches!(
        e_prep.prepare(store.acquire()),
        Err(EngineError::PreparationFailed { .. })
    ));
    assert_eq!(e_prep.state(), EngineState::Failed);
    assert!(matches!(
        e_prep.start(),
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Failed,
            action: EngineAction::Start,
        })
    ));

    // Start failure.
    let mut e_start = JointFakeEngine::new(
        caps.clone(),
        SimFailures {
            start: true,
            ..SimFailures::default()
        },
    )?;
    e_start.prepare(store.acquire())?;
    assert!(matches!(
        e_start.start(),
        Err(EngineError::StartFailed { .. })
    ));
    assert_eq!(e_start.state(), EngineState::Failed);

    // Shutdown failure.
    let mut e_stop = JointFakeEngine::new(
        caps,
        SimFailures {
            shutdown: true,
            ..SimFailures::default()
        },
    )?;
    e_stop.prepare(store.acquire())?;
    e_stop.start()?;
    assert!(matches!(
        e_stop.request_shutdown(),
        Err(EngineError::ShutdownFailed { .. })
    ));
    assert_eq!(e_stop.state(), EngineState::Failed);

    Ok(())
}
