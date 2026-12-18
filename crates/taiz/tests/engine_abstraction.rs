//! Contract, capability negotiation, and lifecycle tests for `taiz::engine`.

use std::error::Error;
use std::sync::Arc;

use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, PathPrefix, Port, Route, RouteId, RuntimeGeneration,
    Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::engine::{
    Capability, CapabilityCondition, CapabilityContext, CapabilityFailureReason,
    CapabilityNegotiationStatus, CapabilityRequirement, CapabilitySet, CapabilitySupport,
    DescriptorErrorKind, EngineAction, EngineDescriptor, EngineError, EngineErrorCode, EngineId,
    EngineState, ProxyEngine, ShutdownReceipt, negotiate_capabilities,
};
use taiz::runtime::{RuntimeHandle, RuntimeStore};

#[derive(Debug, Clone, Copy, Default)]
struct FakeFailureMode {
    fail_prepare: bool,
    fail_start: bool,
    fail_shutdown: bool,
    immediate_stop_on_shutdown: bool,
}

#[derive(Debug)]
struct FakeEngine {
    descriptor: EngineDescriptor,
    capabilities: CapabilitySet,
    state: EngineState,
    prepared_handle: Option<RuntimeHandle>,
    calls: Vec<EngineAction>,
    failures: FakeFailureMode,
}

impl FakeEngine {
    fn new(
        descriptor: EngineDescriptor,
        capabilities: CapabilitySet,
        failures: FakeFailureMode,
    ) -> Self {
        Self {
            descriptor,
            capabilities,
            state: EngineState::Created,
            prepared_handle: None,
            calls: Vec::new(),
            failures,
        }
    }

    fn prepared_generation(&self) -> Option<RuntimeGeneration> {
        self.prepared_handle.as_ref().map(RuntimeHandle::generation)
    }
}

impl ProxyEngine for FakeEngine {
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
        self.calls.push(EngineAction::Prepare);
        if self.state != EngineState::Created {
            return Err(EngineError::InvalidLifecycleTransition {
                from: self.state,
                action: EngineAction::Prepare,
            });
        }
        if self.failures.fail_prepare {
            self.state = EngineState::Failed;
            return Err(EngineError::PreparationFailed {
                engine_id: self.descriptor.id().clone(),
                message: Arc::from("simulated prepare failure"),
            });
        }
        self.prepared_handle = Some(handle);
        self.state = EngineState::Prepared;
        Ok(())
    }

    fn start(&mut self) -> Result<(), EngineError> {
        self.calls.push(EngineAction::Start);
        if self.state != EngineState::Prepared {
            return Err(EngineError::InvalidLifecycleTransition {
                from: self.state,
                action: EngineAction::Start,
            });
        }
        if self.failures.fail_start {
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
        self.calls.push(EngineAction::RequestShutdown);
        match self.state {
            EngineState::Running => {
                if self.failures.fail_shutdown {
                    self.state = EngineState::Failed;
                    return Err(EngineError::ShutdownFailed {
                        engine_id: self.descriptor.id().clone(),
                        message: Arc::from("simulated shutdown failure"),
                    });
                }
                let next_state = if self.failures.immediate_stop_on_shutdown {
                    EngineState::Stopped
                } else {
                    EngineState::ShutdownRequested
                };
                self.state = next_state;
                Ok(ShutdownReceipt::new(next_state, false, false))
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

fn sample_snapshot(generation: u64) -> Result<DomainSnapshot, Box<dyn Error>> {
    let group_id = UpstreamGroupId::new("default-group")?;
    let endpoint = UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(8080)?);
    let group = UpstreamGroup::new(
        group_id.clone(),
        [Backend::new(BackendId::new("b1")?, endpoint)],
    )?;
    let route = Route::new(
        RouteId::new("root-route")?,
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

fn sample_descriptor() -> Result<EngineDescriptor, Box<dyn Error>> {
    let id = EngineId::new("fake-proxy-v1")?;
    Ok(EngineDescriptor::new(
        id,
        "Fake Test Proxy Engine",
        Some("0.1.0"),
        Some("0.1.1"),
    )?)
}

/// Reusable lifecycle contract verification helper for any [`ProxyEngine`] implementation.
fn assert_happy_lifecycle_contract<E: ProxyEngine>(
    engine: &mut E,
    handle: RuntimeHandle,
) -> Result<(), Box<dyn Error>> {
    assert_eq!(engine.state(), EngineState::Created);
    assert!(!engine.descriptor().id().as_str().is_empty());
    assert!(!engine.descriptor().display_name().is_empty());

    // Start before prepare must fail.
    let start_early = engine.start();
    assert!(matches!(
        start_early,
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Created,
            action: EngineAction::Start,
        })
    ));
    assert_eq!(engine.state(), EngineState::Created);

    // Shutdown before start must fail.
    let shutdown_early = engine.request_shutdown();
    assert!(matches!(
        shutdown_early,
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Created,
            action: EngineAction::RequestShutdown,
        })
    ));

    // Prepare -> Prepared.
    engine.prepare(handle)?;
    assert_eq!(engine.state(), EngineState::Prepared);

    // Repeated prepare is rejected.
    let store_extra = RuntimeStore::new(sample_snapshot(99)?);
    let repeat_prepare = engine.prepare(store_extra.acquire());
    assert!(matches!(
        repeat_prepare,
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Prepared,
            action: EngineAction::Prepare,
        })
    ));

    // Shutdown from Prepared (unstarted) is rejected.
    let shutdown_prepared = engine.request_shutdown();
    assert!(matches!(
        shutdown_prepared,
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Prepared,
            action: EngineAction::RequestShutdown,
        })
    ));

    // Start -> Running.
    engine.start()?;
    assert_eq!(engine.state(), EngineState::Running);

    // Repeated start is rejected.
    let repeat_start = engine.start();
    assert!(matches!(
        repeat_start,
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Running,
            action: EngineAction::Start,
        })
    ));

    // Shutdown -> ShutdownRequested or Stopped; never falsely claims drained.
    let receipt = engine.request_shutdown()?;
    assert!(!receipt.already_requested());
    assert!(!receipt.connections_drained());
    assert!(matches!(
        receipt.state(),
        EngineState::ShutdownRequested | EngineState::Stopped
    ));
    assert_eq!(engine.state(), receipt.state());

    // Repeated shutdown is idempotent.
    let receipt_repeat = engine.request_shutdown()?;
    assert!(receipt_repeat.already_requested());
    assert_eq!(receipt_repeat.state(), receipt.state());

    Ok(())
}

