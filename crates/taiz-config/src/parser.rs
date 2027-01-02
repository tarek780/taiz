//! Standards-compliant TOML parser backed by `toml_edit::ImDocument` (`WP-011` §4, §5).
//!
//! Rejects unknown fields explicitly, preserves dotted field paths on errors, and
//! never performs arbitrary code execution.

use std::sync::Arc;

use toml_edit::{ArrayOfTables, Document, Item, TableLike};

use crate::errors::ConfigError;
use crate::schema::{
    BackendConfig, CURRENT_SCHEMA_VERSION, ListenerConfig, ListenerProtocol, RouteConfig,
    TaizConfig, TlsSectionConfig, UpstreamGroupConfig,
};
use crate::secrets::SecretReference;

/// Parses a raw TOML document into a typed [`TaizConfig`] with strict unknown-field rejection.
pub fn parse_toml_config(source_name: &str, raw_toml: &str) -> Result<TaizConfig, ConfigError> {
    let doc: Document<&str> =
        Document::parse(raw_toml).map_err(|err| ConfigError::ParseFailed {
            source_name: Arc::from(source_name),
            field_path: Arc::from("<document>"),
            reason: Arc::from(err.message()),
        })?;

    let root = doc.as_table();
    ensure_known_keys(
        source_name,
        "",
        root,
        &[
            "schema_version",
            "runtime",
            "defaults",
            "listeners",
            "upstreams",
            "routes",
            "dns",
            "pool",
            "resilience",
            "observability",
            "cache",
        ],
    )?;

    let mut cfg = TaizConfig::default();
    if let Some(v) = get_opt_u64(source_name, "schema_version", root, "schema_version")? {
        cfg.schema_version = u32::try_from(v)
            .map_err(|_| parse_err(source_name, "schema_version", "u32 overflow"))?;
    } else {
        cfg.schema_version = CURRENT_SCHEMA_VERSION;
    }

    if let Some(tbl) = get_opt_table(source_name, "runtime", root, "runtime")? {
        ensure_known_keys(
            source_name,
            "runtime",
            tbl,
            &["service_name", "worker_threads", "shutdown_timeout_ms"],
        )?;
        if let Some(s) = get_opt_str(source_name, "runtime.service_name", tbl, "service_name")? {
            cfg.runtime.service_name = s;
        }
        if let Some(n) = get_opt_u64(source_name, "runtime.worker_threads", tbl, "worker_threads")?
        {
            cfg.runtime.worker_threads = usize::try_from(n)
                .map_err(|_| parse_err(source_name, "runtime.worker_threads", "usize overflow"))?;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "runtime.shutdown_timeout_ms",
            tbl,
            "shutdown_timeout_ms",
        )? {
            cfg.runtime.shutdown_timeout_ms = n;
        }
    }

    if let Some(tbl) = get_opt_table(source_name, "defaults", root, "defaults")? {
        ensure_known_keys(
            source_name,
            "defaults",
            tbl,
            &[
                "lb_algorithm",
                "connect_timeout_ms",
                "per_try_timeout_ms",
                "overall_deadline_ms",
            ],
        )?;
        if let Some(s) = get_opt_str(source_name, "defaults.lb_algorithm", tbl, "lb_algorithm")? {
            cfg.defaults.lb_algorithm = s;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "defaults.connect_timeout_ms",
            tbl,
            "connect_timeout_ms",
        )? {
            cfg.defaults.connect_timeout_ms = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "defaults.per_try_timeout_ms",
            tbl,
            "per_try_timeout_ms",
        )? {
            cfg.defaults.per_try_timeout_ms = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "defaults.overall_deadline_ms",
            tbl,
            "overall_deadline_ms",
        )? {
            cfg.defaults.overall_deadline_ms = n;
        }
    }

    if let Some(arr) = get_opt_array_of_tables(source_name, "listeners", root, "listeners")? {
        for (idx, tbl) in arr.iter().enumerate() {
            let prefix = format!("listeners[{idx}]");
            ensure_known_keys(
                source_name,
                &prefix,
                tbl,
                &["id", "bind_addr", "protocol", "tls", "http3_enable_0rtt"],
            )?;
            let id = get_req_str(source_name, &format!("{prefix}.id"), tbl, "id")?;
            let bind_addr = get_req_str(
                source_name,
                &format!("{prefix}.bind_addr"),
                tbl,
                "bind_addr",
            )?;
            let proto_raw =
                get_req_str(source_name, &format!("{prefix}.protocol"), tbl, "protocol")?;
            let protocol = match proto_raw.as_str() {
                "http1" => ListenerProtocol::Http1,
                "https" => ListenerProtocol::Https,
                "http3" => ListenerProtocol::Http3,
                other => {
                    return Err(parse_err(
                        source_name,
                        &format!("{prefix}.protocol"),
                        &format!(
                            "unsupported listener protocol '{other}' (expected http1|https|http3)"
                        ),
                    ));
                }
            };
            let tls = if let Some(tls_tbl) =
                get_opt_table(source_name, &format!("{prefix}.tls"), tbl, "tls")?
            {
                Some(parse_tls(source_name, &format!("{prefix}.tls"), tls_tbl)?)
            } else {
                None
            };
            let http3_enable_0rtt = get_opt_bool(
                source_name,
                &format!("{prefix}.http3_enable_0rtt"),
                tbl,
                "http3_enable_0rtt",
            )?
            .unwrap_or(false);
            cfg.listeners.push(ListenerConfig {
                id,
                bind_addr,
                protocol,
                tls,
                http3_enable_0rtt,
            });
        }
    }

    if let Some(arr) = get_opt_array_of_tables(source_name, "upstreams", root, "upstreams")? {
        for (idx, tbl) in arr.iter().enumerate() {
            let prefix = format!("upstreams[{idx}]");
            ensure_known_keys(
                source_name,
                &prefix,
                tbl,
                &[
                    "id",
                    "lb_algorithm",
                    "connect_timeout_ms",
                    "tls",
                    "backends",
                ],
            )?;
            let id = get_req_str(source_name, &format!("{prefix}.id"), tbl, "id")?;
            let lb_algorithm = get_opt_str(
                source_name,
                &format!("{prefix}.lb_algorithm"),
                tbl,
                "lb_algorithm",
            )?;
            let connect_timeout_ms = get_opt_u64(
                source_name,
                &format!("{prefix}.connect_timeout_ms"),
                tbl,
                "connect_timeout_ms",
            )?;
            let tls = if let Some(tls_tbl) =
                get_opt_table(source_name, &format!("{prefix}.tls"), tbl, "tls")?
            {
                Some(parse_tls(source_name, &format!("{prefix}.tls"), tls_tbl)?)
            } else {
                None
            };
            let mut backends = Vec::new();
            if let Some(b_arr) = get_opt_array_of_tables(
                source_name,
                &format!("{prefix}.backends"),
                tbl,
                "backends",
            )? {
                for (b_idx, b_tbl) in b_arr.iter().enumerate() {
                    let bp = format!("{prefix}.backends[{b_idx}]");
                    ensure_known_keys(
                        source_name,
                        &bp,
                        b_tbl,
                        &["id", "scheme", "host", "port", "weight"],
                    )?;
                    let b_id = get_req_str(source_name, &format!("{bp}.id"), b_tbl, "id")?;
                    let scheme =
                        get_opt_str(source_name, &format!("{bp}.scheme"), b_tbl, "scheme")?
                            .unwrap_or_else(|| "http".to_owned());
                    let host = get_req_str(source_name, &format!("{bp}.host"), b_tbl, "host")?;
                    let port_u64 = get_req_u64(source_name, &format!("{bp}.port"), b_tbl, "port")?;
                    let port = u16::try_from(port_u64).map_err(|_| {
                        parse_err(source_name, &format!("{bp}.port"), "u16 overflow")
                    })?;
                    let weight_u64 =
                        get_opt_u64(source_name, &format!("{bp}.weight"), b_tbl, "weight")?
                            .unwrap_or(1);
                    let weight = u32::try_from(weight_u64).map_err(|_| {
                        parse_err(source_name, &format!("{bp}.weight"), "u32 overflow")
                    })?;
                    backends.push(BackendConfig {
                        id: b_id,
                        scheme,
                        host,
                        port,
                        weight,
                    });
                }
            }
            cfg.upstreams.push(UpstreamGroupConfig {
                id,
                lb_algorithm,
                connect_timeout_ms,
                tls,
                backends,
            });
        }
    }

    if let Some(arr) = get_opt_array_of_tables(source_name, "routes", root, "routes")? {
        for (idx, tbl) in arr.iter().enumerate() {
            let prefix = format!("routes[{idx}]");
            ensure_known_keys(
                source_name,
                &prefix,
                tbl,
                &[
                    "id",
                    "host",
                    "path_prefix",
                    "methods",
                    "upstream_group",
                    "per_try_timeout_ms",
                    "overall_deadline_ms",
                ],
            )?;
            let id = get_req_str(source_name, &format!("{prefix}.id"), tbl, "id")?;
            let host = get_opt_str(source_name, &format!("{prefix}.host"), tbl, "host")?;
            let path_prefix = get_opt_str(
                source_name,
                &format!("{prefix}.path_prefix"),
                tbl,
                "path_prefix",
            )?
            .unwrap_or_else(|| "/".to_owned());
            let methods =
                get_opt_str_array(source_name, &format!("{prefix}.methods"), tbl, "methods")?
                    .unwrap_or_default();
            let upstream_group = get_req_str(
                source_name,
                &format!("{prefix}.upstream_group"),
                tbl,
                "upstream_group",
            )?;
            let per_try_timeout_ms = get_opt_u64(
                source_name,
                &format!("{prefix}.per_try_timeout_ms"),
                tbl,
                "per_try_timeout_ms",
            )?;
            let overall_deadline_ms = get_opt_u64(
                source_name,
                &format!("{prefix}.overall_deadline_ms"),
                tbl,
                "overall_deadline_ms",
            )?;
            cfg.routes.push(RouteConfig {
                id,
                host,
                path_prefix,
                methods,
                upstream_group,
                per_try_timeout_ms,
                overall_deadline_ms,
            });
        }
    }

    if let Some(tbl) = get_opt_table(source_name, "dns", root, "dns")? {
        ensure_known_keys(
            source_name,
            "dns",
            tbl,
            &[
                "lookup_timeout_ms",
                "min_positive_ttl_secs",
                "max_positive_ttl_secs",
                "negative_ttl_secs",
                "max_cache_entries",
            ],
        )?;
        if let Some(n) = get_opt_u64(
            source_name,
            "dns.lookup_timeout_ms",
            tbl,
            "lookup_timeout_ms",
        )? {
            cfg.dns.lookup_timeout_ms = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "dns.min_positive_ttl_secs",
            tbl,
            "min_positive_ttl_secs",
        )? {
            cfg.dns.min_positive_ttl_secs = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "dns.max_positive_ttl_secs",
            tbl,
            "max_positive_ttl_secs",
        )? {
            cfg.dns.max_positive_ttl_secs = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "dns.negative_ttl_secs",
            tbl,
            "negative_ttl_secs",
        )? {
            cfg.dns.negative_ttl_secs = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "dns.max_cache_entries",
            tbl,
            "max_cache_entries",
        )? {
            cfg.dns.max_cache_entries = usize::try_from(n)
                .map_err(|_| parse_err(source_name, "dns.max_cache_entries", "usize overflow"))?;
        }
    }

    if let Some(tbl) = get_opt_table(source_name, "pool", root, "pool")? {
        ensure_known_keys(
            source_name,
            "pool",
            tbl,
            &[
                "enabled",
                "idle_timeout_ms",
                "max_idle_per_backend",
                "max_h2_streams",
            ],
        )?;
        if let Some(b) = get_opt_bool(source_name, "pool.enabled", tbl, "enabled")? {
            cfg.pool.enabled = b;
        }
        if let Some(n) = get_opt_u64(source_name, "pool.idle_timeout_ms", tbl, "idle_timeout_ms")? {
            cfg.pool.idle_timeout_ms = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "pool.max_idle_per_backend",
            tbl,
            "max_idle_per_backend",
        )? {
            cfg.pool.max_idle_per_backend = usize::try_from(n).map_err(|_| {
                parse_err(source_name, "pool.max_idle_per_backend", "usize overflow")
            })?;
        }
        if let Some(n) = get_opt_u64(source_name, "pool.max_h2_streams", tbl, "max_h2_streams")? {
            cfg.pool.max_h2_streams = usize::try_from(n)
                .map_err(|_| parse_err(source_name, "pool.max_h2_streams", "usize overflow"))?;
        }
    }

    if let Some(tbl) = get_opt_table(source_name, "resilience", root, "resilience")? {
        ensure_known_keys(
            source_name,
            "resilience",
            tbl,
            &[
                "health_interval_ms",
                "health_timeout_ms",
                "breaker_failure_threshold",
                "breaker_open_duration_ms",
                "bulkhead_max_inflight",
                "load_shedding_enabled",
                "best_effort_shed_percent",
                "normal_shed_percent",
                "high_shed_percent",
            ],
        )?;
        if let Some(n) = get_opt_u64(
            source_name,
            "resilience.health_interval_ms",
            tbl,
            "health_interval_ms",
        )? {
            cfg.resilience.health_interval_ms = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "resilience.health_timeout_ms",
            tbl,
            "health_timeout_ms",
        )? {
            cfg.resilience.health_timeout_ms = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "resilience.breaker_failure_threshold",
            tbl,
            "breaker_failure_threshold",
        )? {
            cfg.resilience.breaker_failure_threshold = u32::try_from(n).map_err(|_| {
                parse_err(
                    source_name,
                    "resilience.breaker_failure_threshold",
                    "u32 overflow",
                )
            })?;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "resilience.breaker_open_duration_ms",
            tbl,
            "breaker_open_duration_ms",
        )? {
            cfg.resilience.breaker_open_duration_ms = n;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "resilience.bulkhead_max_inflight",
            tbl,
            "bulkhead_max_inflight",
        )? {
            cfg.resilience.bulkhead_max_inflight = usize::try_from(n).map_err(|_| {
                parse_err(
                    source_name,
                    "resilience.bulkhead_max_inflight",
                    "usize overflow",
                )
            })?;
        }
        if let Some(b) = get_opt_bool(
            source_name,
            "resilience.load_shedding_enabled",
            tbl,
            "load_shedding_enabled",
        )? {
            cfg.resilience.load_shedding_enabled = b;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "resilience.best_effort_shed_percent",
            tbl,
            "best_effort_shed_percent",
        )? {
            cfg.resilience.best_effort_shed_percent = u8::try_from(n).map_err(|_| {
                parse_err(
                    source_name,
                    "resilience.best_effort_shed_percent",
                    "u8 overflow",
                )
            })?;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "resilience.normal_shed_percent",
            tbl,
            "normal_shed_percent",
        )? {
            cfg.resilience.normal_shed_percent = u8::try_from(n).map_err(|_| {
                parse_err(source_name, "resilience.normal_shed_percent", "u8 overflow")
            })?;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "resilience.high_shed_percent",
            tbl,
            "high_shed_percent",
        )? {
            cfg.resilience.high_shed_percent = u8::try_from(n).map_err(|_| {
                parse_err(source_name, "resilience.high_shed_percent", "u8 overflow")
            })?;
        }
    }

    if let Some(tbl) = get_opt_table(source_name, "observability", root, "observability")? {
        ensure_known_keys(
            source_name,
            "observability",
            tbl,
            &["log_level", "telemetry_queue_capacity", "otlp_endpoint"],
        )?;
        if let Some(s) = get_opt_str(source_name, "observability.log_level", tbl, "log_level")? {
            cfg.observability.log_level = s;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "observability.telemetry_queue_capacity",
            tbl,
            "telemetry_queue_capacity",
        )? {
            cfg.observability.telemetry_queue_capacity = usize::try_from(n).map_err(|_| {
                parse_err(
                    source_name,
                    "observability.telemetry_queue_capacity",
                    "usize overflow",
                )
            })?;
        }
        cfg.observability.otlp_endpoint = get_opt_str(
            source_name,
            "observability.otlp_endpoint",
            tbl,
            "otlp_endpoint",
        )?;
    }

    if let Some(tbl) = get_opt_table(source_name, "cache", root, "cache")? {
        ensure_known_keys(
            source_name,
            "cache",
            tbl,
            &[
                "enabled",
                "namespace",
                "provider",
                "eviction_policy",
                "max_entries",
                "max_bytes",
                "max_object_bytes",
                "default_ttl_secs",
                "max_ttl_secs",
                "allow_stale_while_revalidate",
                "allow_stale_if_error",
                "single_flight_max_waiters",
                "single_flight_max_keys",
                "excluded_path_prefixes",
                "l3_disk_path",
                "l3_max_bytes",
            ],
        )?;
        if let Some(b) = get_opt_bool(source_name, "cache.enabled", tbl, "enabled")? {
            cfg.cache.enabled = b;
        }
        if let Some(s) = get_opt_str(source_name, "cache.namespace", tbl, "namespace")? {
            cfg.cache.namespace = s;
        }
        if let Some(s) = get_opt_str(source_name, "cache.provider", tbl, "provider")? {
            cfg.cache.provider = s;
        }
        if let Some(s) = get_opt_str(source_name, "cache.eviction_policy", tbl, "eviction_policy")?
        {
            cfg.cache.eviction_policy = s;
        }
        if let Some(n) = get_opt_u64(source_name, "cache.max_entries", tbl, "max_entries")? {
            cfg.cache.max_entries = usize::try_from(n)
                .map_err(|_| parse_err(source_name, "cache.max_entries", "usize overflow"))?;
        }
        if let Some(n) = get_opt_u64(source_name, "cache.max_bytes", tbl, "max_bytes")? {
            cfg.cache.max_bytes = usize::try_from(n)
                .map_err(|_| parse_err(source_name, "cache.max_bytes", "usize overflow"))?;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "cache.max_object_bytes",
            tbl,
            "max_object_bytes",
        )? {
            cfg.cache.max_object_bytes = usize::try_from(n)
                .map_err(|_| parse_err(source_name, "cache.max_object_bytes", "usize overflow"))?;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "cache.default_ttl_secs",
            tbl,
            "default_ttl_secs",
        )? {
            cfg.cache.default_ttl_secs = n;
        }
        if let Some(n) = get_opt_u64(source_name, "cache.max_ttl_secs", tbl, "max_ttl_secs")? {
            cfg.cache.max_ttl_secs = n;
        }
        if let Some(b) = get_opt_bool(
            source_name,
            "cache.allow_stale_while_revalidate",
            tbl,
            "allow_stale_while_revalidate",
        )? {
            cfg.cache.allow_stale_while_revalidate = b;
        }
        if let Some(b) = get_opt_bool(
            source_name,
            "cache.allow_stale_if_error",
            tbl,
            "allow_stale_if_error",
        )? {
            cfg.cache.allow_stale_if_error = b;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "cache.single_flight_max_waiters",
            tbl,
            "single_flight_max_waiters",
        )? {
            cfg.cache.single_flight_max_waiters = usize::try_from(n).map_err(|_| {
                parse_err(
                    source_name,
                    "cache.single_flight_max_waiters",
                    "usize overflow",
                )
            })?;
        }
        if let Some(n) = get_opt_u64(
            source_name,
            "cache.single_flight_max_keys",
            tbl,
            "single_flight_max_keys",
        )? {
            cfg.cache.single_flight_max_keys = usize::try_from(n).map_err(|_| {
                parse_err(
                    source_name,
                    "cache.single_flight_max_keys",
                    "usize overflow",
                )
            })?;
        }
        if let Some(item) = tbl.get("excluded_path_prefixes") {
            let arr = item.as_array().ok_or_else(|| {
                parse_err(
                    source_name,
                    "cache.excluded_path_prefixes",
                    "expected array of strings",
                )
            })?;
            let mut prefixes = Vec::with_capacity(arr.len());
            for elem in arr.iter() {
                let s = elem.as_str().ok_or_else(|| {
                    parse_err(
                        source_name,
                        "cache.excluded_path_prefixes",
                        "expected string element",
                    )
                })?;
                prefixes.push(s.to_owned());
            }
            cfg.cache.excluded_path_prefixes = prefixes;
        }
        cfg.cache.l3_disk_path =
            get_opt_str(source_name, "cache.l3_disk_path", tbl, "l3_disk_path")?;
        if let Some(n) = get_opt_u64(source_name, "cache.l3_max_bytes", tbl, "l3_max_bytes")? {
            cfg.cache.l3_max_bytes = usize::try_from(n)
                .map_err(|_| parse_err(source_name, "cache.l3_max_bytes", "usize overflow"))?;
        }
    }

    Ok(cfg)
}

