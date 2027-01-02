//! Default-deny host capability checks and HTTP header mutation safety validation (`WP-018`).

use std::collections::BTreeSet;

use crate::contracts::{ExtensionCapability, ResourceLimits};
use crate::errors::{ExtensionError, ExtensionErrorCode};

/// Forbidden hop-by-hop and framing headers that extensions may never mutate.
const FORBIDDEN_HEADERS: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
    "content-length",
];

/// Verifies on **every host call** that `required` is explicitly granted in `granted`.
pub fn check_capability(
    granted: &BTreeSet<ExtensionCapability>,
    required: ExtensionCapability,
) -> Result<(), ExtensionError> {
    if granted.contains(&required) {
        Ok(())
    } else {
        Err(ExtensionError::new(
            ExtensionErrorCode::CapabilityDenied,
            format!("capability '{}' is not granted", required.as_str()),
        ))
    }
}

/// Validates a header name/value pair emitted by a guest to prevent CRLF injection,
/// invalid characters, oversized values, and hop-by-hop header smuggling.
pub fn validate_header_mutation(
    name: &str,
    value: &str,
    limits: &ResourceLimits,
) -> Result<(String, String), ExtensionError> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty()
        || trimmed_name.len() > 128
        || !trimmed_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ExtensionError::new(
            ExtensionErrorCode::MalformedOutput,
            "guest emitted invalid HTTP header name",
        ));
    }
    let lower = trimmed_name.to_ascii_lowercase();
    if FORBIDDEN_HEADERS.contains(&lower.as_str()) {
        return Err(ExtensionError::new(
            ExtensionErrorCode::MalformedOutput,
            format!("guest attempted to modify forbidden header '{lower}'"),
        ));
    }
    if value.len() > limits.max_header_value_bytes
        || value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
    {
        return Err(ExtensionError::new(
            ExtensionErrorCode::MalformedOutput,
            "guest emitted invalid or oversized HTTP header value",
        ));
    }
    Ok((lower, value.to_owned()))
}
