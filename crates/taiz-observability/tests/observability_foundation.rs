//! Tests for `taiz-observability` (`WP-009-O`).

use std::collections::BTreeMap;
use std::error::Error;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use taiz_domain::{
    BackendId, DomainError, HostErrorKind, RouteId, RuntimeGeneration, UpstreamGroupId,
};
use taiz_observability::{
    AlgorithmLabel, AtomicMetricsRegistry, BackpressurePolicy, BoundedTelemetryDispatcher,
    BreakerLabel, CollectorMode, CorrelationContext, ErrorCategory, ErrorKindClass, HealthLabel,
    InMemoryTelemetryExporter, MetricsRecorder, ObservabilityError, OperationScope,
    OtelBoundaryConfig, OutcomeLabel, RejectionLabel, ReloadOutcomeLabel, SharedErrorSource,
    StatusClassLabel, TaizErrorMetadata, TelemetryEvent, TelemetryExporter,
    TelemetryPipelineConfig, TelemetrySink, sanitize_diagnostic_label,
};
use tracing::span::Attributes;
use tracing::{Id, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::prelude::*;

struct FailingExporter {
    attempts: AtomicUsize,
    panic_on_export: bool,
}

impl TelemetryExporter for FailingExporter {
    fn export_batch(&self, _events: &[TelemetryEvent]) -> Result<(), ObservabilityError> {
        self.attempts.fetch_add(1, Ordering::Relaxed);
        if self.panic_on_export {
            panic!("simulated collector transport panic");
        }
        Err(ObservabilityError::ExporterFailed {
            operation: "export",
            reason: Arc::from("collector unreachable"),
            source: None,
        })
    }
}

struct BlockingExporter {
    gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
}

impl TelemetryExporter for BlockingExporter {
    fn export_batch(&self, _events: &[TelemetryEvent]) -> Result<(), ObservabilityError> {
        let (lock, cv) = &*self.gate;
        if let Ok(mut guard) = lock.lock() {
            while !*guard {
                let Ok(next) = cv.wait(guard) else {
                    break;
                };
                guard = next;
            }
        }
        Ok(())
    }
}

type SpanRecord = (String, Option<String>);

#[derive(Default)]
struct RecordingLayer {
    spans: Arc<Mutex<Vec<SpanRecord>>>,
    events: Arc<Mutex<Vec<String>>>,
}

impl<S: Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>> Layer<S>
    for RecordingLayer
{
    fn on_new_span(&self, attrs: &Attributes<'_>, _id: &Id, ctx: Context<'_, S>) {
        let parent_name = ctx.lookup_current().map(|s| s.name().to_string());
        if let Ok(mut guard) = self.spans.lock() {
            guard.push((attrs.metadata().name().to_string(), parent_name));
        }
    }

    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        struct MsgVisitor(BTreeMap<String, String>);
        impl tracing::field::Visit for MsgVisitor {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0
                    .insert(field.name().to_string(), format!("{value:?}"));
            }
        }
        let mut vis = MsgVisitor(BTreeMap::new());
        event.record(&mut vis);
        if let Ok(mut guard) = self.events.lock() {
            guard.push(format!("{:?}", vis.0));
        }
    }
}

#[test]
fn error_source_chain_metadata_and_redaction_hold() -> Result<(), Box<dyn Error>> {
    let domain_err = DomainError::InvalidHost {
        reason: HostErrorKind::Empty,
    };
    let wrapped = ObservabilityError::ExporterFailed {
        operation: "export",
        reason: Arc::from("upstream validation rejected batch"),
        source: Some(SharedErrorSource::new(domain_err)),
    };

    assert_eq!(wrapped.code_str(), "OBS_EXPORTER_FAILED");
    assert_eq!(wrapped.subsystem(), "observability");
    assert_eq!(wrapped.operation(), "export");
    assert_eq!(wrapped.category(), ErrorCategory::Telemetry);
    assert_eq!(wrapped.error_class(), ErrorKindClass::ExpectedOperational);
    assert!(!wrapped.is_retryable());
    assert!(wrapped.source().is_some());
    assert!(
        wrapped
            .source()
            .ok_or("expected causal source")?
            .to_string()
            .contains("invalid host")
    );

    assert_eq!(
        sanitize_diagnostic_label("Authorization: Bearer secret-jwt", 64),
        "[REDACTED]"
    );
    assert_eq!(
        sanitize_diagnostic_label("clean-status\nline", 32),
        "clean-status line"
    );

    Ok(())
}