fn parse_tls(
    source_name: &str,
    prefix: &str,
    tbl: &dyn TableLike,
) -> Result<TlsSectionConfig, ConfigError> {
    ensure_known_keys(
        source_name,
        prefix,
        tbl,
        &[
            "enabled",
            "min_version",
            "verify_cert",
            "verify_hostname",
            "require_client_cert",
            "cert_env",
            "cert_file",
            "key_env",
            "key_file",
            "ca_env",
            "ca_file",
        ],
    )?;
    let mut tls = TlsSectionConfig::default();
    if let Some(b) = get_opt_bool(source_name, &format!("{prefix}.enabled"), tbl, "enabled")? {
        tls.enabled = b;
    }
    if let Some(s) = get_opt_str(
        source_name,
        &format!("{prefix}.min_version"),
        tbl,
        "min_version",
    )? {
        tls.min_version = s;
    }
    if let Some(b) = get_opt_bool(
        source_name,
        &format!("{prefix}.verify_cert"),
        tbl,
        "verify_cert",
    )? {
        tls.verify_cert = b;
    }
    if let Some(b) = get_opt_bool(
        source_name,
        &format!("{prefix}.verify_hostname"),
        tbl,
        "verify_hostname",
    )? {
        tls.verify_hostname = b;
    }
    if let Some(b) = get_opt_bool(
        source_name,
        &format!("{prefix}.require_client_cert"),
        tbl,
        "require_client_cert",
    )? {
        tls.require_client_cert = b;
    }
    tls.cert_ref = parse_secret_pair(source_name, prefix, tbl, "cert_env", "cert_file")?;
    tls.key_ref = parse_secret_pair(source_name, prefix, tbl, "key_env", "key_file")?;
    tls.ca_ref = parse_secret_pair(source_name, prefix, tbl, "ca_env", "ca_file")?;
    Ok(tls)
}

