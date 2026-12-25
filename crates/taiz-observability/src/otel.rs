//! OpenTelemetry integration boundary & composition-root bootstrap contracts (`WP-009-O`).
//!
//! Keeps `opentelemetry_sdk` and `opentelemetry-otlp` out of domain, routing, LB,
//! and resilience crates while allowing WP-012 composition roots to attach OTLP
//! trace and metric providers cleanly without altering business logic.

use std::sync::Arc;
use std::time::Duration;

use crate::error::ObservabilityError;
use crate::metrics::MetricsRecorder;
use crate::telemetry::{TelemetryPipelineConfig, TelemetrySink};

/// Operational mode for external collector export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollectorMode {
    /// Local tracing + in-memory/noop metrics only; zero network collector required.
    #[default]
    LocalOnly,
    /// Configured for OTLP export (wired at composition root in WP-012).
    OtlpConfigured,
}

/// Composition-root OpenTelemetry boundary configuration (`WP-009-O` §6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtelBoundaryConfig {
    /// Service name exported to trace/metric resources.
    pub service_name: Arc<str>,
    /// Collector operational mode.
    pub mode: CollectorMode,
    /// Optional OTLP gRPC/HTTP collector endpoint when `mode == OtlpConfigured`.
    pub otlp_endpoint: Option<Arc<str>>,
    /// Bounded queue/batch configuration for non-blocking event delivery.
    pub pipeline: TelemetryPipelineConfig,
    /// Bounded graceful shutdown flush deadline.
    pub shutdown_timeout: Duration,
}

impl OtelBoundaryConfig {
    /// Validates boundary configuration invariants.
    pub fn validate(&self) -> Result<(), ObservabilityError> {
        if self.service_name.trim().is_empty() {
            return Err(ObservabilityError::InvalidConfiguration {
                reason: Arc::from("observability service_name must not be empty"),
            });
        }
        if self.mode == CollectorMode::OtlpConfigured {
            match self.otlp_endpoint.as_deref() {
                Some(ep) if !ep.trim().is_empty() => {}
                _ => {
                    return Err(ObservabilityError::InvalidConfiguration {
                        reason: Arc::from(
                            "otlp_endpoint must be set when CollectorMode::OtlpConfigured is enabled",
                        ),
                    });
                }
            }
        }
        if self.shutdown_timeout.is_zero() {
            return Err(ObservabilityError::InvalidConfiguration {
                reason: Arc::from("observability shutdown_timeout must be non-zero"),
            });
        }
        Ok(())
    }
}

impl Default for OtelBoundaryConfig {
    fn default() -> Self {
        Self {
            service_name: Arc::from("taiz"),
            mode: CollectorMode::LocalOnly,
            otlp_endpoint: None,
            pipeline: TelemetryPipelineConfig::default(),
            shutdown_timeout: Duration::from_secs(2),
        }
    }
}

/// Composition-root provider interface supplying trace/metric sinks without leaking SDK types.
pub trait ObservabilityProvider: Send + Sync {
    /// Returns the bounded metrics recorder.
    fn metrics(&self) -> &Arc<dyn MetricsRecorder>;

    /// Returns the failure-isolated async telemetry event sink.
    fn telemetry_sink(&self) -> &Arc<dyn TelemetrySink>;

    /// Flushes and shuts down exporter pipelines within bounded time.
    fn shutdown(&self, timeout: Duration) -> Result<bool, ObservabilityError>;
}

/// Initializes a structured `tracing-subscriber` formatter layer for local composition roots.
///
/// Library crates (`taiz-domain`, `taiz-lb`, `taiz-resilience`) must NOT invoke this;
/// only binary/application entrypoints (`taiz::main`) or integration harnesses call it.
#[cfg(feature = "subscriber")]
pub fn try_init_local_subscriber(default_filter: &str) -> Result<(), ObservabilityError> {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::prelude::*;

    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(default_filter))
        .map_err(|err| ObservabilityError::InvalidConfiguration {
            reason: Arc::from(format!("invalid tracing filter directive: {err}")),
        })?;

    tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(std::io::stderr),
        )
        .try_init()
        .map_err(|err| ObservabilityError::SubscriberInitFailed {
            reason: Arc::from(err.to_string()),
        })
}
