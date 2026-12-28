//! Observability platform & foundation crate for `taiz` (`WP-009-O` + `WP-012`).
//!
//! Preserves the WP-009-O foundation (`error`, `correlation`, `metrics`, `telemetry`, `otel`)
//! and adds W3C propagation (`propagation`), head-based sampling (`sampling`), sensitive field
//! redaction (`redaction`), bounded Prometheus text exposition (`prometheus`), separated
//! operational health diagnostics (`diagnostics`), and telemetry contracts for future Cache
//! (`cache_contracts`) and HTTP/3 (`http3_contracts`) providers.

pub mod cache_contracts;
pub mod correlation;
pub mod diagnostics;
pub mod error;
pub mod http3_contracts;
pub mod metrics;
pub mod otel;
#[cfg(feature = "otlp")]
pub mod otlp_exporter;
pub mod prometheus;
pub mod prometheus_http;
pub mod propagation;
pub mod redaction;
pub mod sampling;
pub mod telemetry;

pub use cache_contracts::{
    CacheOperation, CacheProviderCapabilities, CacheTelemetrySink, CacheTier,
};
pub use correlation::{
    CorrelationContext, OperationScope, RequestId, SpanId, TraceId, sanitize_diagnostic_label,
};
pub use diagnostics::{
    ExporterHealthStatus, LivenessStatus, OperationalDiagnostics, ReadinessStatus,
};
pub use error::{
    ErrorCategory, ErrorKindClass, ObservabilityError, SharedErrorSource, TaizErrorMetadata,
};
pub use http3_contracts::{Http3EventKind, Http3TelemetrySink, QuicEventKind};
pub use metrics::{
    AlgorithmLabel, AtomicMetricsRegistry, BreakerLabel, HealthLabel, MetricsRecorder,
    MetricsSnapshot, NoopMetricsRecorder, OutcomeLabel, RejectionLabel, ReloadOutcomeLabel,
    StatusClassLabel, SubsystemLabel,
};
#[cfg(feature = "subscriber")]
pub use otel::try_init_local_subscriber;
pub use otel::{CollectorMode, ObservabilityProvider, OtelBoundaryConfig};
#[cfg(feature = "otlp")]
pub use otlp_exporter::OtlpTelemetryHandle;
pub use prometheus::{PrometheusExporterConfig, render_prometheus_text};
pub use prometheus_http::PrometheusHttpServer;
pub use propagation::{BaggageLimits, W3cBaggage, W3cTraceParent, W3cTraceState};
pub use redaction::{REDACTED_VALUE, RedactionPolicy};
pub use sampling::{SamplerPolicy, SamplingDecision};
pub use telemetry::{
    BackpressurePolicy, BoundedTelemetryDispatcher, InMemoryTelemetryExporter, NoopTelemetrySink,
    TelemetryEvent, TelemetryExporter, TelemetryPipelineConfig, TelemetrySink,
};
