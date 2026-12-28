//! Secret reference abstraction and redacted secret values (`WP-011` §12).

use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::errors::ConfigError;

/// Redacted secret bytes wrapper whose `Debug` output NEVER prints secret contents.
#[derive(Clone, PartialEq, Eq)]
pub struct RedactedSecretValue(Arc<[u8]>);

impl RedactedSecretValue {
    /// Wraps non-empty secret material safely.
    pub fn try_new(bytes: impl Into<Arc<[u8]>>) -> Result<Self, ConfigError> {
        let arc: Arc<[u8]> = bytes.into();
        if arc.is_empty() {
            return Err(ConfigError::SecretResolutionFailed {
                secret_name: Arc::from("<inline>"),
                reason: Arc::from("secret value must not be empty"),
            });
        }
        Ok(Self(arc))
    }

    /// Returns raw bytes strictly for passing into a TLS/auth provider adapter.
    #[must_use]
    pub fn expose_for_adapter(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for RedactedSecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RedactedSecretValue(<redacted>)")
    }
}

/// Source reference pointing to a secret without embedding secret bytes in TOML configs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SecretReference {
    /// Read secret value from an environment variable.
    Env {
        /// Environment variable name.
        name: String,
    },
    /// Read secret value from a file on disk (rejects parent-traversal `..` segments).
    File {
        /// Filesystem path.
        path: String,
    },
}

impl SecretReference {
    /// Returns a safe non-sensitive descriptor string for diagnostics and diffs.
    #[must_use]
    pub fn safe_descriptor(&self) -> String {
        match self {
            Self::Env { name } => format!("env:{name}"),
            Self::File { path } => format!("file:{path}"),
        }
    }
}

/// Trait implemented by environment, file, or future external/Kubernetes secret providers.
pub trait SecretResolver: Send + Sync {
    /// Resolves a [`SecretReference`] into redacted bytes.
    fn resolve(&self, reference: &SecretReference) -> Result<RedactedSecretValue, ConfigError>;
}

/// Default resolver supporting environment variables and safe filesystem paths.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultSecretResolver;

impl SecretResolver for DefaultSecretResolver {
    fn resolve(&self, reference: &SecretReference) -> Result<RedactedSecretValue, ConfigError> {
        match reference {
            SecretReference::Env { name } => {
                let val = std::env::var(name).map_err(|_| ConfigError::SecretResolutionFailed {
                    secret_name: Arc::from(format!("env:{name}")),
                    reason: Arc::from("environment variable not set or invalid UTF-8"),
                })?;
                RedactedSecretValue::try_new(val.into_bytes())
            }
            SecretReference::File { path } => {
                let pb = PathBuf::from(path);
                if pb
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(ConfigError::SecretResolutionFailed {
                        secret_name: Arc::from(format!("file:{path}")),
                        reason: Arc::from("secret file path must not contain '..' traversal"),
                    });
                }
                let bytes = fs::read(&pb).map_err(|err| ConfigError::SecretResolutionFailed {
                    secret_name: Arc::from(format!("file:{path}")),
                    reason: Arc::from(err.kind().to_string()),
                })?;
                RedactedSecretValue::try_new(bytes)
            }
        }
    }
}