#[test]
fn descriptor_validates_id_and_metadata_without_rust_type_names() -> Result<(), Box<dyn Error>> {
    assert!(matches!(
        EngineId::new(""),
        Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::EmptyId
        })
    ));
    assert!(matches!(
        EngineId::new("a".repeat(65)),
        Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::IdTooLong
        })
    ));
    assert!(matches!(
        EngineId::new("-invalid"),
        Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::InvalidIdStart
        })
    ));
    assert!(matches!(
        EngineId::new("taiz::engine::FakeEngine"),
        Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::InvalidIdCharacter
        })
    ));
    assert!(matches!(
        EngineId::new("bad..id"),
        Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::ConsecutiveDotsInId
        })
    ));

    let id = EngineId::new("pingora-adapter_v1")?;
    assert!(matches!(
        EngineDescriptor::new(id.clone(), "   ", None, None),
        Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::EmptyDisplayName
        })
    ));
    assert!(matches!(
        EngineDescriptor::new(id.clone(), "Pingora", Some("  "), None),
        Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::EmptyVersionString
        })
    ));
    assert!(matches!(
        EngineDescriptor::new(id.clone(), "Pingora", None, Some("")),
        Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::EmptyVersionString
        })
    ));

    let minimal = EngineDescriptor::new(id, "Minimal Adapter", None, None)?;
    assert_eq!(minimal.id().as_str(), "pingora-adapter_v1");
    assert_eq!(minimal.display_name(), "Minimal Adapter");
    assert_eq!(minimal.engine_version(), None);
    assert_eq!(minimal.adapter_version(), None);

    Ok(())
}

#[test]
fn capability_representation_is_complete_and_deterministic() {
    assert_eq!(Capability::ALL.len(), 10);

    let set_a = CapabilitySet::new()
        .with(Capability::Http11, CapabilitySupport::Supported)
        .with(
            Capability::TlsTermination,
            CapabilitySupport::conditional(
                CapabilityCondition::RequiresTlsCredentials,
                Some("requires server certificate and private key"),
            ),
        )
        .with(Capability::Http3, CapabilitySupport::Unsupported);

    let set_b = CapabilitySet::new()
        .with(Capability::Http3, CapabilitySupport::Unsupported)
        .with(
            Capability::TlsTermination,
            CapabilitySupport::conditional(
                CapabilityCondition::RequiresTlsCredentials,
                Some("requires server certificate and private key"),
            ),
        )
        .with(Capability::Http11, CapabilitySupport::Supported);

    let list_a: Vec<_> = set_a.iter().collect();
    let list_b: Vec<_> = set_b.iter().collect();
    assert_eq!(list_a, list_b);
    assert_eq!(list_a.len(), Capability::ALL.len());
    assert_eq!(
        set_a.get(Capability::TcpProxy),
        &CapabilitySupport::Unsupported
    );
}

