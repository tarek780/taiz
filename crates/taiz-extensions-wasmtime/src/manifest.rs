//! Strict TOML manifest parser, ABI negotiation, and SHA-256 artifact digest verification (`WP-018`).

use std::collections::BTreeSet;
use std::time::Duration;

use sha2::{Digest, Sha256};
use toml_edit::Document;

use crate::contracts::{
    AbiVersion, ExtensionCapability, ExtensionId, ExtensionManifest, ExtensionVersion,
    FailurePolicy, HookPoint, ResourceLimits,
};
use crate::errors::{ExtensionError, ExtensionErrorCode};

/// Computes the lowercase hex SHA-256 digest of raw Wasm/WAT artifact bytes.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Verifies `artifact_bytes` match the declared `expected_hex_sha256`.
pub fn verify_artifact_digest(
    artifact_bytes: &[u8],
    expected_hex_sha256: &str,
) -> Result<(), ExtensionError> {
    let actual = sha256_hex(artifact_bytes);
    let expected = expected_hex_sha256.trim().to_ascii_lowercase();
    if expected.len() != 64 || actual != expected {
        return Err(ExtensionError::new(
            ExtensionErrorCode::DigestMismatch,
            "extension artifact SHA-256 digest mismatch",
        ));
    }
    Ok(())
}

/// Parses and validates a versioned TOML [`ExtensionManifest`].
pub fn parse_manifest_toml(raw_toml: &str) -> Result<ExtensionManifest, ExtensionError> {
    let doc: Document<&str> = Document::parse(raw_toml).map_err(|err| {
        ExtensionError::new(
            ExtensionErrorCode::InvalidManifest,
            format!("invalid manifest TOML: {}", err.message()),
        )
    })?;
    let root = doc.as_table();

    let id_str = req_str(root, "id")?;
    let id = ExtensionId::new(id_str)?;
    let version = ExtensionVersion(req_str(root, "version")?);
    if version.0.trim().is_empty() {
        return Err(ExtensionError::new(
            ExtensionErrorCode::InvalidManifest,
            "extension version must not be empty",
        ));
    }

    let abi_raw = req_u64(root, "abi_version")?;
    let abi_version = AbiVersion(u32::try_from(abi_raw).map_err(|_| {
        ExtensionError::new(ExtensionErrorCode::UnsupportedAbi, "abi_version overflow")
    })?);
    if !abi_version.is_supported() {
        return Err(ExtensionError::new(
            ExtensionErrorCode::UnsupportedAbi,
            format!("unsupported extension ABI version {}", abi_version.0),
        ));
    }

    let sha256_digest = req_str(root, "sha256")?;
    if sha256_digest.len() != 64 || !sha256_digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ExtensionError::new(
            ExtensionErrorCode::InvalidManifest,
            "sha256 must be a 64-character hex string",
        ));
    }

    let mut capabilities = BTreeSet::new();
    if let Some(arr) = root.get("capabilities").and_then(|i| i.as_array()) {
        for elem in arr {
            let Some(name) = elem.as_str() else {
                return Err(ExtensionError::new(
                    ExtensionErrorCode::InvalidManifest,
                    "capability entries must be strings",
                ));
            };
            let Some(cap) = ExtensionCapability::parse(name) else {
                return Err(ExtensionError::new(
                    ExtensionErrorCode::CapabilityDenied,
                    format!("unknown or forbidden capability '{name}'"),
                ));
            };
            capabilities.insert(cap);
        }
    }

    let mut hooks = BTreeSet::new();
    if let Some(arr) = root.get("hooks").and_then(|i| i.as_array()) {
        for elem in arr {
            let Some(name) = elem.as_str() else {
                return Err(ExtensionError::new(
                    ExtensionErrorCode::InvalidManifest,
                    "hook entries must be strings",
                ));
            };
            let Some(hook) = HookPoint::parse(name) else {
                return Err(ExtensionError::new(
                    ExtensionErrorCode::InvalidManifest,
                    format!("unsupported hook '{name}'"),
                ));
            };
            hooks.insert(hook);
        }
    }
    if hooks.is_empty() {
        return Err(ExtensionError::new(
            ExtensionErrorCode::InvalidManifest,
            "manifest must declare at least one supported hook",
        ));
    }

    let failure_policy = match root.get("failure_policy").and_then(|i| i.as_str()) {
        Some(raw) => FailurePolicy::parse(raw).ok_or_else(|| {
            ExtensionError::new(
                ExtensionErrorCode::InvalidManifest,
                format!("invalid failure_policy '{raw}'"),
            )
        })?,
        None => FailurePolicy::default(),
    };

    let mut limits = ResourceLimits::default();
    if let Some(tbl) = root.get("limits").and_then(|i| i.as_table_like()) {
        if let Some(v) = opt_u64(tbl, "max_memory_bytes")? {
            limits.max_memory_bytes = usize::try_from(v).map_err(|_| {
                ExtensionError::new(
                    ExtensionErrorCode::InvalidManifest,
                    "max_memory_bytes overflow",
                )
            })?;
        }
        if let Some(v) = opt_u64(tbl, "max_fuel")? {
            limits.max_fuel = v;
        }
        if let Some(v) = opt_u64(tbl, "deadline_ms")? {
            limits.deadline = Duration::from_millis(v);
        }
        if let Some(v) = opt_u64(tbl, "max_concurrent_invocations")? {
            limits.max_concurrent_invocations = usize::try_from(v).map_err(|_| {
                ExtensionError::new(
                    ExtensionErrorCode::InvalidManifest,
                    "max_concurrent_invocations overflow",
                )
            })?;
        }
    }
    limits.validate()?;

    Ok(ExtensionManifest {
        id,
        version,
        abi_version,
        sha256_digest: sha256_digest.to_ascii_lowercase(),
        capabilities,
        hooks,
        limits,
        failure_policy,
    })
}

fn req_str(tbl: &dyn toml_edit::TableLike, key: &str) -> Result<String, ExtensionError> {
    tbl.get(key)
        .and_then(|i| i.as_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            ExtensionError::new(
                ExtensionErrorCode::InvalidManifest,
                format!("missing required string field '{key}'"),
            )
        })
}

fn opt_u64(tbl: &dyn toml_edit::TableLike, key: &str) -> Result<Option<u64>, ExtensionError> {
    match tbl.get(key) {
        None => Ok(None),
        Some(item) => {
            let v = item.as_integer().ok_or_else(|| {
                ExtensionError::new(
                    ExtensionErrorCode::InvalidManifest,
                    format!("field '{key}' must be an integer"),
                )
            })?;
            if v < 0 {
                return Err(ExtensionError::new(
                    ExtensionErrorCode::InvalidManifest,
                    format!("field '{key}' must be non-negative"),
                ));
            }
            Ok(Some(v.cast_unsigned()))
        }
    }
}

fn req_u64(tbl: &dyn toml_edit::TableLike, key: &str) -> Result<u64, ExtensionError> {
    opt_u64(tbl, key)?.ok_or_else(|| {
        ExtensionError::new(
            ExtensionErrorCode::InvalidManifest,
            format!("missing required integer field '{key}'"),
        )
    })
}
