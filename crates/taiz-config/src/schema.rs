//! Strongly-typed, versioned configuration schema (`WP-011` §4).
//!
//! Mirrors existing Taiz capabilities only (WP-002 through WP-010). Does NOT invent
//! speculative fields for unimplemented subsystems.

use serde::{Deserialize, Serialize};

use crate::secrets::SecretReference;

/// Current canonical configuration schema version.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;
/// Minimum supported schema version (migrated deterministically if `< CURRENT_SCHEMA_VERSION`).
pub const MIN_SUPPORTED_SCHEMA_VERSION: u32 = 1;

/// Top-level normalized Taiz configuration document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaizConfig {
    /// Explicit schema version (`1` current).
    pub schema_version: u32,
    /// Process runtime settings.
    pub runtime: RuntimeSectionConfig,
    /// Shared inheritable defaults applied across routes/upstreams when omitted.
    pub defaults: DefaultsConfig,
    /// Inbound listener definitions.
    pub listeners: Vec<ListenerConfig>,
    /// Upstream backend groups.
    pub upstreams: Vec<UpstreamGroupConfig>,
    /// Route matching rules.
    pub routes: Vec<RouteConfig>,
    /// DNS policy configuration.
    pub dns: DnsSectionConfig,
    /// Connection pool policy configuration.
    pub pool: PoolSectionConfig,
    /// Health & resilience baseline settings.
    pub resilience: ResilienceSectionConfig,
    /// Observability settings.
    pub observability: ObservabilitySectionConfig,
    /// Optional HTTP cache settings (`WP-014`, `WP-015`). Disabled by default.
    #[serde(default)]
    pub cache: CacheSectionConfig,
}

/// Runtime-level settings (worker topology changes require restart).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeSectionConfig {
    /// Logical service name exported to observability.
    pub service_name: String,
    /// Worker thread count (restart-required when changed).
    pub worker_threads: usize,
    /// Graceful shutdown/drain timeout in milliseconds.
    pub shutdown_timeout_ms: u64,
}

/// Inheritable default policies applied when routes/upstreams omit explicit values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultsConfig {
    /// Default load-balancing algorithm (`"round-robin"`, `"weighted-round-robin"`, `"random"`).
    pub lb_algorithm: String,
    /// Default upstream connect timeout in milliseconds.
    pub connect_timeout_ms: u64,
    /// Default per-attempt timeout in milliseconds.
    pub per_try_timeout_ms: u64,
    /// Default overall request deadline in milliseconds.
    pub overall_deadline_ms: u64,
}

/// Inbound listener protocol kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerProtocol {
    /// HTTP/1.1 listener over TCP.
    Http1,
    /// HTTPS listener (HTTP/1.1 or HTTP/2 over TLS).
    Https,
    /// HTTP/3 listener over QUIC/UDP (requires TLS 1.3).
    Http3,
}

/// TLS & mTLS configuration for a listener or upstream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TlsSectionConfig {
    /// Whether TLS is enabled.
    pub enabled: bool,
    /// Minimum TLS version (`"tls1.2"` or `"tls1.3"`).
    pub min_version: String,
    /// Verify peer certificate chain (secure default: `true`).
    pub verify_cert: bool,
    /// Verify peer hostname (secure default: `true`).
    pub verify_hostname: bool,
    /// Require client certificate verification (mTLS).
    pub require_client_cert: bool,
    /// Optional certificate chain secret reference.
    pub cert_ref: Option<SecretReference>,
    /// Optional private key secret reference (never serialized verbatim).
    pub key_ref: Option<SecretReference>,
    /// Optional client/custom CA trust bundle secret reference.
    pub ca_ref: Option<SecretReference>,
}

/// Inbound listener configuration (address/protocol changes require rebind/restart).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerConfig {
    /// Unique listener identifier.
    pub id: String,
    /// Bind address (`"127.0.0.1:8080"`, `"[::1]:8443"`).
    pub bind_addr: String,
    /// Inbound protocol.
    pub protocol: ListenerProtocol,
    /// Optional TLS configuration (required for `Https` and `Http3`).
    pub tls: Option<TlsSectionConfig>,
    /// Enable 0-RTT early data on HTTP/3 (default `false`; risky replay semantics).
    pub http3_enable_0rtt: bool,
}

/// Single upstream backend entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendConfig {
    /// Unique backend identifier within its group.
    pub id: String,
    /// Endpoint scheme (`"http"` or `"https"`).
    pub scheme: String,
    /// Normalized host (IPv4, IPv6, or DNS name).
    pub host: String,
    /// Destination port (`1..=65535`).
    pub port: u16,
    /// Optional weight for `weighted-round-robin` (`>= 1`).
    pub weight: u32,
}

/// Logical upstream backend group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpstreamGroupConfig {
    /// Unique upstream group identifier.
    pub id: String,
    /// Optional per-group load-balancing algorithm (inherits `defaults.lb_algorithm`).
    pub lb_algorithm: Option<String>,
    /// Optional per-group connect timeout override (inherits `defaults.connect_timeout_ms`).
    pub connect_timeout_ms: Option<u64>,
    /// Optional upstream TLS policy.
    pub tls: Option<TlsSectionConfig>,
    /// Non-empty list of backend members.
    pub backends: Vec<BackendConfig>,
}

