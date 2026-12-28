//! Integration tests for `WP-012` Full Observability additions in `taiz-observability`.

use std::time::Duration;

use taiz_observability::{
    AtomicMetricsRegistry, BaggageLimits, CacheOperation, CacheProviderCapabilities,
    CacheTelemetrySink, CacheTier, ExporterHealthStatus, Http3EventKind, Http3TelemetrySink,
    LivenessStatus, MetricsRecorder, OperationalDiagnostics, OutcomeLabel,
    PrometheusExporterConfig, QuicEventKind, REDACTED_VALUE, ReadinessStatus, RedactionPolicy,
    RejectionLabel, ReloadOutcomeLabel, SamplerPolicy, SamplingDecision, StatusClassLabel,
    W3cBaggage, W3cTraceParent, W3cTraceState, render_prometheus_text,
};

#[test]
fn w3c_traceparent_tracestate_and_baggage_validation_and_bounds()
-> Result<(), Box<dyn std::error::Error>> {
    let raw = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
    let tp = W3cTraceParent::parse(raw)?;
    assert!(tp.is_sampled());
    assert_eq!(tp.to_header_value(), raw);

    assert!(
        W3cTraceParent::parse("01-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01").is_err()
    );
    assert!(
        W3cTraceParent::parse("00-00000000000000000000000000000000-00f067aa0ba902b7-01").is_err()
    );
    assert!(
        W3cTraceParent::parse("00-4bf92f3577b34da6a3ce929d0e0e4736-0000000000000000-01").is_err()
    );

    let ts = W3cTraceState::parse("vendor1=val1, vendor2=val2")?;
    assert_eq!(ts.entries().len(), 2);
    assert!(W3cTraceState::parse("bad_no_equals").is_err());
    assert!(W3cTraceState::parse(&"a=b,".repeat(40)).is_err());

    let bag = W3cBaggage::parse("env=prod;prop=1,region=eu", BaggageLimits::default())?;
    assert_eq!(bag.entries().get("env").map(String::as_str), Some("prod"));
    assert!(
        W3cBaggage::parse(
            "a=1,b=2,c=3",
            BaggageLimits {
                max_entries: 2,
                max_total_bytes: 64
            }
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn sampling_and_redaction_policies_behave_deterministically() {
    assert_eq!(
        SamplerPolicy::AlwaysOn.should_sample(999, Some(false)),
        SamplingDecision::RecordAndSample
    );
    assert_eq!(
        SamplerPolicy::AlwaysOff.should_sample(0, Some(true)),
        SamplingDecision::Drop
    );
    assert_eq!(
        SamplerPolicy::ProbabilityPermille(100).should_sample(50, None),
        SamplingDecision::RecordAndSample
    );
    assert_eq!(
        SamplerPolicy::ProbabilityPermille(100).should_sample(500, None),
        SamplingDecision::Drop
    );
    assert_eq!(
        SamplerPolicy::ParentBased { root_permille: 0 }.should_sample(999, Some(true)),
        SamplingDecision::RecordAndSample
    );

    let policy = RedactionPolicy::default();
    assert_eq!(
        policy.redact_field("Authorization", "Bearer secret"),
        REDACTED_VALUE
    );
    assert_eq!(policy.redact_field("x-api-key", "abc"), REDACTED_VALUE);
    assert_eq!(
        policy.redact_field("content-type", "application/json"),
        "application/json"
    );
}

#[test]
fn prometheus_exposition_renders_bounded_metrics_and_defaults_loopback() {
    let cfg = PrometheusExporterConfig::default();
    assert!(!cfg.enabled);
    assert!(cfg.listen_addr.ip().is_loopback());
    assert_eq!(cfg.endpoint_path, "/metrics");

    let metrics = AtomicMetricsRegistry::new();
    metrics.record_request(
        OutcomeLabel::Success,
        StatusClassLabel::Success2xx,
        Duration::from_millis(12),
    );
    metrics.record_rejection(RejectionLabel::LoadShedding);
    metrics.record_runtime_reload(ReloadOutcomeLabel::Published);
    metrics.record_telemetry_drop(3);

    let text = render_prometheus_text(&metrics.snapshot());
    assert!(text.contains("# TYPE taiz_requests_total counter"));
    assert!(
        text.contains("taiz_requests_total{outcome=\"success\",status_class=\"Success2xx\"} 1")
    );
    assert!(text.contains("taiz_rejections_total{kind=\"LoadShedding\"} 1"));
    assert!(text.contains("taiz_runtime_reloads_total{outcome=\"Published\"} 1"));
    assert!(text.contains("taiz_telemetry_dropped_events_total 3"));
}

#[test]
fn operational_diagnostics_isolate_exporter_outages_from_readiness() {
    let diag = OperationalDiagnostics {
        liveness: LivenessStatus::Alive,
        readiness: ReadinessStatus::Ready,
        exporter_health: ExporterHealthStatus::Degraded,
        dropped_telemetry_events: 42,
        active_generation: 5,
    };
    assert!(diag.accepts_traffic());
}

struct MockCacheTelemetry(std::sync::atomic::AtomicUsize);
impl CacheTelemetrySink for MockCacheTelemetry {
    fn record_cache_operation(&self, _tier: CacheTier, _op: CacheOperation, _latency: Duration) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
}

struct MockHttp3Telemetry(std::sync::atomic::AtomicI64);
impl Http3TelemetrySink for MockHttp3Telemetry {
    fn record_quic_event(&self, _kind: QuicEventKind, _duration: Option<Duration>) {}
    fn record_http3_event(&self, _kind: Http3EventKind, _duration: Option<Duration>) {}
    fn add_active_http3_streams(&self, delta: i64) {
        self.0.fetch_add(delta, std::sync::atomic::Ordering::AcqRel);
    }
}

#[test]
fn cache_and_http3_telemetry_contracts_work_with_mocks() {
    let caps = CacheProviderCapabilities::default();
    assert!(!caps.reports_capacity);

    let cache_sink = MockCacheTelemetry(std::sync::atomic::AtomicUsize::new(0));
    cache_sink.record_cache_operation(
        CacheTier::L1Memory,
        CacheOperation::Hit,
        Duration::from_micros(50),
    );
    cache_sink.record_cache_operation(
        CacheTier::L2Distributed,
        CacheOperation::Miss,
        Duration::from_millis(2),
    );
    assert_eq!(cache_sink.0.load(std::sync::atomic::Ordering::Acquire), 2);

    let h3_sink = MockHttp3Telemetry(std::sync::atomic::AtomicI64::new(0));
    h3_sink.record_quic_event(
        QuicEventKind::HandshakeSucceeded,
        Some(Duration::from_millis(5)),
    );
    h3_sink.record_http3_event(Http3EventKind::Request, None);
    h3_sink.add_active_http3_streams(1);
    h3_sink.add_active_http3_streams(-1);
    assert_eq!(h3_sink.0.load(std::sync::atomic::Ordering::Acquire), 0);
}