#[test]
fn capability_negotiation_handles_supported_unsupported_conditional_and_duplicates()
-> Result<(), Box<dyn Error>> {
    let caps = CapabilitySet::new()
        .with(Capability::Http11, CapabilitySupport::Supported)
        .with(
            Capability::Http2,
            CapabilitySupport::conditional(CapabilityCondition::RequiresTlsEnabled, None),
        )
        .with(
            Capability::TlsTermination,
            CapabilitySupport::conditional(
                CapabilityCondition::RequiresTlsCredentials,
                Some("server cert required"),
            ),
        )
        .with(
            Capability::ListenerReconfiguration,
            CapabilitySupport::conditional(
                CapabilityCondition::RequiresProcessReplacementSupport,
                None,
            ),
        );

    let ctx_tls = CapabilityContext {
        tls_credentials_configured: true,
        tls_enabled: true,
        cleartext_http2_enabled: false,
        linux_platform: true,
        process_replacement_supported: false,
    };

    // Required supported + satisfied conditional + optional unsupported -> passes.
    let reqs_ok = [
        CapabilityRequirement::required(Capability::Http11),
        CapabilityRequirement::required(Capability::Http2),
        CapabilityRequirement::required(Capability::TlsTermination),
        CapabilityRequirement::optional(Capability::Http3),
        CapabilityRequirement::optional(Capability::ListenerReconfiguration),
    ];
    let negotiated = negotiate_capabilities(&caps, &reqs_ok, &ctx_tls)?;
    assert_eq!(
        negotiated.status(Capability::Http11),
        Some(CapabilityNegotiationStatus::Available)
    );
    assert_eq!(
        negotiated.status(Capability::Http2),
        Some(CapabilityNegotiationStatus::Available)
    );
    assert_eq!(
        negotiated.status(Capability::Http3),
        Some(CapabilityNegotiationStatus::OptionalUnavailable)
    );
    assert_eq!(
        negotiated.status(Capability::ListenerReconfiguration),
        Some(CapabilityNegotiationStatus::OptionalUnavailable)
    );

    // Unmet conditional required capability -> UnmetConditionalCapability.
    let ctx_no_tls = CapabilityContext::for_current_platform();
    let cond_err = match negotiate_capabilities(
        &caps,
        &[CapabilityRequirement::required(Capability::TlsTermination)],
        &ctx_no_tls,
    ) {
        Ok(_) => return Err("expected unmet conditional capability error".into()),
        Err(err) => err,
    };
    assert_eq!(cond_err.code(), EngineErrorCode::UnmetConditionalCapability);
    assert_eq!(cond_err.mismatches().len(), 1);
    assert_eq!(
        cond_err.mismatches()[0].capability(),
        Capability::TlsTermination
    );
    assert!(matches!(
        cond_err.mismatches()[0].reason(),
        CapabilityFailureReason::UnmetCondition {
            condition: CapabilityCondition::RequiresTlsCredentials,
            ..
        }
    ));

    // Unsupported required capability -> MissingRequiredCapability.
    let unsup_err = match negotiate_capabilities(
        &caps,
        &[CapabilityRequirement::required(Capability::UdpProxy)],
        &ctx_tls,
    ) {
        Ok(_) => return Err("expected unsupported capability error".into()),
        Err(err) => err,
    };
    assert_eq!(unsup_err.code(), EngineErrorCode::MissingRequiredCapability);
    assert_eq!(unsup_err.mismatches()[0].capability(), Capability::UdpProxy);
    assert_eq!(
        unsup_err.mismatches()[0].reason(),
        &CapabilityFailureReason::Unsupported
    );

    // Duplicate requirements merge Required > Optional and failures stay insertion-order independent.
    let order_1 = [
        CapabilityRequirement::required(Capability::UdpProxy),
        CapabilityRequirement::optional(Capability::Http2),
        CapabilityRequirement::required(Capability::Http2),
    ];
    let order_2 = [
        CapabilityRequirement::required(Capability::Http2),
        CapabilityRequirement::optional(Capability::Http2),
        CapabilityRequirement::required(Capability::UdpProxy),
    ];
    let err_1 = negotiate_capabilities(&caps, &order_1, &ctx_no_tls).err();
    let err_2 = negotiate_capabilities(&caps, &order_2, &ctx_no_tls).err();
    assert_eq!(err_1, err_2);
    let Some(mixed_err) = err_1 else {
        return Err("expected mixed capability error".into());
    };
    assert_eq!(mixed_err.code(), EngineErrorCode::IncompatibleCapabilities);
    assert_eq!(mixed_err.mismatches().len(), 2);
    assert_eq!(mixed_err.mismatches()[0].capability(), Capability::Http2);
    assert_eq!(mixed_err.mismatches()[1].capability(), Capability::UdpProxy);

    Ok(())
}

