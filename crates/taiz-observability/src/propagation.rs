//! W3C Trace Context (`traceparent` / `tracestate`) and bounded Baggage propagation (`WP-012` §5.1, §12).
//!
//! Strictly validates and sanitizes untrusted inbound propagation headers. Never treats
//! incoming trace context as an authentication or authorization mechanism.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::error::ObservabilityError;

/// Parsed and validated W3C `traceparent` header (`00-<32hex>-<16hex>-<2hex>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct W3cTraceParent {
    /// Protocol version (`00`).
    pub version: u8,
    /// 128-bit trace identifier (guaranteed non-zero).
    pub trace_id: [u8; 16],
    /// 64-bit parent span identifier (guaranteed non-zero).
    pub parent_span_id: [u8; 8],
    /// Trace flags byte (bit 0 = sampled).
    pub trace_flags: u8,
}

impl W3cTraceParent {
    /// Returns `true` when the W3C `sampled` flag (`0x01`) is set.
    #[must_use]
    pub const fn is_sampled(&self) -> bool {
        (self.trace_flags & 0x01) != 0
    }

    /// Parses and validates an untrusted `traceparent` header value.
    pub fn parse(raw: &str) -> Result<Self, ObservabilityError> {
        let trimmed = raw.trim();
        let parts: Vec<&str> = trimmed.split('-').collect();
        if parts.len() != 4 {
            return Err(invalid_prop(
                "traceparent must contain 4 '-' separated fields",
            ));
        }
        if parts[0].len() != 2 || parts[0] != "00" {
            return Err(invalid_prop(
                "unsupported traceparent version (expected '00')",
            ));
        }
        let trace_id: [u8; 16] = decode_hex_fixed(parts[1])
            .ok_or_else(|| invalid_prop("invalid 128-bit trace_id hex"))?;
        if trace_id.iter().all(|&b| b == 0) {
            return Err(invalid_prop("trace_id must not be all zeros"));
        }
        let parent_span_id: [u8; 8] = decode_hex_fixed(parts[2])
            .ok_or_else(|| invalid_prop("invalid 64-bit parent_span_id hex"))?;
        if parent_span_id.iter().all(|&b| b == 0) {
            return Err(invalid_prop("parent_span_id must not be all zeros"));
        }
        let flags_arr: [u8; 1] =
            decode_hex_fixed(parts[3]).ok_or_else(|| invalid_prop("invalid trace_flags hex"))?;

        Ok(Self {
            version: 0,
            trace_id,
            parent_span_id,
            trace_flags: flags_arr[0],
        })
    }

    /// Formats this context as a canonical W3C `traceparent` header value.
    #[must_use]
    pub fn to_header_value(&self) -> String {
        format!(
            "{:02x}-{}-{}-{:02x}",
            self.version,
            encode_hex(&self.trace_id),
            encode_hex(&self.parent_span_id),
            self.trace_flags
        )
    }
}

impl fmt::Display for W3cTraceParent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_header_value())
    }
}

/// Bounded W3C `tracestate` container (limits member count and total byte length).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct W3cTraceState {
    entries: Vec<(String, String)>,
}

impl W3cTraceState {
    /// Maximum W3C `tracestate` entries accepted.
    pub const MAX_ENTRIES: usize = 32;
    /// Maximum total `tracestate` header size in bytes.
    pub const MAX_BYTES: usize = 512;

    /// Parses and sanitizes an untrusted `tracestate` header value.
    pub fn parse(raw: &str) -> Result<Self, ObservabilityError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Self::default());
        }
        if trimmed.len() > Self::MAX_BYTES {
            return Err(invalid_prop(
                "tracestate exceeds maximum allowed size (512 bytes)",
            ));
        }
        let mut entries = Vec::new();
        for member in trimmed.split(',') {
            let member = member.trim();
            if member.is_empty() {
                continue;
            }
            if entries.len() >= Self::MAX_ENTRIES {
                return Err(invalid_prop("tracestate exceeds maximum member count (32)"));
            }
            let Some((k, v)) = member.split_once('=') else {
                return Err(invalid_prop("tracestate entry missing '=' separator"));
            };
            let key = k.trim();
            let val = v.trim();
            if key.is_empty() || val.is_empty() || has_control_chars(key) || has_control_chars(val)
            {
                return Err(invalid_prop("invalid characters in tracestate entry"));
            }
            entries.push((key.to_owned(), val.to_owned()));
        }
        Ok(Self { entries })
    }

    /// Returns parsed `(key, value)` members.
    #[must_use]
    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }
}

/// Strict bounds for W3C Baggage propagation to prevent header bloat and injection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaggageLimits {
    /// Maximum number of baggage entries propagated.
    pub max_entries: usize,
    /// Maximum total bytes across keys and values.
    pub max_total_bytes: usize,
}

impl Default for BaggageLimits {
    fn default() -> Self {
        Self {
            max_entries: 16,
            max_total_bytes: 1024,
        }
    }
}

/// Sanitized, bounded W3C Baggage map.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct W3cBaggage {
    entries: BTreeMap<String, String>,
}

impl W3cBaggage {
    /// Parses a `baggage` header enforcing `limits` and rejecting control characters.
    pub fn parse(raw: &str, limits: BaggageLimits) -> Result<Self, ObservabilityError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Self::default());
        }
        if trimmed.len() > limits.max_total_bytes {
            return Err(invalid_prop("baggage header exceeds configured byte limit"));
        }
        let mut entries = BTreeMap::new();
        for pair in trimmed.split(',') {
            let pair = pair.trim();
            if pair.is_empty() {
                continue;
            }
            if entries.len() >= limits.max_entries {
                return Err(invalid_prop(
                    "baggage header exceeds configured entry limit",
                ));
            }
            // Strip optional baggage properties after `;`.
            let kv = pair.split(';').next().unwrap_or(pair);
            let Some((k, v)) = kv.split_once('=') else {
                return Err(invalid_prop("baggage entry missing '=' separator"));
            };
            let key = k.trim();
            let val = v.trim();
            if key.is_empty() || has_control_chars(key) || has_control_chars(val) {
                return Err(invalid_prop("invalid characters in baggage entry"));
            }
            entries.insert(key.to_owned(), val.to_owned());
        }
        Ok(Self { entries })
    }

    /// Returns parsed baggage entries.
    #[must_use]
    pub const fn entries(&self) -> &BTreeMap<String, String> {
        &self.entries
    }
}

fn invalid_prop(reason: &str) -> ObservabilityError {
    ObservabilityError::InvalidConfiguration {
        reason: Arc::from(reason),
    }
}

fn has_control_chars(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn decode_hex_fixed<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = [0_u8; N];
    for (idx, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[idx * 2])?;
        let lo = hex_nibble(bytes[idx * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    out
}
