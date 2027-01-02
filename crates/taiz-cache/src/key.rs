//! Deterministic, collision-resistant cache keys with redacted diagnostics (`WP-014`).
//!
//! Uses SHA-256 over length-prefixed canonical components to eliminate ambiguity and
//! prevent cache key poisoning attacks (e.g. path/query/header concatenation collisions).

use std::fmt;

use sha2::{Digest, Sha256};

use crate::errors::{CacheError, CacheErrorCode};

/// Maximum permitted raw length for a single key component before rejection.
pub const MAX_KEY_COMPONENT_BYTES: usize = 8 * 1024;

/// Maximum permitted total number of `Vary` header components per key.
pub const MAX_VARY_HEADERS: usize = 16;

/// Opaque 256-bit cache key digest with namespace isolation.
///
/// `Debug` and `Display` intentionally emit only a short hex prefix to avoid leaking
/// raw URLs, query strings, or request header values into logs or traces.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    digest: [u8; 32],
    namespace: String,
    key_version: u32,
}

impl CacheKey {
    /// Builds a deterministic [`CacheKey`] from canonical [`CacheKeyParts`].
    pub fn from_parts(parts: &CacheKeyParts) -> Result<Self, CacheError> {
        if parts.scheme.is_empty() || parts.authority.is_empty() || parts.method.is_empty() {
            return Err(CacheError::new(
                CacheErrorCode::InvalidKey,
                "scheme, authority, and method must be non-empty",
            ));
        }
        if parts.vary.len() > MAX_VARY_HEADERS {
            return Err(CacheError::new(
                CacheErrorCode::InvalidKey,
                "exceeded maximum Vary header count",
            ));
        }

        let mut hasher = Sha256::new();
        hash_field(&mut hasher, b"v", &parts.key_version.to_be_bytes())?;
        hash_field(&mut hasher, b"ns", parts.namespace.as_bytes())?;
        hash_field(
            &mut hasher,
            b"scheme",
            parts.scheme.to_ascii_lowercase().as_bytes(),
        )?;
        let normalized_authority = normalize_authority(&parts.scheme, &parts.authority)?;
        hash_field(&mut hasher, b"auth", normalized_authority.as_bytes())?;
        hash_field(
            &mut hasher,
            b"method",
            parts.method.to_ascii_uppercase().as_bytes(),
        )?;
        hash_field(&mut hasher, b"target", parts.target.as_bytes())?;

        // Sort Vary components by lowercased header name for deterministic variant isolation.
        let mut vary_sorted: Vec<(String, &str)> = parts
            .vary
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.as_str()))
            .collect();
        vary_sorted.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        for (name, val) in vary_sorted {
            hash_field(&mut hasher, b"vary-k", name.as_bytes())?;
            hash_field(&mut hasher, b"vary-v", val.trim().as_bytes())?;
        }

        let digest: [u8; 32] = hasher.finalize().into();
        Ok(Self {
            digest,
            namespace: parts.namespace.clone(),
            key_version: parts.key_version,
        })
    }

    /// Creates a [`CacheKey`] directly from a pre-computed digest (for disk/provider recovery).
    #[must_use]
    pub fn from_raw_digest(digest: [u8; 32], namespace: String, key_version: u32) -> Self {
        Self {
            digest,
            namespace,
            key_version,
        }
    }

    /// Returns the raw 32-byte SHA-256 digest.
    #[must_use]
    pub const fn digest(&self) -> &[u8; 32] {
        &self.digest
    }

    /// Returns the full lowercase hex digest (safe for internal filesystem filenames;
    /// NEVER use as a metric label).
    #[must_use]
    pub fn digest_hex(&self) -> String {
        let mut out = String::with_capacity(64);
        for b in self.digest {
            let _ = fmt::Write::write_fmt(&mut out, format_args!("{b:02x}"));
        }
        out
    }

    /// Returns the namespace scope isolating tenants or runtime key versions.
    #[must_use]
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// Returns the key schema version.
    #[must_use]
    pub const fn key_version(&self) -> u32 {
        self.key_version
    }

    /// Returns a base family key digest (without `Vary` headers) used for variant-family lookup
    /// or bulk invalidation of a URL across variants.
    pub fn family_digest(parts: &CacheKeyParts) -> Result<[u8; 32], CacheError> {
        let mut base = parts.clone();
        base.vary.clear();
        Ok(*Self::from_parts(&base)?.digest())
    }
}

