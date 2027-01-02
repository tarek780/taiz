//! Runtime Configuration, Validation, Atomic Generation Publication, Hot Reload & Rollback (`WP-011`).
//!
//! Configuration is validated input used to construct immutable [`ConfigGeneration`] values —
//! never mutable runtime state. Zero Pingora types appear anywhere in this crate.

pub mod defaults;
pub mod diagnostics;
pub mod diff;
pub mod errors;
pub mod generation;
pub mod migration;
pub mod normalizer;
pub mod parser;
pub mod reload;
pub mod schema;
pub mod secrets;
pub mod source;
pub mod validation;
pub mod watcher;

pub use diagnostics::{ConfigDiagnostic, DiagnosticSeverity, ValidationReport};
pub use diff::{ChangeKind, ConfigChange, ConfigDiff, ReloadClass, diff_configs};
pub use errors::{ConfigError, ConfigErrorCode};
pub use generation::{ConfigGeneration, build_domain_snapshot};
pub use migration::check_and_migrate;
pub use normalizer::normalize_and_resolve_inheritance;
pub use parser::parse_toml_config;
pub use reload::{ConfigManager, ConfigMetrics, ConfigMetricsSnapshot, ReloadResult, ReloadStatus};
pub use schema::{
    BackendConfig, CURRENT_SCHEMA_VERSION, CacheSectionConfig, DefaultsConfig, DnsSectionConfig,
    ListenerConfig, ListenerProtocol, MIN_SUPPORTED_SCHEMA_VERSION, ObservabilitySectionConfig,
    PoolSectionConfig, ResilienceSectionConfig, RouteConfig, RuntimeSectionConfig, TaizConfig,
    TlsSectionConfig, UpstreamGroupConfig,
};
pub use secrets::{DefaultSecretResolver, RedactedSecretValue, SecretReference, SecretResolver};
pub use source::{
    ConfigSource, LoadedConfigPayload, SourcePrecedence, TomlFileSource, TomlStringSource,
};
pub use validation::validate_config;
pub use watcher::{ConfigFileWatcher, FileWatcherConfig};
