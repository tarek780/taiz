//! Deterministic configuration schema versioning, migration, and deprecation warnings (`WP-011` §13).

use crate::diagnostics::{ConfigDiagnostic, ValidationReport};
use crate::errors::ConfigError;
use crate::schema::{CURRENT_SCHEMA_VERSION, MIN_SUPPORTED_SCHEMA_VERSION, TaizConfig};

/// Validates `schema_version` against supported compatibility range and emits any
/// deterministic migration warnings.
pub fn check_and_migrate(
    mut cfg: TaizConfig,
    report: &mut ValidationReport,
) -> Result<TaizConfig, ConfigError> {
    if cfg.schema_version < MIN_SUPPORTED_SCHEMA_VERSION
        || cfg.schema_version > CURRENT_SCHEMA_VERSION
    {
        return Err(ConfigError::UnsupportedVersion {
            found: cfg.schema_version,
            min: MIN_SUPPORTED_SCHEMA_VERSION,
            max: CURRENT_SCHEMA_VERSION,
        });
    }

    if cfg.schema_version == CURRENT_SCHEMA_VERSION {
        // Record deprecation warning if optional legacy/risky defaults are noticed.
        for (idx, listener) in cfg.listeners.iter().enumerate() {
            if listener.http3_enable_0rtt {
                report.push(ConfigDiagnostic::warning(
                    format!("listeners[{idx}].http3_enable_0rtt"),
                    "CONFIG_WARN_HTTP3_0RTT_ENABLED",
                    "HTTP/3 0-RTT early data is enabled; ensure all accepted routes are replay-safe",
                ));
            }
        }
    }

    cfg.schema_version = CURRENT_SCHEMA_VERSION;
    Ok(cfg)
}
