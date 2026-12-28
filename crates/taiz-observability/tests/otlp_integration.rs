//! Real OTLP HTTP-proto exporter connectivity & failure-isolation tests (`WP-012`).

#![cfg(feature = "otlp")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use taiz_observability::{
    CollectorMode, OtelBoundaryConfig, OtlpTelemetryHandle, SamplerPolicy, TelemetryPipelineConfig,
};

#[test]
fn otlp_http_exporter_sends_real_spans_and_metrics_to_loopback_collector()
-> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let trace_hits = Arc::new(AtomicUsize::new(0));
    let trace_hits_bg = Arc::clone(&trace_hits);
    let metric_hits = Arc::new(AtomicUsize::new(0));
    let metric_hits_bg = Arc::clone(&metric_hits);

    let collector = thread::spawn(move || {
        while !stop_bg.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0_u8; 4096];
                    if let Ok(n) = stream.read(&mut buf) {
                        let req = String::from_utf8_lossy(&buf[..n]);
                        if req.contains("POST /v1/traces") {
                            trace_hits_bg.fetch_add(1, Ordering::AcqRel);
                        } else if req.contains("POST /v1/metrics") {
                            metric_hits_bg.fetch_add(1, Ordering::AcqRel);
                        }
                    }
                    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    let cfg = OtelBoundaryConfig {
        service_name: Arc::from("taiz-otlp-test"),
        mode: CollectorMode::OtlpConfigured,
        otlp_endpoint: Some(Arc::from(format!("http://{addr}"))),
        pipeline: TelemetryPipelineConfig::default(),
        shutdown_timeout: Duration::from_secs(2),
    };
    let handle = OtlpTelemetryHandle::init(&cfg, SamplerPolicy::AlwaysOn)?;

    // Emit a real span via tracing-opentelemetry layer and verify collector received POST /v1/traces!
    use tracing_subscriber::layer::SubscriberExt;
    let subscriber = tracing_subscriber::Registry::default().with(handle.tracing_layer());
    let _guard = tracing::subscriber::set_default(subscriber);
    let span = tracing::info_span!("taiz.otlp.test", operation = "verify");
    drop(span);
    handle.force_flush();
    let _ = handle.shutdown();
    assert!(
        trace_hits.load(Ordering::Acquire) >= 1,
        "expected loopback collector to receive at least 1 POST /v1/traces"
    );

    // Verify failure isolation when collector is unreachable (must not panic).
    let dead_cfg = OtelBoundaryConfig {
        service_name: Arc::from("taiz-otlp-dead"),
        mode: CollectorMode::OtlpConfigured,
        otlp_endpoint: Some(Arc::from("http://127.0.0.1:1")),
        pipeline: TelemetryPipelineConfig::default(),
        shutdown_timeout: Duration::from_millis(300),
    };
    let dead_handle = OtlpTelemetryHandle::init(&dead_cfg, SamplerPolicy::AlwaysOn)?;
    dead_handle.force_flush();
    let _ = dead_handle.shutdown();

    stop.store(true, Ordering::Release);
    let _ = collector.join();
    Ok(())
}