fn parse_secret_pair(
    source_name: &str,
    prefix: &str,
    tbl: &dyn TableLike,
    env_key: &str,
    file_key: &str,
) -> Result<Option<SecretReference>, ConfigError> {
    let env_val = get_opt_str(source_name, &format!("{prefix}.{env_key}"), tbl, env_key)?;
    let file_val = get_opt_str(source_name, &format!("{prefix}.{file_key}"), tbl, file_key)?;
    match (env_val, file_val) {
        (Some(_), Some(_)) => Err(parse_err(
            source_name,
            prefix,
            &format!("specify either '{env_key}' or '{file_key}', not both"),
        )),
        (Some(name), None) => Ok(Some(SecretReference::Env { name })),
        (None, Some(path)) => Ok(Some(SecretReference::File { path })),
        (None, None) => Ok(None),
    }
}

fn ensure_known_keys(
    source_name: &str,
    prefix: &str,
    tbl: &dyn TableLike,
    allowed: &[&str],
) -> Result<(), ConfigError> {
    for (k, _) in tbl.iter() {
        if !allowed.contains(&k) {
            let path = if prefix.is_empty() {
                k.to_owned()
            } else {
                format!("{prefix}.{k}")
            };
            return Err(parse_err(source_name, &path, "unknown configuration field"));
        }
    }
    Ok(())
}

