//! Strongly-typed domain identifiers.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use crate::error::{DomainError, IdentifierErrorKind, IdentifierKind};

const MAX_IDENTIFIER_LEN: usize = 128;

fn validate_identifier(kind: IdentifierKind, raw: &str) -> Result<Arc<str>, DomainError> {
    if raw.is_empty() {
        return Err(DomainError::InvalidIdentifier {
            kind,
            reason: IdentifierErrorKind::Empty,
        });
    }
    if raw.len() > MAX_IDENTIFIER_LEN {
        return Err(DomainError::InvalidIdentifier {
            kind,
            reason: IdentifierErrorKind::TooLong,
        });
    }
    if raw.contains("..") {
        return Err(DomainError::InvalidIdentifier {
            kind,
            reason: IdentifierErrorKind::ConsecutiveDots,
        });
    }

    let bytes = raw.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(DomainError::InvalidIdentifier {
            kind,
            reason: IdentifierErrorKind::InvalidStartCharacter,
        });
    }

    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(DomainError::InvalidIdentifier {
            kind,
            reason: IdentifierErrorKind::InvalidCharacter,
        });
    }

    Ok(Arc::from(raw))
}

macro_rules! define_id {
    ($name:ident, $kind:expr, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Arc<str>);

        impl $name {
            /// Validates and constructs a new identifier.
            ///
            /// Accepted format:
            /// - Non-empty ASCII string, maximum 128 bytes.
            /// - Must start with an ASCII alphanumeric character.
            /// - Remaining characters may be ASCII alphanumeric, `.`, `_`, or `-`.
            /// - Must not contain consecutive dots (`..`).
            /// - Case-sensitive.
            pub fn new(value: impl AsRef<str>) -> Result<Self, DomainError> {
                validate_identifier($kind, value.as_ref()).map(Self)
            }

            /// Returns the identifier as a string slice.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                self.as_str()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = DomainError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::new(s)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = DomainError;

            fn try_from(value: &str) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl TryFrom<String> for $name {
            type Error = DomainError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }
    };
}

define_id!(
    RouteId,
    IdentifierKind::Route,
    "Strongly-typed identifier for a routing rule.\n\n```compile_fail\nuse taiz_domain::{RouteId, UpstreamGroupId};\nlet route_id = RouteId::new(\"r1\").unwrap();\nlet _group: UpstreamGroupId = route_id;\n```"
);
define_id!(
    UpstreamGroupId,
    IdentifierKind::UpstreamGroup,
    "Strongly-typed identifier for an upstream group."
);
define_id!(
    BackendId,
    IdentifierKind::Backend,
    "Strongly-typed identifier for an individual backend within an upstream group."
);
define_id!(
    ListenerId,
    IdentifierKind::Listener,
    "Strongly-typed identifier for a network listener."
);
