//! Prometheus-compatible bounded-cardinality text exposition (`WP-012` §11.2).
//!
//! Renders Taiz's existing finite-dimension [`MetricsSnapshot`] into standard
//! Prometheus exposition format without introducing unbounded labels or a second
//! metrics registry. Defaults to loopback bind (`127.0.0.1:9090`).

use std::fmt::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::metrics::MetricsSnapshot;

/// Configuration for exposing the Prometheus scrape endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrometheusExporterConfig {
    /// Whether Prometheus scraping is enabled.
    pub enabled: bool,
    /// Listen address (defaults strictly to loopback `127.0.0.1:9090` for security).
    pub listen_addr: SocketAddr,
    /// HTTP path serving Prometheus exposition text.
    pub endpoint_path: String,
}

impl Default for PrometheusExporterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            listen_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9090),
            endpoint_path: "/metrics".to_owned(),
        }
    }
}

/// Renders a bounded [`MetricsSnapshot`] into Prometheus text exposition format (`text/plain; version=0.0.4`).
#[must_use]
pub fn render_prometheus_text(snapshot: &MetricsSnapshot) -> String {
    let mut out = String::with_capacity(1024);

    let _ = writeln!(
        out,
        "# HELP taiz_requests_total Total downstream HTTP requests."
    );
    let _ = writeln!(out, "# TYPE taiz_requests_total counter");
    for ((outcome, status), count) in &snapshot.requests {
        let _ = writeln!(
            out,
            "taiz_requests_total{{outcome=\"{}\",status_class=\"{status:?}\"}} {count}",
            outcome.as_str()
        );
    }

    let _ = writeln!(
        out,
        "# HELP taiz_upstream_attempts_total Total upstream attempts."
    );
    let _ = writeln!(out, "# TYPE taiz_upstream_attempts_total counter");
    for ((outcome, status), count) in &snapshot.upstream_attempts {
        let _ = writeln!(
            out,
            "taiz_upstream_attempts_total{{outcome=\"{}\",status_class=\"{status:?}\"}} {count}",
            outcome.as_str()
        );
    }

    let _ = writeln!(
        out,
        "# HELP taiz_request_latency_count Total latency observations."
    );
    let _ = writeln!(out, "# TYPE taiz_request_latency_count counter");
    let _ = writeln!(
        out,
        "taiz_request_latency_count {}",
        snapshot.request_latency_count
    );

    let _ = writeln!(
        out,
        "# HELP taiz_request_latency_sum_seconds Sum of request durations in seconds."
    );
    let _ = writeln!(out, "# TYPE taiz_request_latency_sum_seconds counter");
    let sum_secs = snapshot.request_latency_sum_ns as f64 / 1_000_000_000.0;
    let _ = writeln!(out, "taiz_request_latency_sum_seconds {sum_secs:.9}");

    let _ = writeln!(
        out,
        "# HELP taiz_active_request_reservations Active LB request reservations."
    );
    let _ = writeln!(out, "# TYPE taiz_active_request_reservations gauge");
    let _ = writeln!(
        out,
        "taiz_active_request_reservations {}",
        snapshot.active_request_reservations
    );

    let _ = writeln!(
        out,
        "# HELP taiz_bulkhead_inflight Active bulkhead in-flight requests."
    );
    let _ = writeln!(out, "# TYPE taiz_bulkhead_inflight gauge");
    let _ = writeln!(out, "taiz_bulkhead_inflight {}", snapshot.bulkhead_inflight);

    let _ = writeln!(
        out,
        "# HELP taiz_retries_approved_total Total approved retry attempts."
    );
    let _ = writeln!(out, "# TYPE taiz_retries_approved_total counter");
    let _ = writeln!(
        out,
        "taiz_retries_approved_total {}",
        snapshot.retries_approved
    );

    let _ = writeln!(out, "# HELP taiz_failovers_total Total failover attempts.");
    let _ = writeln!(out, "# TYPE taiz_failovers_total counter");
    let _ = writeln!(
        out,
        "taiz_failovers_total{{result=\"succeeded\"}} {}",
        snapshot.failovers_succeeded
    );
    let _ = writeln!(
        out,
        "taiz_failovers_total{{result=\"failed\"}} {}",
        snapshot.failovers_failed
    );

    let _ = writeln!(
        out,
        "# HELP taiz_rejections_total Total resilience admission rejections."
    );
    let _ = writeln!(out, "# TYPE taiz_rejections_total counter");
    for (kind, count) in &snapshot.rejections {
        let _ = writeln!(out, "taiz_rejections_total{{kind=\"{kind:?}\"}} {count}");
    }

    let _ = writeln!(
        out,
        "# HELP taiz_outlier_events_total Outlier ejections and recoveries."
    );
    let _ = writeln!(out, "# TYPE taiz_outlier_events_total counter");
    let _ = writeln!(
        out,
        "taiz_outlier_events_total{{event=\"ejected\"}} {}",
        snapshot.outlier_ejections
    );
    let _ = writeln!(
        out,
        "taiz_outlier_events_total{{event=\"recovered\"}} {}",
        snapshot.outlier_recoveries
    );

    let _ = writeln!(
        out,
        "# HELP taiz_fallbacks_served_total Degraded fallback responses served."
    );
    let _ = writeln!(out, "# TYPE taiz_fallbacks_served_total counter");
    let _ = writeln!(
        out,
        "taiz_fallbacks_served_total {}",
        snapshot.fallbacks_served
    );

    let _ = writeln!(
        out,
        "# HELP taiz_runtime_reloads_total Runtime reload outcomes."
    );
    let _ = writeln!(out, "# TYPE taiz_runtime_reloads_total counter");
    for (outcome, count) in &snapshot.runtime_reloads {
        let _ = writeln!(
            out,
            "taiz_runtime_reloads_total{{outcome=\"{outcome:?}\"}} {count}"
        );
    }

    let _ = writeln!(
        out,
        "# HELP taiz_telemetry_dropped_events_total Dropped telemetry events."
    );
    let _ = writeln!(out, "# TYPE taiz_telemetry_dropped_events_total counter");
    let _ = writeln!(
        out,
        "taiz_telemetry_dropped_events_total {}",
        snapshot.telemetry_dropped_events
    );

    out
}