fn parse_err(source_name: &str, field_path: &str, reason: &str) -> ConfigError {
    ConfigError::ParseFailed {
        source_name: Arc::from(source_name),
        field_path: Arc::from(field_path),
        reason: Arc::from(reason),
    }
}

fn get_opt_table<'a>(
    source_name: &str,
    path: &str,
    tbl: &'a dyn TableLike,
    key: &str,
) -> Result<Option<&'a dyn TableLike>, ConfigError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(item) => item
            .as_table_like()
            .ok_or_else(|| parse_err(source_name, path, "expected TOML table"))
            .map(Some),
    }
}

fn get_opt_array_of_tables<'a>(
    source_name: &str,
    path: &str,
    tbl: &'a dyn TableLike,
    key: &str,
) -> Result<Option<&'a ArrayOfTables>, ConfigError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(Item::ArrayOfTables(arr)) => Ok(Some(arr)),
        Some(_) => Err(parse_err(
            source_name,
            path,
            "expected array of TOML tables",
        )),
    }
}

fn get_opt_str(
    source_name: &str,
    path: &str,
    tbl: &dyn TableLike,
    key: &str,
) -> Result<Option<String>, ConfigError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(item) => item
            .as_str()
            .ok_or_else(|| parse_err(source_name, path, "expected string"))
            .map(|s| Some(s.to_owned())),
    }
}

