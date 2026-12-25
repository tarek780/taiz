//! Cross-crate integration tests for WP-009-O error handling, `CorrelationContext`,
//! `RuntimeStore` reload metrics, `tracing` instrumentation, and bulkhead-backed load shedding.

use std::error::Error;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, PathPrefix, Port, Route, RouteId, RuntimeGeneration,
    Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::engine::{EngineError, EngineId};
use taiz::observability::{
    AtomicMetricsRegistry, ErrorCategory, ErrorKindClass, ReloadOutcomeLabel, TaizErrorMetadata,
};
use taiz::pipeline::{
    BodyStreamState, HeaderMetadata, PipelineErrorCode, RequestContext, RequestDescription,
};
use taiz::resilience::{
    BulkheadConfig, LoadSheddingConfig, RateLimitContext, RequestPriority, ResilienceErrorCode,
    ResiliencePolicyConfig, ResiliencePolicyEngine,
};
use taiz::routing::{RoutingError, RoutingInput, SnapshotRouter};
use taiz::runtime::RuntimeStore;
use tracing::Subscriber;
use tracing::field::{Field, Visit};
use tracing::span::Attributes;
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};

#[derive(Default)]
struct FieldVisitor {
    text: String,
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.text.push_str(field.name());
        self.text.push('=');
        self.text.push_str(&format!("{value:?}"));
        self.text.push(' ');
    }
}

#[derive(Default, Clone)]
struct CapturingLayer {
    spans: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Vec<String>>>,
}

impl<S: Subscriber> Layer<S> for CapturingLayer {
    fn on_new_span(&self, attrs: &Attributes<'_>, _id: &tracing::span::Id, _ctx: Context<'_, S>) {
        if let Ok(mut guard) = self.spans.lock() {
            guard.push(attrs.metadata().name().to_string());
        }
    }

    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        if let Ok(mut guard) = self.events.lock() {
            guard.push(visitor.text);
        }
    }
}

fn make_snapshot(generation: u64) -> Result<DomainSnapshot, Box<dyn Error>> {
    let gid = UpstreamGroupId::new("api")?;
    let ep = UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(8080)?);
    let group = UpstreamGroup::new(gid.clone(), [Backend::new(BackendId::new("b-1")?, ep)])?;
    let route = Route::new(
        RouteId::new("r-api")?,
        Some(Host::parse("example.test")?),
        PathPrefix::new("/api")?,
        [],
        gid,
    );
    Ok(DomainSnapshot::new(
        RuntimeGeneration::new(generation),
        [route],
        [group],
    )?)
}

#[test]
fn runtime_reload_metrics_correlation_and_tracing_spans_work() -> Result<(), Box<dyn Error>> {
    let layer = CapturingLayer::default();
    let subscriber = tracing_subscriber::registry().with(layer.clone());
    let _guard = tracing::subscriber::set_default(subscriber);

    let metrics = Arc::new(AtomicMetricsRegistry::new());
    let store = RuntimeStore::with_metrics(make_snapshot(1)?, metrics.clone());

    // Published reload increments Published metric and emits runtime.publish span.
    let handle_v2 = store.publish(make_snapshot(2)?)?;
    assert_eq!(handle_v2.generation(), RuntimeGeneration::new(2));

    // Rejected non-newer reload preserves LKG and increments RejectedNotNewer metric.
    let err = store.publish(make_snapshot(1)?).unwrap_err();
    assert_eq!(err.code_str(), "RUNTIME_GENERATION_NOT_NEWER");
    assert_eq!(err.subsystem(), "runtime");
    assert_eq!(err.category(), ErrorCategory::Lifecycle);
    assert_eq!(err.error_class(), ErrorKindClass::ExpectedOperational);
    assert_eq!(store.active_generation(), RuntimeGeneration::new(2));

    let snap = metrics.snapshot();
    assert_eq!(
        snap.runtime_reloads.get(&ReloadOutcomeLabel::Published),
        Some(&1)
    );
    assert_eq!(
        snap.runtime_reloads
            .get(&ReloadOutcomeLabel::RejectedNotNewer),
        Some(&1)
    );

    // RequestContext carries CorrelationContext bound to pinned RuntimeGeneration.
    let req_ctx = RequestContext::new(handle_v2.clone(), None);
    assert!(req_ctx.correlation().request_id().is_some());
    assert_eq!(
        req_ctx.correlation().generation(),
        Some(RuntimeGeneration::new(2))
    );

    // Routing resolution emits routing.resolve span without sensitive headers.
    let req = RequestDescription::new(
        taiz::domain::HttpMethod::GET,
        Some("example.test"),
        "/api/v1/items",
        HeaderMetadata::default(),
        BodyStreamState::Empty,
        RuntimeGeneration::new(2),
    )?;
    let input = RoutingInput::from_request(&req, &handle_v2)?;
    let resolved = SnapshotRouter::new().resolve(&input)?;
    assert!(resolved.is_some());

    let spans = layer.spans.lock().map_err(|_| "spans lock poisoned")?;
    assert!(spans.iter().any(|s| s == "runtime.publish"));
    assert!(spans.iter().any(|s| s == "routing.resolve"));

    let events = layer.events.lock().map_err(|_| "events lock poisoned")?;
    for ev in events.iter() {
        let lower = ev.to_lowercase();
        assert!(!lower.contains("authorization"));
        assert!(!lower.contains("secret"));
    }
    Ok(())
}