impl fmt::Debug for CacheKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CacheKey")
            .field("ns", &self.namespace)
            .field("ver", &self.key_version)
            .field(
                "digest_prefix",
                &format_args!(
                    "{:02x}{:02x}{:02x}{:02x}..",
                    self.digest[0], self.digest[1], self.digest[2], self.digest[3]
                ),
            )
            .finish()
    }
}

impl fmt::Display for CacheKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:v{}:{:02x}{:02x}{:02x}{:02x}..",
            self.namespace,
            self.key_version,
            self.digest[0],
            self.digest[1],
            self.digest[2],
            self.digest[3]
        )
    }
}

/// Canonical components used to construct a [`CacheKey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheKeyParts {
    /// Logical namespace (e.g. `"default"`, tenant ID, or generation key prefix).
    pub namespace: String,
    /// Key schema version for safe invalidation across upgrades.
    pub key_version: u32,
    /// URI scheme (`"http"` or `"https"`).
    pub scheme: String,
    /// Request authority/host (may include port).
    pub authority: String,
    /// HTTP method (`"GET"` or `"HEAD"`).
    pub method: String,
    /// Normalized request target (path + optional query string).
    pub target: String,
    /// Request header name/value pairs selected by the response `Vary` header.
    pub vary: Vec<(String, String)>,
}

impl CacheKeyParts {
    /// Creates baseline key parts with the default namespace and version `1`.
    #[must_use]
    pub fn new(
        scheme: impl Into<String>,
        authority: impl Into<String>,
        method: impl Into<String>,
        target: impl Into<String>,
    ) -> Self {
        Self {
            namespace: "default".to_owned(),
            key_version: 1,
            scheme: scheme.into(),
            authority: authority.into(),
            method: method.into(),
            target: target.into(),
            vary: Vec::new(),
        }
    }

    /// Sets the namespace isolation scope.
    #[must_use]
    pub fn with_namespace(mut self, namespace: impl Into<String>) -> Self {
        self.namespace = namespace.into();
        self
    }

    /// Sets the key schema version.
    #[must_use]
    pub const fn with_key_version(mut self, key_version: u32) -> Self {
        self.key_version = key_version;
        self
    }

    /// Adds a `Vary` request header pair for variant isolation.
    #[must_use]
    pub fn with_vary(mut self, header_name: impl Into<String>, value: impl Into<String>) -> Self {
        self.vary.push((header_name.into(), value.into()));
        self
    }
}

fn hash_field(hasher: &mut Sha256, tag: &[u8], value: &[u8]) -> Result<(), CacheError> {
    if value.len() > MAX_KEY_COMPONENT_BYTES {
        return Err(CacheError::new(
            CacheErrorCode::InvalidKey,
            "cache key component exceeded maximum allowed length",
        ));
    }
    hasher.update((tag.len() as u32).to_be_bytes());
    hasher.update(tag);
    hasher.update((value.len() as u32).to_be_bytes());
    hasher.update(value);
    Ok(())
}

fn normalize_authority(scheme: &str, authority: &str) -> Result<String, CacheError> {
    let trimmed = authority.trim();
    if trimmed.is_empty() || trimmed.contains(['\r', '\n', ' ', '\t', '@', '/']) {
        return Err(CacheError::new(
            CacheErrorCode::InvalidKey,
            "authority contains invalid characters",
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    let lower = if scheme.eq_ignore_ascii_case("http") {
        lower.strip_suffix(":80").unwrap_or(&lower).to_owned()
    } else if scheme.eq_ignore_ascii_case("https") {
        lower.strip_suffix(":443").unwrap_or(&lower).to_owned()
    } else {
        lower
    };
    Ok(lower)
}