fn get_req_str(
    source_name: &str,
    path: &str,
    tbl: &dyn TableLike,
    key: &str,
) -> Result<String, ConfigError> {
    get_opt_str(source_name, path, tbl, key)?
        .ok_or_else(|| parse_err(source_name, path, "missing required string field"))
}

fn get_opt_u64(
    source_name: &str,
    path: &str,
    tbl: &dyn TableLike,
    key: &str,
) -> Result<Option<u64>, ConfigError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(item) => {
            let v = item
                .as_integer()
                .ok_or_else(|| parse_err(source_name, path, "expected integer"))?;
            if v < 0 {
                return Err(parse_err(
                    source_name,
                    path,
                    "expected non-negative integer",
                ));
            }
            Ok(Some(v.cast_unsigned()))
        }
    }
}

fn get_req_u64(
    source_name: &str,
    path: &str,
    tbl: &dyn TableLike,
    key: &str,
) -> Result<u64, ConfigError> {
    get_opt_u64(source_name, path, tbl, key)?
        .ok_or_else(|| parse_err(source_name, path, "missing required integer field"))
}

fn get_opt_bool(
    source_name: &str,
    path: &str,
    tbl: &dyn TableLike,
    key: &str,
) -> Result<Option<bool>, ConfigError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(item) => item
            .as_bool()
            .ok_or_else(|| parse_err(source_name, path, "expected boolean"))
            .map(Some),
    }
}

fn get_opt_str_array(
    source_name: &str,
    path: &str,
    tbl: &dyn TableLike,
    key: &str,
) -> Result<Option<Vec<String>>, ConfigError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(item) => {
            let arr = item
                .as_array()
                .ok_or_else(|| parse_err(source_name, path, "expected array of strings"))?;
            let mut out = Vec::with_capacity(arr.len());
            for elem in arr.iter() {
                let s = elem
                    .as_str()
                    .ok_or_else(|| parse_err(source_name, path, "expected string element"))?;
                out.push(s.to_owned());
            }
            Ok(Some(out))
        }
    }
}