#[test]
fn fake_engine_satisfies_contract_and_failure_semantics() -> Result<(), Box<dyn Error>> {
    let store = RuntimeStore::new(sample_snapshot(1)?);
    let caps = CapabilitySet::new()
        .with(Capability::Http11, CapabilitySupport::Supported)
        .with(Capability::GracefulShutdown, CapabilitySupport::Supported);

    // Happy path with ShutdownRequested.
    let mut engine = FakeEngine::new(
        sample_descriptor()?,
        caps.clone(),
        FakeFailureMode::default(),
    );
    let negotiated = engine.validate_capabilities(
        &[
            CapabilityRequirement::required(Capability::Http11),
            CapabilityRequirement::required(Capability::GracefulShutdown),
        ],
        &CapabilityContext::for_current_platform(),
    )?;
    assert_eq!(
        negotiated.status(Capability::Http11),
        Some(CapabilityNegotiationStatus::Available)
    );
    assert_happy_lifecycle_contract(&mut engine, store.acquire())?;
    assert_eq!(
        engine.prepared_generation(),
        Some(RuntimeGeneration::new(1))
    );

    // Immediate-stop adapter path.
    let mut immediate = FakeEngine::new(
        sample_descriptor()?,
        caps.clone(),
        FakeFailureMode {
            immediate_stop_on_shutdown: true,
            ..FakeFailureMode::default()
        },
    );
    assert_happy_lifecycle_contract(&mut immediate, store.acquire())?;
    assert_eq!(immediate.state(), EngineState::Stopped);

    // Prepare failure must not yield Prepared, and start must be rejected.
    let mut fail_prep = FakeEngine::new(
        sample_descriptor()?,
        caps.clone(),
        FakeFailureMode {
            fail_prepare: true,
            ..FakeFailureMode::default()
        },
    );
    let prep_err = fail_prep.prepare(store.acquire());
    assert!(matches!(
        prep_err,
        Err(EngineError::PreparationFailed { .. })
    ));
    assert_eq!(fail_prep.state(), EngineState::Failed);
    assert!(matches!(
        fail_prep.start(),
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Failed,
            action: EngineAction::Start,
        })
    ));

    // Start failure must not yield Running, and shutdown must be rejected.
    let mut fail_start = FakeEngine::new(
        sample_descriptor()?,
        caps.clone(),
        FakeFailureMode {
            fail_start: true,
            ..FakeFailureMode::default()
        },
    );
    fail_start.prepare(store.acquire())?;
    let start_err = fail_start.start();
    assert!(matches!(
        start_start_err(&start_err),
        Some(EngineErrorCode::StartFailed)
    ));
    assert_eq!(fail_start.state(), EngineState::Failed);
    assert!(matches!(
        fail_start.request_shutdown(),
        Err(EngineError::InvalidLifecycleTransition {
            from: EngineState::Failed,
            action: EngineAction::RequestShutdown,
        })
    ));

    // Shutdown failure transitions to Failed and returns ShutdownFailed.
    let mut fail_shutdown = FakeEngine::new(
        sample_descriptor()?,
        caps,
        FakeFailureMode {
            fail_shutdown: true,
            ..FakeFailureMode::default()
        },
    );
    fail_shutdown.prepare(store.acquire())?;
    fail_shutdown.start()?;
    let shutdown_err = fail_shutdown.request_shutdown();
    assert!(matches!(
        shutdown_err,
        Err(EngineError::ShutdownFailed { .. })
    ));
    assert_eq!(fail_shutdown.state(), EngineState::Failed);

    // EngineReported error exposes stable code.
    let reported = EngineError::EngineReported {
        engine_id: EngineId::new("fake-proxy-v1")?,
        message: Arc::from("internal fault"),
    };
    assert_eq!(reported.code(), EngineErrorCode::EngineReported);
    assert!(!reported.to_string().is_empty());

    // Runtime boundary: Engine does not own or mutate RuntimeStore publication.
    let mut boundary_engine = FakeEngine::new(
        sample_descriptor()?,
        CapabilitySet::new(),
        FakeFailureMode::default(),
    );
    boundary_engine.prepare(store.acquire())?;
    store.publish(sample_snapshot(2)?)?;
    assert_eq!(store.active_generation(), RuntimeGeneration::new(2));
    assert_eq!(
        boundary_engine.prepared_generation(),
        Some(RuntimeGeneration::new(1))
    );

    // Trait-object compatibility check.
    let dyn_engine: &mut dyn ProxyEngine = &mut boundary_engine;
    assert_eq!(dyn_engine.state(), EngineState::Prepared);

    Ok(())
}

fn start_start_err(res: &Result<(), EngineError>) -> Option<EngineErrorCode> {
    res.as_ref().err().map(EngineError::code)
}