#[test]
fn error_metadata_and_routing_to_pipeline_source_chain_are_preserved() -> Result<(), Box<dyn Error>>
{
    let routing_err = RoutingError::MissingUpstreamGroup {
        route_id: Some(RouteId::new("r-1")?),
        group_id: UpstreamGroupId::new("missing")?,
        generation: RuntimeGeneration::new(3),
    };
    assert_eq!(routing_err.subsystem(), "routing");
    assert_eq!(routing_err.category(), ErrorCategory::Routing);

    let pipeline_err = routing_err.into_pipeline_error();
    assert_eq!(
        pipeline_err.code(),
        PipelineErrorCode::InternalAdapterFailure
    );
    assert_eq!(pipeline_err.subsystem(), "pipeline");
    assert_eq!(
        pipeline_err.error_class(),
        ErrorKindClass::ProgrammingDefect
    );
    assert!(
        pipeline_err.source().is_some(),
        "causal RoutingError source chain must be preserved"
    );

    let engine_err = EngineError::StartFailed {
        engine_id: EngineId::new("pingora")?,
        message: Arc::from("bind failed"),
    };
    assert_eq!(engine_err.subsystem(), "engine");
    assert_eq!(engine_err.category(), ErrorCategory::Lifecycle);
    assert_eq!(
        engine_err.error_class(),
        ErrorKindClass::ExpectedOperational
    );
    Ok(())
}

#[test]
fn resilience_admit_request_uses_configured_bulkhead_limit_for_load_shedding()
-> Result<(), Box<dyn Error>> {
    let generation = RuntimeGeneration::new(1);
    let mut cfg = ResiliencePolicyConfig::for_generation(generation);
    cfg.bulkhead =
        BulkheadConfig::with_static_limit(NonZeroUsize::new(2).unwrap_or(NonZeroUsize::MIN));
    cfg.load_shedding = LoadSheddingConfig {
        enabled: true,
        best_effort_shed_percent: 50,
        normal_shed_percent: 100,
        high_shed_percent: 100,
        min_remaining_deadline: Duration::ZERO,
    };
    let engine = ResiliencePolicyEngine::with_defaults(cfg)?;
    let trace_id = taiz::observability::CorrelationContext::for_background(
        taiz::observability::OperationScope::Resilience,
        Some(generation),
    )
    .trace_id();
    let rate_ctx = RateLimitContext {
        generation,
        route_id: None,
        group_id: UpstreamGroupId::new("api")?,
        scope_key: Arc::from("default"),
    };

    // Admit 1 Normal request -> inflight=1 out of configured limit=2 (50% utilization!).
    let p1 = engine
        .admit_request(
            generation,
            &rate_ctx,
            RequestPriority::Normal,
            None,
            trace_id,
        )?
        .expect("permit 1");

    // Next BestEffort request must be shed at 50% (would NOT trigger if hardcoded 1024 were used!).
    let err = engine
        .admit_request(
            generation,
            &rate_ctx,
            RequestPriority::BestEffort,
            None,
            trace_id,
        )
        .expect_err("expected load shedding at 50% of configured limit 2");
    assert_eq!(err.code(), ResilienceErrorCode::LoadShed);

    drop(p1);
    Ok(())
}