#[test]
fn correlation_context_and_span_parent_child_propagation() -> Result<(), Box<dyn Error>> {
    let layer = RecordingLayer::default();
    let spans_ref = Arc::clone(&layer.spans);
    let events_ref = Arc::clone(&layer.events);
    let subscriber = tracing_subscriber::registry().with(layer);

    tracing::subscriber::with_default(subscriber, || {
        let root = CorrelationContext::for_request(RuntimeGeneration::new(3))
            .with_route(RouteId::new("api-r").unwrap_or_else(|_| unreachable!()))
            .with_upstream_group(UpstreamGroupId::new("api-g").unwrap_or_else(|_| unreachable!()));
        let child = root
            .child(OperationScope::LoadBalancing)
            .with_backend(BackendId::new("b1").unwrap_or_else(|_| unreachable!()));

        assert_eq!(child.request_id(), root.request_id());
        assert_eq!(child.trace_id(), root.trace_id());
        assert_eq!(child.parent_span_id(), Some(root.span_id()));
        assert_ne!(child.span_id(), root.span_id());
        assert_eq!(child.generation(), Some(RuntimeGeneration::new(3)));

        // Background task context has `request_id == None`.
        let bg = CorrelationContext::for_background(
            OperationScope::HealthProbe,
            Some(RuntimeGeneration::new(3)),
        );
        assert_eq!(bg.request_id(), None);
        assert_eq!(bg.operation(), OperationScope::HealthProbe);

        let root_span = root.enter_span("request_admit");
        let _r_enter = root_span.enter();
        let child_span = child.enter_span("backend_select");
        let _c_enter = child_span.enter();
        tracing::info!(backend = "b1", "selected backend");
    });

    let recorded_spans = spans_ref.lock().map_err(|_| "lock")?.clone();
    assert_eq!(recorded_spans.len(), 2);
    assert_eq!(recorded_spans[0], ("taiz.op".to_string(), None));
    assert_eq!(
        recorded_spans[1],
        ("taiz.op".to_string(), Some("taiz.op".to_string()))
    );
    let events = events_ref.lock().map_err(|_| "lock")?.clone();
    assert_eq!(events.len(), 1);
    assert!(events[0].contains("selected backend"));

    Ok(())
}

