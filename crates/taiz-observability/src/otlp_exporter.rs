//! Real OpenTelemetry / OTLP HTTP-proto exporter integration (`WP-012` §11.1).
//!
//! Strictly restricted to application composition roots (`feature = "otlp"`).
//! Library crates (`taiz-domain`, `taiz-lb`, `taiz-resilience`, `taiz-network`, `taiz-config`)
//! MUST NOT initialize this provider or depend on `opentelemetry-otlp`.
//!
//! Uses `opentelemetry = 0.27.1`, `opentelemetry_sdk = 0.27.1`,
//! `opentelemetry-otlp = 0.27.0`, and `tracing-opentelemetry = 0.27.0`.

use std::sync::Arc;
use std::time::Duration;

use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::{MetricExporter, Protocol, SpanExporter, WithExportConfig};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::metrics::SdkMeterProvider;
use opentelemetry_sdk::trace::{Sampler, TracerProvider};

use crate::error::ObservabilityError;
use crate::otel::{CollectorMode, OtelBoundaryConfig};
use crate::sampling::SamplerPolicy;

/// Live OpenTelemetry OTLP exporter handle owning trace and metric SDK providers.
///
/// Must be shut down gracefully via [`Self::shutdown`] to flush bounded batches within
/// the configured timeout. Exporter failures never panic or break the Data Plane.
pub struct OtlpTelemetryHandle {
    tracer_provider: TracerProvider,
    meter_provider: SdkMeterProvider,
    endpoint: Arc<str>,
}

impl std::fmt::Debug for OtlpTelemetryHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtlpTelemetryHandle")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl OtlpTelemetryHandle {
    /// Initializes real OTLP HTTP-proto trace and metric providers targeting `cfg.otlp_endpoint`.
    pub fn init(
        cfg: &OtelBoundaryConfig,
        sampler: SamplerPolicy,
    ) -> Result<Self, ObservabilityError> {
        cfg.validate()?;
        if cfg.mode != CollectorMode::OtlpConfigured {
            return Err(ObservabilityError::InvalidConfiguration {
                reason: Arc::from(
                    "OtlpTelemetryHandle::init requires CollectorMode::OtlpConfigured",
                ),
            });
        }
        let endpoint =
            cfg.otlp_endpoint
                .clone()
                .ok_or_else(|| ObservabilityError::InvalidConfiguration {
                    reason: Arc::from("otlp_endpoint must be provided for OTLP export"),
                })?;

        let resource = Resource::new(vec![opentelemetry::KeyValue::new(
            "service.name",
            cfg.service_name.to_string(),
        )]);

        let trace_endpoint = format!("{}/v1/traces", endpoint.trim_end_matches('/'));
        let span_exporter = SpanExporter::builder()
            .with_http()
            .with_protocol(Protocol::HttpBinary)
            .with_endpoint(trace_endpoint)
            .with_timeout(cfg.shutdown_timeout.max(Duration::from_millis(200)))
            .build()
            .map_err(|err| ObservabilityError::ExporterFailed {
                operation: "otlp_span_exporter_build",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;

        let sdk_sampler = match sampler {
            SamplerPolicy::AlwaysOn => Sampler::AlwaysOn,
            SamplerPolicy::AlwaysOff => Sampler::AlwaysOff,
            SamplerPolicy::ProbabilityPermille(p) => {
                Sampler::TraceIdRatioBased(f64::from(p.min(1000)) / 1000.0)
            }
            SamplerPolicy::ParentBased { root_permille } => Sampler::ParentBased(Box::new(
                Sampler::TraceIdRatioBased(f64::from(root_permille.min(1000)) / 1000.0),
            )),
        };

        let tracer_provider = TracerProvider::builder()
            .with_sampler(sdk_sampler)
            .with_resource(resource.clone())
            .with_simple_exporter(span_exporter)
            .build();

        let metric_endpoint = format!("{}/v1/metrics", endpoint.trim_end_matches('/'));
        let metric_exporter = MetricExporter::builder()
            .with_http()
            .with_protocol(Protocol::HttpBinary)
            .with_endpoint(metric_endpoint)
            .with_timeout(cfg.shutdown_timeout.max(Duration::from_millis(200)))
            .build()
            .map_err(|err| ObservabilityError::ExporterFailed {
                operation: "otlp_metric_exporter_build",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;

        let reader =
            opentelemetry_sdk::metrics::PeriodicReaderWithOwnThread::builder(metric_exporter)
                .with_interval(Duration::from_secs(60))
                .build();

        let meter_provider = SdkMeterProvider::builder()
            .with_resource(resource)
            .with_reader(reader)
            .build();

        Ok(Self {
            tracer_provider,
            meter_provider,
            endpoint,
        })
    }

    /// Creates a `tracing-opentelemetry` layer bound to this provider's tracer.
    #[must_use]
    pub fn tracing_layer<S>(
        &self,
    ) -> tracing_opentelemetry::OpenTelemetryLayer<S, opentelemetry_sdk::trace::Tracer>
    where
        S: tracing::Subscriber + for<'span> tracing_subscriber::registry::LookupSpan<'span>,
    {
        let tracer = self.tracer_provider.tracer("taiz");
        tracing_opentelemetry::layer().with_tracer(tracer)
    }

    /// Forces a non-fatal flush of pending spans and metrics.
    pub fn force_flush(&self) {
        let _ = self.tracer_provider.force_flush();
        let _ = self.meter_provider.force_flush();
    }

    /// Gracefully shuts down both trace and metric providers.
    pub fn shutdown(self) -> Result<(), ObservabilityError> {
        let trace_res = self.tracer_provider.shutdown();
        let metric_res = self.meter_provider.shutdown();
        if let Err(err) = trace_res {
            return Err(ObservabilityError::ExporterFailed {
                operation: "otlp_trace_shutdown",
                reason: Arc::from(err.to_string()),
                source: None,
            });
        }
        if let Err(err) = metric_res {
            return Err(ObservabilityError::ExporterFailed {
                operation: "otlp_metric_shutdown",
                reason: Arc::from(err.to_string()),
                source: None,
            });
        }
        Ok(())
    }
}
