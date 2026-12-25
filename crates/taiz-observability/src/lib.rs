//! Observability foundation crate for `taiz` (`WP-009-O`).
//!
//! Provides:
//! - Structured error metadata and causal source wrappers ([`error`]).
//! - Non-duplicating correlation IDs & propagation contexts ([`correlation`]).
//! - Bounded-cardinality metrics abstractions ([`metrics`]).
//! - Non-blocking bounded async telemetry pipelines ([`telemetry`]).
//! - Composition-root OpenTelemetry boundary contracts ([`otel`]).

pub mod correlation;
pub mod error;
pub mod metrics;
pub mod otel;
pub mod telemetry;

pub use correlation::{
    CorrelationContext, OperationScope, RequestId, SpanId, TraceId, sanitize_diagnostic_label,
};
pub use error::{
    ErrorCategory, ErrorKindClass, ObservabilityError, SharedErrorSource, TaizErrorMetadata,
};
pub use metrics::{
    AlgorithmLabel, AtomicMetricsRegistry, BreakerLabel, HealthLabel, MetricsRecorder,
    MetricsSnapshot, NoopMetricsRecorder, OutcomeLabel, RejectionLabel, ReloadOutcomeLabel,
    StatusClassLabel, SubsystemLabel,
};
#[cfg(feature = "subscriber")]
pub use otel::try_init_local_subscriber;
pub use otel::{CollectorMode, ObservabilityProvider, OtelBoundaryConfig};
pub use telemetry::{
    BackpressurePolicy, BoundedTelemetryDispatcher, InMemoryTelemetryExporter, NoopTelemetrySink,
    TelemetryEvent, TelemetryExporter, TelemetryPipelineConfig, TelemetrySink,
};
