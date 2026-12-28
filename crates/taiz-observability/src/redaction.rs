//! Configurable sensitive field redaction for logs, spans, and diagnostics (`WP-012` §9, §15).

use std::collections::BTreeSet;

/// Placeholder replacing redacted sensitive values.
pub const REDACTED_VALUE: &str = "<redacted>";

/// Policy specifying lowercase header/field names whose values must never be emitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactionPolicy {
    sensitive_keys: BTreeSet<String>,
}

impl RedactionPolicy {
    /// Creates a policy with explicit sensitive key names (normalized to lowercase).
    #[must_use]
    pub fn new<I, S>(keys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let sensitive_keys = keys
            .into_iter()
            .map(|k| k.as_ref().trim().to_ascii_lowercase())
            .collect();
        Self { sensitive_keys }
    }

    /// Returns `true` if `field_name` is marked sensitive.
    #[must_use]
    pub fn is_sensitive(&self, field_name: &str) -> bool {
        let lower = field_name.trim().to_ascii_lowercase();
        self.sensitive_keys.contains(&lower)
    }

    /// Returns `REDACTED_VALUE` when `field_name` is sensitive; otherwise returns `value`.
    #[must_use]
    pub fn redact_field<'a>(&self, field_name: &str, value: &'a str) -> &'a str {
        if self.is_sensitive(field_name) {
            REDACTED_VALUE
        } else {
            value
        }
    }
}

impl Default for RedactionPolicy {
    fn default() -> Self {
        Self::new([
            "authorization",
            "proxy-authorization",
            "cookie",
            "set-cookie",
            "x-api-key",
            "x-auth-token",
            "password",
            "secret",
            "token",
            "private-key",
            "private_key",
            "client-secret",
            "client_secret",
        ])
    }
}
