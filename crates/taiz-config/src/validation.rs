//! Structural, semantic, and cross-component configuration validation (`WP-011` §6).
//!
//! Collects multiple independent errors and warnings into a single [`ValidationReport`]
//! rather than stopping at the first error.

use std::collections::BTreeSet;
use std::net::SocketAddr;

use taiz_domain::{BackendId, Host, HttpMethod, PathPrefix, Port, RouteId, UpstreamGroupId};

use crate::diagnostics::{ConfigDiagnostic, ValidationReport};
use crate::schema::{ListenerProtocol, TaizConfig, TlsSectionConfig};

const SUPPORTED_LB_ALGORITHMS: &[&str] = &[
    "round-robin",
    "weighted-round-robin",
    "random",
    "least-requests",
    "power-of-two-choices",
    "consistent-hash",
    "peak-ewma",
];

/// Runs structural, semantic, and cross-component validation across `cfg`.
pub fn validate_config(cfg: &TaizConfig, report: &mut ValidationReport) {
    // 1. Structural: runtime & defaults.
    if cfg.runtime.service_name.is_empty() {
        report.push(ConfigDiagnostic::error(
            "runtime.service_name",
            "CONFIG_EMPTY_SERVICE_NAME",
            "runtime.service_name must not be empty",
        ));
    }
    if cfg.runtime.worker_threads == 0 {
        report.push(ConfigDiagnostic::error(
            "runtime.worker_threads",
            "CONFIG_ZERO_WORKERS",
            "runtime.worker_threads must be >= 1",
        ));
    }
    if cfg.runtime.shutdown_timeout_ms == 0 {
        report.push(ConfigDiagnostic::error(
            "runtime.shutdown_timeout_ms",
            "CONFIG_ZERO_TIMEOUT",
            "runtime.shutdown_timeout_ms must be > 0",
        ));
    }
    if !SUPPORTED_LB_ALGORITHMS.contains(&cfg.defaults.lb_algorithm.as_str()) {
        report.push(ConfigDiagnostic::error(
            "defaults.lb_algorithm",
            "CONFIG_INVALID_LB_ALGORITHM",
            format!("unsupported lb_algorithm '{}'", cfg.defaults.lb_algorithm),
        ));
    }
    if cfg.defaults.per_try_timeout_ms > cfg.defaults.overall_deadline_ms {
        report.push(
            ConfigDiagnostic::error(
                "defaults.per_try_timeout_ms",
                "CONFIG_TIMEOUT_ORDER",
                "per_try_timeout_ms must not exceed overall_deadline_ms",
            )
            .with_related("defaults.overall_deadline_ms"),
        );
    }

    // 2. Structural & cross-component: listeners.
    let mut seen_listeners = BTreeSet::new();
    for (idx, listener) in cfg.listeners.iter().enumerate() {
        let p = format!("listeners[{idx}]");
        if listener.id.is_empty() {
            report.push(ConfigDiagnostic::error(
                format!("{p}.id"),
                "CONFIG_EMPTY_ID",
                "listener id must not be empty",
            ));
        } else if !seen_listeners.insert(listener.id.as_str()) {
            report.push(ConfigDiagnostic::error(
                format!("{p}.id"),
                "CONFIG_DUPLICATE_ID",
                format!("duplicate listener id '{}'", listener.id),
            ));
        }
        if listener.bind_addr.parse::<SocketAddr>().is_err() {
            report.push(ConfigDiagnostic::error(
                format!("{p}.bind_addr"),
                "CONFIG_INVALID_BIND_ADDR",
                format!("invalid socket address '{}'", listener.bind_addr),
            ));
        }
        match listener.protocol {
            ListenerProtocol::Https => {
                if !listener.tls.as_ref().is_some_and(|t| t.enabled) {
                    report.push(
                        ConfigDiagnostic::error(
                            format!("{p}.tls"),
                            "CONFIG_HTTPS_REQUIRES_TLS",
                            "https listener requires enabled TLS configuration",
                        )
                        .with_related(format!("{p}.protocol")),
                    );
                }
            }
            ListenerProtocol::Http3 => match listener.tls.as_ref() {
                Some(tls) if tls.enabled && tls.min_version == "tls1.3" => {}
                _ => report.push(
                    ConfigDiagnostic::error(
                        format!("{p}.tls.min_version"),
                        "CONFIG_HTTP3_REQUIRES_TLS13",
                        "http3 listener requires enabled TLS with min_version = \"tls1.3\"",
                    )
                    .with_related(format!("{p}.protocol")),
                ),
            },
            ListenerProtocol::Http1 => {}
        }
        if let Some(tls) = &listener.tls {
            validate_tls(tls, &format!("{p}.tls"), report);
        }
    }

    // 3. Structural & semantic: upstream groups & backends.
    let mut seen_groups = BTreeSet::new();
    for (g_idx, group) in cfg.upstreams.iter().enumerate() {
        let gp = format!("upstreams[{g_idx}]");
        if UpstreamGroupId::new(group.id.clone()).is_err() {
            report.push(ConfigDiagnostic::error(
                format!("{gp}.id"),
                "CONFIG_INVALID_GROUP_ID",
                format!("invalid upstream group id '{}'", group.id),
            ));
        } else if !seen_groups.insert(group.id.as_str()) {
            report.push(ConfigDiagnostic::error(
                format!("{gp}.id"),
                "CONFIG_DUPLICATE_ID",
                format!("duplicate upstream group id '{}'", group.id),
            ));
        }
        if let Some(algo) = &group.lb_algorithm
            && !SUPPORTED_LB_ALGORITHMS.contains(&algo.as_str())
        {
            report.push(ConfigDiagnostic::error(
                format!("{gp}.lb_algorithm"),
                "CONFIG_INVALID_LB_ALGORITHM",
                format!("unsupported lb_algorithm '{algo}'"),
            ));
        }
        if group.backends.is_empty() {
            report.push(ConfigDiagnostic::error(
                format!("{gp}.backends"),
                "CONFIG_EMPTY_BACKENDS",
                format!(
                    "upstream group '{}' must declare at least one backend",
                    group.id
                ),
            ));
        }
        let mut seen_backends = BTreeSet::new();
        for (b_idx, backend) in group.backends.iter().enumerate() {
            let bp = format!("{gp}.backends[{b_idx}]");
            if BackendId::new(backend.id.clone()).is_err() {
                report.push(ConfigDiagnostic::error(
                    format!("{bp}.id"),
                    "CONFIG_INVALID_BACKEND_ID",
                    format!("invalid backend id '{}'", backend.id),
                ));
            } else if !seen_backends.insert(backend.id.as_str()) {
                report.push(ConfigDiagnostic::error(
                    format!("{bp}.id"),
                    "CONFIG_DUPLICATE_ID",
                    format!("duplicate backend id '{}'", backend.id),
                ));
            }
            if !matches!(backend.scheme.as_str(), "http" | "https") {
                report.push(ConfigDiagnostic::error(
                    format!("{bp}.scheme"),
                    "CONFIG_INVALID_SCHEME",
                    format!("unsupported backend scheme '{}'", backend.scheme),
                ));
            }
            if Host::parse(&backend.host).is_err() {
                report.push(ConfigDiagnostic::error(
                    format!("{bp}.host"),
                    "CONFIG_INVALID_HOST",
                    format!("invalid backend host '{}'", backend.host),
                ));
            }
            if Port::new(backend.port).is_err() {
                report.push(ConfigDiagnostic::error(
                    format!("{bp}.port"),
                    "CONFIG_INVALID_PORT",
                    "backend port must be in 1..=65535",
                ));
            }
            if backend.weight == 0 {
                report.push(ConfigDiagnostic::error(
                    format!("{bp}.weight"),
                    "CONFIG_INVALID_WEIGHT",
                    "backend weight must be >= 1",
                ));
            }
            if backend.scheme == "https" && group.tls.as_ref().is_some_and(|t| !t.verify_cert) {
                report.push(ConfigDiagnostic::warning(
                    format!("{gp}.tls.verify_cert"),
                    "CONFIG_WARN_TLS_VERIFY_DISABLED",
                    "upstream TLS certificate verification is disabled",
                ));
            }
        }
        if let Some(tls) = &group.tls {
            validate_tls(tls, &format!("{gp}.tls"), report);
        }
    }

    // 4. Semantic & cross-component: routes referencing valid upstream groups.
    let mut seen_routes = BTreeSet::new();
    for (r_idx, route) in cfg.routes.iter().enumerate() {
        let rp = format!("routes[{r_idx}]");
        if RouteId::new(route.id.clone()).is_err() {
            report.push(ConfigDiagnostic::error(
                format!("{rp}.id"),
                "CONFIG_INVALID_ROUTE_ID",
                format!("invalid route id '{}'", route.id),
            ));
        } else if !seen_routes.insert(route.id.as_str()) {
            report.push(ConfigDiagnostic::error(
                format!("{rp}.id"),
                "CONFIG_DUPLICATE_ID",
                format!("duplicate route id '{}'", route.id),
            ));
        }
        if let Some(h) = &route.host
            && Host::parse(h).is_err()
        {
            report.push(ConfigDiagnostic::error(
                format!("{rp}.host"),
                "CONFIG_INVALID_HOST",
                format!("invalid route host '{h}'"),
            ));
        }
        if PathPrefix::new(&route.path_prefix).is_err() {
            report.push(ConfigDiagnostic::error(
                format!("{rp}.path_prefix"),
                "CONFIG_INVALID_PATH_PREFIX",
                format!("invalid path_prefix '{}'", route.path_prefix),
            ));
        }
        for m in &route.methods {
            if HttpMethod::new(m).is_err() {
                report.push(ConfigDiagnostic::error(
                    format!("{rp}.methods"),
                    "CONFIG_INVALID_METHOD",
                    format!("invalid HTTP method '{m}'"),
                ));
            }
        }
        if !seen_groups.contains(route.upstream_group.as_str()) {
            report.push(
                ConfigDiagnostic::error(
                    format!("{rp}.upstream_group"),
                    "CONFIG_MISSING_UPSTREAM_REF",
                    format!(
                        "route '{}' references missing upstream group '{}'",
                        route.id, route.upstream_group
                    ),
                )
                .with_related("upstreams"),
            );
        }
        if let (Some(per_try), Some(overall)) =
            (route.per_try_timeout_ms, route.overall_deadline_ms)
            && per_try > overall
        {
            report.push(
                ConfigDiagnostic::error(
                    format!("{rp}.per_try_timeout_ms"),
                    "CONFIG_TIMEOUT_ORDER",
                    "route per_try_timeout_ms must not exceed overall_deadline_ms",
                )
                .with_related(format!("{rp}.overall_deadline_ms")),
            );
        }
    }

    // 5. DNS, pool, resilience bounds.
    if cfg.dns.lookup_timeout_ms == 0 || cfg.dns.max_cache_entries == 0 {
        report.push(ConfigDiagnostic::error(
            "dns",
            "CONFIG_INVALID_DNS",
            "dns lookup_timeout_ms and max_cache_entries must be > 0",
        ));
    }
    if cfg.dns.min_positive_ttl_secs > cfg.dns.max_positive_ttl_secs {
        report.push(
            ConfigDiagnostic::error(
                "dns.min_positive_ttl_secs",
                "CONFIG_TTL_ORDER",
                "dns min_positive_ttl_secs must not exceed max_positive_ttl_secs",
            )
            .with_related("dns.max_positive_ttl_secs"),
        );
    }
    if cfg.pool.enabled && cfg.pool.idle_timeout_ms == 0 {
        report.push(ConfigDiagnostic::error(
            "pool.idle_timeout_ms",
            "CONFIG_ZERO_TIMEOUT",
            "pool.idle_timeout_ms must be > 0 when pooling is enabled",
        ));
    }
    if cfg.resilience.health_timeout_ms > cfg.resilience.health_interval_ms {
        report.push(
            ConfigDiagnostic::error(
                "resilience.health_timeout_ms",
                "CONFIG_TIMEOUT_ORDER",
                "resilience health_timeout_ms must not exceed health_interval_ms",
            )
            .with_related("resilience.health_interval_ms"),
        );
    }
    if cfg.resilience.best_effort_shed_percent > cfg.resilience.normal_shed_percent
        || cfg.resilience.normal_shed_percent > cfg.resilience.high_shed_percent
        || cfg.resilience.high_shed_percent > 100
    {
        report.push(ConfigDiagnostic::error(
            "resilience",
            "CONFIG_INVALID_SHED_THRESHOLDS",
            "load shedding percentages must satisfy best_effort <= normal <= high <= 100",
        ));
    }
    if cfg.observability.telemetry_queue_capacity == 0 {
        report.push(ConfigDiagnostic::error(
            "observability.telemetry_queue_capacity",
            "CONFIG_INVALID_QUEUE_SIZE",
            "observability.telemetry_queue_capacity must be >= 1",
        ));
    }

    // 6. Cache validation (`WP-014`, `WP-015`).
    if !matches!(
        cfg.cache.provider.as_str(),
        "memory_l1" | "tiered_l1_l3" | "redis_l2" | "http_external"
    ) {
        report.push(ConfigDiagnostic::error(
            "cache.provider",
            "CONFIG_INVALID_CACHE_PROVIDER",
            format!("unsupported cache provider '{}'", cfg.cache.provider),
        ));
    }
    if !matches!(
        cfg.cache.eviction_policy.as_str(),
        "lru" | "fifo" | "lfu" | "clock"
    ) {
        report.push(ConfigDiagnostic::error(
            "cache.eviction_policy",
            "CONFIG_INVALID_CACHE_EVICTION",
            format!(
                "unsupported cache eviction_policy '{}'",
                cfg.cache.eviction_policy
            ),
        ));
    }
    if cfg.cache.namespace.is_empty() {
        report.push(ConfigDiagnostic::error(
            "cache.namespace",
            "CONFIG_INVALID_CACHE_NAMESPACE",
            "cache.namespace must not be empty",
        ));
    }
    if cfg.cache.max_object_bytes > cfg.cache.max_bytes {
        report.push(
            ConfigDiagnostic::error(
                "cache.max_object_bytes",
                "CONFIG_CACHE_SIZE_ORDER",
                "cache.max_object_bytes must not exceed cache.max_bytes",
            )
            .with_related("cache.max_bytes"),
        );
    }
    if cfg.cache.default_ttl_secs > cfg.cache.max_ttl_secs {
        report.push(
            ConfigDiagnostic::error(
                "cache.default_ttl_secs",
                "CONFIG_TTL_ORDER",
                "cache.default_ttl_secs must not exceed cache.max_ttl_secs",
            )
            .with_related("cache.max_ttl_secs"),
        );
    }
    if cfg.cache.enabled && (cfg.cache.max_entries == 0 || cfg.cache.max_bytes == 0) {
        report.push(ConfigDiagnostic::error(
            "cache",
            "CONFIG_INVALID_CACHE_BOUNDS",
            "cache.max_entries and cache.max_bytes must be > 0 when cache is enabled",
        ));
    }
    if cfg.cache.provider == "tiered_l1_l3" && cfg.cache.l3_disk_path.is_none() {
        report.push(
            ConfigDiagnostic::error(
                "cache.l3_disk_path",
                "CONFIG_CACHE_MISSING_DISK_PATH",
                "cache.l3_disk_path is required when cache.provider = \"tiered_l1_l3\"",
            )
            .with_related("cache.provider"),
        );
    }
}

fn validate_tls(tls: &TlsSectionConfig, prefix: &str, report: &mut ValidationReport) {
    if !matches!(tls.min_version.as_str(), "tls1.2" | "tls1.3") {
        report.push(ConfigDiagnostic::error(
            format!("{prefix}.min_version"),
            "CONFIG_INVALID_TLS_VERSION",
            format!("unsupported TLS version '{}'", tls.min_version),
        ));
    }
    if !tls.verify_cert && tls.verify_hostname {
        report.push(
            ConfigDiagnostic::error(
                format!("{prefix}.verify_hostname"),
                "CONFIG_TLS_VERIFY_CONFLICT",
                "verify_hostname cannot be true while verify_cert is false",
            )
            .with_related(format!("{prefix}.verify_cert")),
        );
    }
    if tls.require_client_cert && tls.ca_ref.is_none() {
        report.push(
            ConfigDiagnostic::error(
                format!("{prefix}.ca_ref"),
                "CONFIG_MTLS_MISSING_CA",
                "mTLS requires a client CA bundle reference (ca_env or ca_file)",
            )
            .with_related(format!("{prefix}.require_client_cert")),
        );
    }
}
