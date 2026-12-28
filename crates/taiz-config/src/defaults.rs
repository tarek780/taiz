//! Explicit default constructors for every `TaizConfig` section (`WP-011` §4).

use crate::schema::{
    CURRENT_SCHEMA_VERSION, DefaultsConfig, DnsSectionConfig, ObservabilitySectionConfig,
    PoolSectionConfig, ResilienceSectionConfig, RuntimeSectionConfig, TaizConfig, TlsSectionConfig,
};

impl Default for RuntimeSectionConfig {
    fn default() -> Self {
        Self {
            service_name: "taiz".to_owned(),
            worker_threads: 1,
            shutdown_timeout_ms: 5_000,
        }
    }
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            lb_algorithm: "round-robin".to_owned(),
            connect_timeout_ms: 2_000,
            per_try_timeout_ms: 10_000,
            overall_deadline_ms: 30_000,
        }
    }
}

impl Default for TlsSectionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_version: "tls1.2".to_owned(),
            verify_cert: true,
            verify_hostname: true,
            require_client_cert: false,
            cert_ref: None,
            key_ref: None,
            ca_ref: None,
        }
    }
}

impl Default for DnsSectionConfig {
    fn default() -> Self {
        Self {
            lookup_timeout_ms: 3_000,
            min_positive_ttl_secs: 5,
            max_positive_ttl_secs: 300,
            negative_ttl_secs: 15,
            max_cache_entries: 4_096,
        }
    }
}

impl Default for PoolSectionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_timeout_ms: 60_000,
            max_idle_per_backend: 32,
            max_h2_streams: 100,
        }
    }
}

impl Default for ResilienceSectionConfig {
    fn default() -> Self {
        Self {
            health_interval_ms: 5_000,
            health_timeout_ms: 1_000,
            breaker_failure_threshold: 5,
            breaker_open_duration_ms: 10_000,
            bulkhead_max_inflight: 1_024,
            load_shedding_enabled: false,
            best_effort_shed_percent: 70,
            normal_shed_percent: 85,
            high_shed_percent: 95,
        }
    }
}

impl Default for ObservabilitySectionConfig {
    fn default() -> Self {
        Self {
            log_level: "info".to_owned(),
            telemetry_queue_capacity: 1_024,
            otlp_endpoint: None,
        }
    }
}

impl Default for TaizConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            runtime: RuntimeSectionConfig::default(),
            defaults: DefaultsConfig::default(),
            listeners: Vec::new(),
            upstreams: Vec::new(),
            routes: Vec::new(),
            dns: DnsSectionConfig::default(),
            pool: PoolSectionConfig::default(),
            resilience: ResilienceSectionConfig::default(),
            observability: ObservabilitySectionConfig::default(),
        }
    }
}
