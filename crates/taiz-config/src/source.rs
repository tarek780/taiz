//! Configuration source abstractions & explicit precedence ordering (`WP-011` §3).

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use taiz_observability::SharedErrorSource;

use crate::errors::ConfigError;

/// Explicit, unambiguous source precedence from lowest to highest priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum SourcePrecedence {
    /// Compiled-in secure defaults.
    Defaults = 0,
    /// Base local TOML configuration file.
    BaseFile = 10,
    /// Additional overlay/instance TOML configuration file.
    OverlayFile = 20,
    /// Environment variable overrides.
    Environment = 30,
    /// Programmatic runtime update (API/tests).
    Programmatic = 40,
    /// Future remote / Kubernetes / Management API source.
    Remote = 50,
}

/// Raw configuration payload loaded from a [`ConfigSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedConfigPayload {
    /// Logical source name (path or provider tag).
    pub source_name: Arc<str>,
    /// Explicit precedence rank.
    pub precedence: SourcePrecedence,
    /// Raw TOML text content.
    pub raw_toml: String,
}

/// Pluggable source loader keeping file/env/remote providers decoupled from parsing & runtime.
pub trait ConfigSource: Send + Sync {
    /// Returns the human-readable source identifier.
    fn source_name(&self) -> &str;

    /// Returns the explicit precedence rank of this source.
    fn precedence(&self) -> SourcePrecedence;

    /// Loads raw TOML text from the underlying source.
    fn load(&self) -> Result<LoadedConfigPayload, ConfigError>;
}

/// Loads TOML configuration from an in-memory string (programmatic updates / tests).
#[derive(Debug, Clone)]
pub struct TomlStringSource {
    name: Arc<str>,
    precedence: SourcePrecedence,
    content: String,
}

impl TomlStringSource {
    /// Creates an in-memory TOML source.
    #[must_use]
    pub fn new(name: impl Into<Arc<str>>, content: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            precedence: SourcePrecedence::Programmatic,
            content: content.into(),
        }
    }

    /// Overrides the source precedence rank.
    #[must_use]
    pub const fn with_precedence(mut self, precedence: SourcePrecedence) -> Self {
        self.precedence = precedence;
        self
    }
}

impl ConfigSource for TomlStringSource {
    fn source_name(&self) -> &str {
        &self.name
    }

    fn precedence(&self) -> SourcePrecedence {
        self.precedence
    }

    fn load(&self) -> Result<LoadedConfigPayload, ConfigError> {
        Ok(LoadedConfigPayload {
            source_name: Arc::clone(&self.name),
            precedence: self.precedence,
            raw_toml: self.content.clone(),
        })
    }
}

/// Loads TOML configuration from a local filesystem path (rejects `..` path traversal).
#[derive(Debug, Clone)]
pub struct TomlFileSource {
    path: PathBuf,
    source_name: Arc<str>,
    precedence: SourcePrecedence,
}

impl TomlFileSource {
    /// Creates a file source bound to `path` with `BaseFile` precedence.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let pb = path.into();
        let name = Arc::from(pb.display().to_string());
        Self {
            path: pb,
            source_name: name,
            precedence: SourcePrecedence::BaseFile,
        }
    }

    /// Marks this file as an overlay with `OverlayFile` precedence.
    #[must_use]
    pub const fn with_precedence(mut self, precedence: SourcePrecedence) -> Self {
        self.precedence = precedence;
        self
    }

    /// Returns the watched filesystem path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl ConfigSource for TomlFileSource {
    fn source_name(&self) -> &str {
        &self.source_name
    }

    fn precedence(&self) -> SourcePrecedence {
        self.precedence
    }

    fn load(&self) -> Result<LoadedConfigPayload, ConfigError> {
        if self
            .path
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(ConfigError::LoadFailed {
                source_name: Arc::clone(&self.source_name),
                reason: Arc::from("configuration file path must not contain '..' traversal"),
                source: None,
            });
        }
        let raw_toml = fs::read_to_string(&self.path).map_err(|err| ConfigError::LoadFailed {
            source_name: Arc::clone(&self.source_name),
            reason: Arc::from(err.kind().to_string()),
            source: Some(SharedErrorSource::new(err)),
        })?;
        Ok(LoadedConfigPayload {
            source_name: Arc::clone(&self.source_name),
            precedence: self.precedence,
            raw_toml,
        })
    }
}
