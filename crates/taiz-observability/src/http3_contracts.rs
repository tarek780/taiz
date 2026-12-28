//! HTTP/3 & QUIC observability contracts aligned with `taiz-network::http3` (`WP-012` §8).
//!
//! Uses bounded finite enums for QUIC, HTTP/3 stream, and TLS 1.3 telemetry events.

use std::time::Duration;

/// Bounded QUIC transport event classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuicEventKind {
    /// Inbound/outbound QUIC connection attempt.
    ConnectionAttempt,
    /// QUIC handshake succeeded.
    HandshakeSucceeded,
    /// QUIC handshake failed.
    HandshakeFailed,
    /// QUIC connection terminated.
    ConnectionTerminated,
    /// QUIC connection migrated across client IP/port.
    ConnectionMigrated,
    /// QUIC transport error observed.
    TransportError,
    /// UDP receive/send socket failure.
    UdpIoError,
}

/// Bounded HTTP/3 application-layer event classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Http3EventKind {
    /// HTTP/3 request received.
    Request,
    /// Stream creation failed.
    StreamCreateFailed,
    /// Stream reset by peer or locally.
    StreamReset,
    /// QPACK header compression/decompression error.
    QpackError,
    /// HTTP/3 protocol framing error.
    ProtocolError,
    /// Request cancelled by client.
    Cancelled,
    /// Stream flow-control backpressure engaged.
    Backpressure,
}

/// Trait implemented by observability sinks consuming HTTP/3 & QUIC telemetry.
pub trait Http3TelemetrySink: Send + Sync {
    /// Records a bounded QUIC transport event and optional connection duration.
    fn record_quic_event(&self, kind: QuicEventKind, duration: Option<Duration>);

    /// Records a bounded HTTP/3 application-layer event and optional request/stream duration.
    fn record_http3_event(&self, kind: Http3EventKind, duration: Option<Duration>);

    /// Updates active HTTP/3 stream gauge (`+1` open, `-1` close).
    fn add_active_http3_streams(&self, delta: i64);
}
