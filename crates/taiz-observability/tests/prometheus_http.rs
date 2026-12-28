//! Real TCP HTTP/1.1 scrape tests for `PrometheusHttpServer` (`WP-012`).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use taiz_observability::{
    AtomicMetricsRegistry, MetricsRecorder, OutcomeLabel, PrometheusExporterConfig,
    PrometheusHttpServer, ReloadOutcomeLabel, StatusClassLabel,
};

fn http_get(
    addr: std::net::SocketAddr,
    request: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(request.as_bytes())?;
    let mut buf = String::new();
    stream.read_to_string(&mut buf)?;
    Ok(buf)
}

#[test]
fn prometheus_http_server_serves_metrics_404_405_and_shuts_down()
-> Result<(), Box<dyn std::error::Error>> {
    let metrics = Arc::new(AtomicMetricsRegistry::new());
    metrics.record_request(
        OutcomeLabel::Success,
        StatusClassLabel::Success2xx,
        Duration::from_millis(7),
    );
    metrics.record_runtime_reload(ReloadOutcomeLabel::Published);

    let cfg = PrometheusExporterConfig {
        enabled: true,
        listen_addr: "127.0.0.1:0".parse()?,
        endpoint_path: "/metrics".to_owned(),
    };
    let server = PrometheusHttpServer::start(cfg, metrics)?;
    let addr = server.local_addr();

    let ok = http_get(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )?;
    assert!(ok.starts_with("HTTP/1.1 200 OK"), "unexpected: {ok}");
    assert!(ok.contains("Content-Type: text/plain; version=0.0.4; charset=utf-8"));
    assert!(ok.contains("taiz_requests_total{outcome=\"success\",status_class=\"Success2xx\"} 1"));
    assert!(ok.contains("taiz_runtime_reloads_total{outcome=\"Published\"} 1"));

    let not_found = http_get(
        addr,
        "GET /other HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )?;
    assert!(not_found.starts_with("HTTP/1.1 404 Not Found"));

    let method_not_allowed = http_get(
        addr,
        "POST /metrics HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )?;
    assert!(method_not_allowed.starts_with("HTTP/1.1 405 Method Not Allowed"));

    server.shutdown();
    Ok(())
}
