//! Stable engine identity and diagnostic metadata.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use crate::engine::error::{DescriptorErrorKind, EngineError};

const MAX_ENGINE_ID_LEN: usize = 64;

/// Stable, validated engine identifier independent of Rust `type_name`.
///
/// Format rules:
/// - Non-empty ASCII string, maximum 64 bytes.
/// - Must start with an ASCII alphanumeric character.
/// - Remaining characters may be ASCII alphanumeric, `.`, `_`, or `-`.
/// - Must not contain `:` (prevents Rust module/type paths) or `..`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EngineId(Arc<str>);

impl EngineId {
    /// Validates and constructs an [`EngineId`].
    pub fn new(raw: impl AsRef<str>) -> Result<Self, EngineError> {
        let value = raw.as_ref();
        if value.is_empty() {
            return Err(EngineError::InvalidDescriptor {
                reason: DescriptorErrorKind::EmptyId,
            });
        }
        if value.len() > MAX_ENGINE_ID_LEN {
            return Err(EngineError::InvalidDescriptor {
                reason: DescriptorErrorKind::IdTooLong,
            });
        }
        if value.contains("..") {
            return Err(EngineError::InvalidDescriptor {
                reason: DescriptorErrorKind::ConsecutiveDotsInId,
            });
        }

        let bytes = value.as_bytes();
        if !bytes[0].is_ascii_alphanumeric() {
            return Err(EngineError::InvalidDescriptor {
                reason: DescriptorErrorKind::InvalidIdStart,
            });
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(EngineError::InvalidDescriptor {
                reason: DescriptorErrorKind::InvalidIdCharacter,
            });
        }

        Ok(Self(Arc::from(value)))
    }

    /// Returns the identifier string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for EngineId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for EngineId {
    type Err = EngineError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl fmt::Display for EngineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Metadata describing a concrete proxy engine adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineDescriptor {
    id: EngineId,
    display_name: Arc<str>,
    engine_version: Option<Arc<str>>,
    adapter_version: Option<Arc<str>>,
}

impl EngineDescriptor {
    /// Constructs a validated engine descriptor.
    ///
    /// Rejects empty/whitespace-only display names or empty/whitespace-only
    /// version strings when provided.
    pub fn new(
        id: EngineId,
        display_name: impl AsRef<str>,
        engine_version: Option<&str>,
        adapter_version: Option<&str>,
    ) -> Result<Self, EngineError> {
        let name = display_name.as_ref().trim();
        if name.is_empty() {
            return Err(EngineError::InvalidDescriptor {
                reason: DescriptorErrorKind::EmptyDisplayName,
            });
        }

        let engine_ver = validate_optional_version(engine_version)?;
        let adapter_ver = validate_optional_version(adapter_version)?;

        Ok(Self {
            id,
            display_name: Arc::from(name),
            engine_version: engine_ver,
            adapter_version: adapter_ver,
        })
    }

    /// Returns the stable engine identifier.
    #[must_use]
    pub const fn id(&self) -> &EngineId {
        &self.id
    }

    /// Returns the human-readable diagnostic display name.
    #[must_use]
    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    /// Returns the optional underlying engine version.
    #[must_use]
    pub fn engine_version(&self) -> Option<&str> {
        self.engine_version.as_deref()
    }

    /// Returns the optional adapter version.
    #[must_use]
    pub fn adapter_version(&self) -> Option<&str> {
        self.adapter_version.as_deref()
    }
}

fn validate_optional_version(version: Option<&str>) -> Result<Option<Arc<str>>, EngineError> {
    let Some(raw) = version else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError::InvalidDescriptor {
            reason: DescriptorErrorKind::EmptyVersionString,
        });
    }
    Ok(Some(Arc::from(trimmed)))
}
