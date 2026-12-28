//! Comprehensive tests for `taiz-config` (`WP-011`).

use std::fs;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use taiz_config::{
    ChangeKind, ConfigErrorCode, ConfigFileWatcher, ConfigManager, ConfigMetrics,
    DefaultSecretResolver, FileWatcherConfig, RedactedSecretValue, ReloadClass, ReloadStatus,
    SecretReference, SecretResolver, TomlFileSource, TomlStringSource, diff_configs,
    normalize_and_resolve_inheritance, parse_toml_config, validate_config,
};
use taiz_domain::RuntimeGeneration;

const BASE_TOML: &str = r#"
schema_version = 1

[runtime]
service_name = "taiz-test"
worker_threads = 2
shutdown_timeout_ms = 3000

[defaults]
lb_algorithm = "Weighted-Round-Robin"
connect_timeout_ms = 1500
per_try_timeout_ms = 5000
overall_deadline_ms = 15000

[[listeners]]
id = "http-1"
bind_addr = "127.0.0.1:8080"
protocol = "http1"

[[upstreams]]
id = "api"

[[upstreams.backends]]
id = "b-2"
scheme = "http"
host = "127.0.0.1"
port = 9002

[[upstreams.backends]]
id = "b-1"
scheme = "http"
host = "127.0.0.1"
port = 9001

[[routes]]
id = "r-api"
host = "EXAMPLE.TEST"
path_prefix = "/api"
methods = ["post", "get", "GET"]
upstream_group = "api"
"#;

#[test]
fn parses_example_toml_and_resolves_inheritance_and_normalization()
-> Result<(), Box<dyn std::error::Error>> {
    let example_path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/taiz.example.toml"
    ))
    .canonicalize()?;
    let example = TomlFileSource::new(example_path);
    let mgr = ConfigManager::bootstrap(
        &example,
        NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN),
        Arc::new(ConfigMetrics::new()),
    )?;
    assert_eq!(mgr.active_generation(), RuntimeGeneration::new(1));
    assert_eq!(mgr.active().domain_snapshot.routes().len(), 1);

    let parsed = parse_toml_config("base", BASE_TOML)?;
    let norm = normalize_and_resolve_inheritance(parsed);
    assert_eq!(norm.defaults.lb_algorithm, "weighted-round-robin");
    assert_eq!(
        norm.upstreams[0].lb_algorithm.as_deref(),
        Some("weighted-round-robin")
    );
    assert_eq!(norm.upstreams[0].connect_timeout_ms, Some(1500));
    assert_eq!(norm.upstreams[0].backends[0].id, "b-1");
    assert_eq!(norm.routes[0].host.as_deref(), Some("example.test"));
    assert_eq!(norm.routes[0].methods, vec!["GET", "POST"]);
    assert_eq!(norm.routes[0].per_try_timeout_ms, Some(5000));
    Ok(())
}

#[test]
fn rejects_invalid_toml_unknown_fields_and_unsupported_version() {
    assert_eq!(
        parse_toml_config("bad", "[[broken").unwrap_err().code(),
        ConfigErrorCode::ParseFailed
    );
    assert_eq!(
        parse_toml_config("unknown", "bogus_field = 42")
            .unwrap_err()
            .code(),
        ConfigErrorCode::ParseFailed
    );
    let src = TomlStringSource::new("v99", "schema_version = 99\n");
    assert_eq!(
        ConfigManager::bootstrap(
            &src,
            NonZeroUsize::new(2).unwrap_or(NonZeroUsize::MIN),
            Arc::new(ConfigMetrics::new()),
        )
        .unwrap_err()
        .code(),
        ConfigErrorCode::UnsupportedVersion
    );
}

#[test]
fn collects_multiple_structural_semantic_and_cross_component_errors()
-> Result<(), Box<dyn std::error::Error>> {
    let invalid_toml = r#"
schema_version = 1

[runtime]
worker_threads = 0

[[listeners]]
id = "h3"
bind_addr = "not-an-addr"
protocol = "http3"

[listeners.tls]
enabled = true
min_version = "tls1.2"
require_client_cert = true

[[routes]]
id = "r-missing"
path_prefix = "/x"
upstream_group = "does-not-exist"
"#;
    let parsed = normalize_and_resolve_inheritance(parse_toml_config("invalid", invalid_toml)?);
    let mut report = taiz_config::ValidationReport::new();
    validate_config(&parsed, &mut report);
    assert!(!report.is_valid());
    let codes: Vec<&str> = report.diagnostics().iter().map(|d| d.code).collect();
    assert!(codes.contains(&"CONFIG_ZERO_WORKERS"));
    assert!(codes.contains(&"CONFIG_INVALID_BIND_ADDR"));
    assert!(codes.contains(&"CONFIG_HTTP3_REQUIRES_TLS13"));
    assert!(codes.contains(&"CONFIG_MTLS_MISSING_CA"));
    assert!(codes.contains(&"CONFIG_MISSING_UPSTREAM_REF"));
    Ok(())
}