#[test]
fn bounded_metrics_and_telemetry_failure_isolation() -> Result<(), Box<dyn Error>> {
    let metrics = Arc::new(AtomicMetricsRegistry::new());
    metrics.record_request(
        OutcomeLabel::Success,
        StatusClassLabel::Success2xx,
        Duration::from_millis(5),
    );
    metrics.add_active_reservations(1);
    metrics.add_active_reservations(-1);
    metrics.record_backend_selection(AlgorithmLabel::RoundRobin, OutcomeLabel::Success);
    metrics.record_selection_feedback(
        AlgorithmLabel::RoundRobin,
        OutcomeLabel::Success,
        Duration::from_millis(4),
    );
    metrics.record_retry(true, "approved");
    metrics.record_retry(false, "budget_exhausted");
    metrics.record_failover(true);
    metrics.record_circuit_transition(BreakerLabel::Closed, BreakerLabel::Open);
    metrics.record_health_transition(HealthLabel::Unknown, HealthLabel::Unhealthy);
    metrics.record_health_probe(OutcomeLabel::TimedOut);
    metrics.add_bulkhead_inflight(2);
    metrics.add_bulkhead_inflight(-2);
    metrics.record_rejection(RejectionLabel::BulkheadFull);
    metrics.record_outlier_event(true);
    metrics.record_fallback(true);
    metrics.record_runtime_reload(ReloadOutcomeLabel::Published);

    let snap = metrics.snapshot();
    assert_eq!(snap.active_request_reservations, 0);
    assert_eq!(snap.bulkhead_inflight, 0);
    assert_eq!(snap.request_latency_count, 1);
    assert_eq!(snap.retries_approved, 1);
    assert_eq!(snap.failovers_succeeded, 1);
    assert_eq!(snap.outlier_ejections, 1);
    assert_eq!(snap.fallbacks_served, 1);
    assert_eq!(
        snap.runtime_reloads.get(&ReloadOutcomeLabel::Published),
        Some(&1)
    );

    // 1. InMemory exporter + graceful shutdown flush.
    let mem_exp = Arc::new(InMemoryTelemetryExporter::new());
    let disp = BoundedTelemetryDispatcher::start(
        TelemetryPipelineConfig::default(),
        Arc::clone(&mem_exp) as Arc<dyn TelemetryExporter>,
        Arc::clone(&metrics) as Arc<dyn MetricsRecorder>,
    )?;
    let sample_ev = TelemetryEvent::RuntimeReload {
        generation: RuntimeGeneration::new(2),
        outcome: ReloadOutcomeLabel::Published,
    };
    disp.try_emit(sample_ev.clone())?;
    assert!(disp.shutdown(Duration::from_secs(2))?);
    assert!(mem_exp.was_flushed());
    assert_eq!(mem_exp.exported_events(), vec![sample_ev.clone()]);

    // 2. Collector error and exporter panic NEVER panic callers or break execution.
    let panicking_exp = Arc::new(FailingExporter {
        attempts: AtomicUsize::new(0),
        panic_on_export: true,
    });
    let fail_disp = BoundedTelemetryDispatcher::start(
        TelemetryPipelineConfig::default(),
        Arc::clone(&panicking_exp) as Arc<dyn TelemetryExporter>,
        Arc::clone(&metrics) as Arc<dyn MetricsRecorder>,
    )?;
    fail_disp.try_emit(sample_ev.clone())?;
    assert!(fail_disp.shutdown(Duration::from_secs(2))?);
    assert!(panicking_exp.attempts.load(Ordering::Relaxed) >= 1);
    assert!(metrics.snapshot().telemetry_dropped_events >= 1);

    // 3. Saturated bounded queue drops cleanly without blocking callers.
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let blocking_exp = Arc::new(BlockingExporter {
        gate: Arc::clone(&gate),
    });
    let sat_disp = BoundedTelemetryDispatcher::start(
        TelemetryPipelineConfig {
            max_queue_capacity: NonZeroUsize::new(2).ok_or("nz")?,
            max_batch_size: NonZeroUsize::new(1).ok_or("nz")?,
            backpressure: BackpressurePolicy::DropNewest,
        },
        blocking_exp,
        Arc::clone(&metrics) as Arc<dyn MetricsRecorder>,
    )?;

    // Saturate worker + queue=2:
    let mut dropped = 0_usize;
    for _ in 0..8 {
        if let Err(ObservabilityError::QueueSaturated { .. }) = sat_disp.try_emit(sample_ev.clone())
        {
            dropped += 1;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(dropped >= 1, "bounded queue must drop when saturated");
    assert!(sat_disp.dropped_events() >= 1);

    // Release blocking exporter so clean shutdown succeeds.
    let (lock, cv) = &*gate;
    if let Ok(mut g) = lock.lock() {
        *g = true;
        cv.notify_all();
    }
    assert!(sat_disp.shutdown(Duration::from_secs(2))?);

    // 4. OTel boundary validation rejects missing OTLP endpoint cleanly and supports LocalOnly.
    assert!(OtelBoundaryConfig::default().validate().is_ok());
    let bad_otel = OtelBoundaryConfig {
        mode: CollectorMode::OtlpConfigured,
        otlp_endpoint: None,
        ..OtelBoundaryConfig::default()
    };
    assert!(bad_otel.validate().is_err());

    let _unused = AtomicBool::new(false);
    Ok(())
}