/// Route matching rule targeting an [`UpstreamGroupConfig`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteConfig {
    /// Unique route identifier.
    pub id: String,
    /// Optional exact host match.
    pub host: Option<String>,
    /// Path prefix (must start with `'/'`).
    pub path_prefix: String,
    /// Optional allowed HTTP methods (empty = any method).
    pub methods: Vec<String>,
    /// Target upstream group identifier.
    pub upstream_group: String,
    /// Optional per-route per-try timeout override (inherits `defaults.per_try_timeout_ms`).
    pub per_try_timeout_ms: Option<u64>,
    /// Optional per-route overall deadline override (inherits `defaults.overall_deadline_ms`).
    pub overall_deadline_ms: Option<u64>,
}

/// DNS cache & resolution policy settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsSectionConfig {
    /// Lookup timeout in milliseconds.
    pub lookup_timeout_ms: u64,
    /// Minimum positive TTL in seconds.
    pub min_positive_ttl_secs: u64,
    /// Maximum positive TTL in seconds.
    pub max_positive_ttl_secs: u64,
    /// Negative cache TTL in seconds (`0` disables).
    pub negative_ttl_secs: u64,
    /// Maximum cached entries.
    pub max_cache_entries: usize,
}

/// Upstream connection pool policy settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolSectionConfig {
    /// Enable connection reuse.
    pub enabled: bool,
    /// Idle timeout in milliseconds.
    pub idle_timeout_ms: u64,
    /// Max idle connections per backend identity.
    pub max_idle_per_backend: usize,
    /// Max concurrent HTTP/2 streams per connection.
    pub max_h2_streams: usize,
}

/// Health, circuit breaker, bulkhead, and load shedding policy configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResilienceSectionConfig {
    /// Active health check interval in milliseconds.
    pub health_interval_ms: u64,
    /// Active health probe timeout in milliseconds.
    pub health_timeout_ms: u64,
    /// Consecutive failures to trip circuit breaker open.
    pub breaker_failure_threshold: u32,
    /// Circuit breaker open cooldown duration in milliseconds.
    pub breaker_open_duration_ms: u64,
    /// Static bulkhead request concurrency limit per scope.
    pub bulkhead_max_inflight: usize,
    /// Enables priority/deadline load shedding.
    pub load_shedding_enabled: bool,
    /// Soft utilization percentage threshold for shedding `BestEffort` traffic.
    pub best_effort_shed_percent: u8,
    /// Utilization percentage threshold for shedding `Normal` traffic.
    pub normal_shed_percent: u8,
    /// Utilization percentage threshold for shedding `High` traffic.
    pub high_shed_percent: u8,
}

/// Observability foundation settings (`WP-009-O`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservabilitySectionConfig {
    /// Default tracing log level (`"error"`, `"warn"`, `"info"`, `"debug"`, `"trace"`).
    pub log_level: String,
    /// Bounded telemetry queue capacity.
    pub telemetry_queue_capacity: usize,
    /// Optional OTLP endpoint (empty/`None` runs local-only without collector).
    pub otlp_endpoint: Option<String>,
}

/// HTTP cache configuration (`WP-014`, `WP-015`). Disabled by default for zero overhead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheSectionConfig {
    /// Enables caching in the HTTP proxy pipeline (default `false`).
    pub enabled: bool,
    /// Logical namespace isolating tenants or config versions.
    pub namespace: String,
    /// Cache provider selection (`"memory_l1"` or `"tiered_l1_l3"`).
    pub provider: String,
    /// Eviction algorithm (`"lru"`).
    pub eviction_policy: String,
    /// Maximum number of L1 entries.
    pub max_entries: usize,
    /// Maximum total L1 bytes (metadata + body).
    pub max_bytes: usize,
    /// Maximum single cached object body size (bytes).
    pub max_object_bytes: usize,
    /// Default TTL in seconds when upstream omits freshness headers (`0` = require header/validator).
    pub default_ttl_secs: u64,
    /// Hard ceiling clamping upstream TTL values (seconds).
    pub max_ttl_secs: u64,
    /// Allow `stale-while-revalidate` (RFC 5861).
    pub allow_stale_while_revalidate: bool,
    /// Allow `stale-if-error` (RFC 5861).
    pub allow_stale_if_error: bool,
    /// Maximum concurrent waiters per key in single-flight coalescing.
    pub single_flight_max_waiters: usize,
    /// Maximum concurrent in-flight leader keys in single-flight coalescing.
    pub single_flight_max_keys: usize,
    /// Optional path prefix list excluded from caching.
    pub excluded_path_prefixes: Vec<String>,
    /// Optional L3 disk cache directory (used when `provider = "tiered_l1_l3"`).
    pub l3_disk_path: Option<String>,
    /// Optional L3 disk cache byte quota.
    pub l3_max_bytes: usize,
}