#[test]
fn atomic_reload_lkg_optimistic_concurrency_diff_and_rollback()
-> Result<(), Box<dyn std::error::Error>> {
    let metrics = Arc::new(ConfigMetrics::new());
    let mgr = ConfigManager::bootstrap(
        &TomlStringSource::new("base", BASE_TOML),
        NonZeroUsize::new(2).unwrap_or(NonZeroUsize::MIN),
        metrics.clone(),
    )?;

    // Invalid reload preserves LKG generation 1.
    let err = mgr
        .reload_from_source(&TomlStringSource::new("bad", "unknown = true"), None, false)
        .unwrap_err();
    assert_eq!(err.code(), ConfigErrorCode::ParseFailed);
    assert_eq!(mgr.active_generation(), RuntimeGeneration::new(1));

    // Unchanged reload returns Unchanged without bumping generation.
    let same = mgr.reload_from_source(&TomlStringSource::new("same", BASE_TOML), None, false)?;
    assert_eq!(same.status, ReloadStatus::Unchanged);
    assert_eq!(mgr.active_generation(), RuntimeGeneration::new(1));

    // Hot-reloadable route change publishes generation 2.
    let v2_toml = BASE_TOML.replace("/api", "/v2/api");
    let r2 = mgr.reload_from_source(
        &TomlStringSource::new("v2", v2_toml.clone()),
        Some(RuntimeGeneration::new(1)),
        false,
    )?;
    assert_eq!(r2.status, ReloadStatus::Published);
    assert_eq!(r2.active_generation, RuntimeGeneration::new(2));
    assert_eq!(r2.diff.required_reload_class(), ReloadClass::HotReload);
    assert_eq!(r2.diff.changes[0].kind, ChangeKind::Modified);

    // Expected-generation mismatch returns GenerationConflict.
    let conflict = mgr
        .reload_from_source(
            &TomlStringSource::new("v3", v2_toml.clone()),
            Some(RuntimeGeneration::new(1)),
            false,
        )
        .unwrap_err();
    assert_eq!(conflict.code(), ConfigErrorCode::GenerationConflict);

    // Restart-required change (worker_threads) preserves active gen 2 when disallowed.
    let restart_toml = v2_toml.replace("worker_threads = 2", "worker_threads = 4");
    let r_restart =
        mgr.reload_from_source(&TomlStringSource::new("restart", restart_toml), None, false)?;
    assert_eq!(r_restart.status, ReloadStatus::RestartRequired);
    assert_eq!(mgr.active_generation(), RuntimeGeneration::new(2));
    assert_eq!(
        r_restart.diff.required_reload_class(),
        ReloadClass::RestartRequired
    );

    // Rollback to gen 1 publishes a NEW monotonic generation 3 with gen 1's config.
    let rb = mgr.rollback_to(RuntimeGeneration::new(1), Some(RuntimeGeneration::new(2)))?;
    assert_eq!(rb.status, ReloadStatus::Published);
    assert_eq!(rb.active_generation, RuntimeGeneration::new(3));
    assert_eq!(mgr.active().config.routes[0].path_prefix, "/api");

    // History capped at 2 -> gen 1 evicted, rollback to gen 1 now reports RollbackUnavailable.
    let evicted = mgr
        .rollback_to(RuntimeGeneration::new(1), None)
        .unwrap_err();
    assert_eq!(evicted.code(), ConfigErrorCode::RollbackUnavailable);

    // Verify semantic diff ignores ordering noise.
    let a = normalize_and_resolve_inheritance(parse_toml_config("a", BASE_TOML)?);
    let b = normalize_and_resolve_inheritance(parse_toml_config("b", BASE_TOML)?);
    assert!(diff_configs(&a, &b).is_empty());
    assert!(metrics.snapshot().rollback_successes >= 1);
    Ok(())
}

#[test]
fn secrets_redact_debug_and_block_parent_traversal() -> Result<(), Box<dyn std::error::Error>> {
    let secret = RedactedSecretValue::try_new(b"TOP-SECRET-TOKEN".as_slice())?;
    let dbg = format!("{secret:?}");
    assert!(!dbg.contains("TOP-SECRET-TOKEN"));
    assert!(dbg.contains("redacted"));

    let resolver = DefaultSecretResolver;
    let err = resolver
        .resolve(&SecretReference::File {
            path: "../etc/passwd".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err.code(), ConfigErrorCode::SecretResolutionFailed);
    Ok(())
}

#[test]
fn file_watcher_debounces_updates_and_preserves_lkg_on_invalid_write()
-> Result<(), Box<dyn std::error::Error>> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let dir = std::env::temp_dir().join(format!("taiz-cfg-watch-{stamp}"));
    fs::create_dir_all(&dir)?;
    let cfg_path = dir.join("taiz.toml");
    fs::write(&cfg_path, BASE_TOML)?;

    let mgr = ConfigManager::bootstrap(
        &TomlFileSource::new(&cfg_path),
        NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN),
        Arc::new(ConfigMetrics::new()),
    )?;

    let watcher = ConfigFileWatcher::start(
        cfg_path.clone(),
        Arc::clone(&mgr),
        FileWatcherConfig {
            poll_interval: Duration::from_millis(20),
            debounce_window: Duration::from_millis(40),
            allow_restart_required: false,
        },
    )?;

    // Concurrent reader keeps gen 1 handle pinned safely across reload.
    let pinned_gen1 = mgr.active();

    // Write valid change -> becomes generation 2.
    fs::write(&cfg_path, BASE_TOML.replace("/api", "/v2"))?;
    let mut updated = false;
    for _ in 0..40 {
        if mgr.active_generation() == RuntimeGeneration::new(2) {
            updated = true;
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert!(updated, "watcher should publish generation 2");
    assert_eq!(pinned_gen1.config.routes[0].path_prefix, "/api");
    assert_eq!(mgr.active().config.routes[0].path_prefix, "/v2");

    // Write invalid TOML -> LKG generation 2 preserved!
    fs::write(&cfg_path, "[[broken_partial_write")?;
    thread::sleep(Duration::from_millis(120));
    assert_eq!(mgr.active_generation(), RuntimeGeneration::new(2));

    watcher.stop();
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
