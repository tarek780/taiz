//! Engine-neutral extension domain contracts (`WP-018`).
//!
//! Strictly zero `wasmtime` types appear anywhere in this module.

use std::collections::BTreeSet;
use std::fmt;
use std::time::Duration;

use crate::errors::{ExtensionError, ExtensionErrorCode};

/// Supported core Wasm ABI version (`1`).
pub const SUPPORTED_ABI_VERSION: u32 = 1;

/// Validated extension identifier (`1..=64` lowercase ASCII letters, digits, `'-'`, `'_'`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExtensionId(String);

impl ExtensionId {
    /// Validates and constructs an [`ExtensionId`].
    pub fn new(raw: impl AsRef<str>) -> Result<Self, ExtensionError> {
        let s = raw.as_ref();
        if s.is_empty() || s.len() > 64 {
            return Err(ExtensionError::new(
                ExtensionErrorCode::InvalidManifest,
                "extension id length must be in 1..=64",
            ));
        }
        if !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
        {
            return Err(ExtensionError::new(
                ExtensionErrorCode::InvalidManifest,
                "extension id must contain only lowercase ASCII letters, digits, '-', '_'",
            ));
        }
        Ok(Self(s.to_owned()))
    }

    /// Returns the identifier string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ExtensionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Extension semantic version separated from ABI version and Taiz release version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionVersion(pub String);

/// Versioned guest-host ABI contract identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AbiVersion(pub u32);

impl AbiVersion {
    /// ABI version `1` (`taiz_abi_version() -> i32`, `taiz_on_request_headers(i32, i32) -> i32`).
    pub const V1: Self = Self(SUPPORTED_ABI_VERSION);

    /// Returns `true` if this ABI version is supported by the runtime.
    #[must_use]
    pub const fn is_supported(self) -> bool {
        self.0 == SUPPORTED_ABI_VERSION
    }
}

/// Explicit default-deny host capability flags.
///
/// Zero filesystem, network, env, socket, or process capabilities exist in MVP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExtensionCapability {
    /// Allow guest to emit redacted structured diagnostic events through `tracing`.
    LogEmit,
    /// Allow guest to set safe, non-hop-by-hop response headers.
    SetResponseHeader,
    /// Allow guest to set safe, non-hop-by-hop request headers.
    SetRequestHeader,
}

impl ExtensionCapability {
    /// Parses a capability name from TOML manifest.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "log_emit" => Some(Self::LogEmit),
            "set_response_header" => Some(Self::SetResponseHeader),
            "set_request_header" => Some(Self::SetRequestHeader),
            _ => None,
        }
    }

    /// Returns the canonical manifest token for this capability.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LogEmit => "log_emit",
            Self::SetResponseHeader => "set_response_header",
            Self::SetRequestHeader => "set_request_header",
        }
    }
}

/// Pipeline hook point where an extension executes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HookPoint {
    /// Invoked during inbound request header inspection prior to upstream dispatch.
    OnRequestHeaders,
}

impl HookPoint {
    /// Parses a hook name from TOML manifest.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "on_request_headers" => Some(Self::OnRequestHeaders),
            _ => None,
        }
    }
}

/// Failure handling strategy when a guest invocation traps, times out, or exceeds fuel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FailurePolicy {
    /// Allow request to proceed without extension modifications (default for non-auth hooks).
    #[default]
    FailOpen,
    /// Reject request with `503 Service Unavailable`.
    FailClosed,
}

impl FailurePolicy {
    /// Parses a failure policy token from TOML manifest.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "fail_open" => Some(Self::FailOpen),
            "fail_closed" => Some(Self::FailClosed),
            _ => None,
        }
    }
}

/// Hard resource bounds enforced by the Wasmtime runtime for every extension instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceLimits {
    /// Maximum linear memory bytes per store (`StoreLimitsBuilder::memory_size`).
    pub max_memory_bytes: usize,
    /// Maximum instruction fuel per invocation (`store.set_fuel`).
    pub max_fuel: u64,
    /// Maximum wall-clock invocation duration before epoch interruption.
    pub deadline: Duration,
    /// Maximum simultaneous in-flight invocations per extension.
    pub max_concurrent_invocations: usize,
    /// Maximum header mutations accepted per invocation.
    pub max_header_mutations: usize,
    /// Maximum byte length of a mutated header name or value.
    pub max_header_value_bytes: usize,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            max_memory_bytes: 16 * 1024 * 1024, // 16 MiB
            max_fuel: 1_000_000,
            deadline: Duration::from_millis(50),
            max_concurrent_invocations: 32,
            max_header_mutations: 8,
            max_header_value_bytes: 1024,
        }
    }
}

impl ResourceLimits {
    /// Validates that all limits are non-zero and bounded against unsafe values.
    pub fn validate(&self) -> Result<(), ExtensionError> {
        if self.max_memory_bytes == 0
            || self.max_memory_bytes > 256 * 1024 * 1024
            || self.max_fuel == 0
            || self.deadline.is_zero()
            || self.max_concurrent_invocations == 0
            || self.max_header_value_bytes == 0
        {
            return Err(ExtensionError::new(
                ExtensionErrorCode::InvalidManifest,
                "extension resource limits must be positive and bounded",
            ));
        }
        Ok(())
    }
}

/// Validated versioned extension manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionManifest {
    /// Unique extension ID.
    pub id: ExtensionId,
    /// Extension release version (distinct from ABI version).
    pub version: ExtensionVersion,
    /// Required ABI version (`1`).
    pub abi_version: AbiVersion,
    /// Required lowercase hex SHA-256 digest of the Wasm/WAT artifact.
    pub sha256_digest: String,
    /// Explicit capability allowlist (default-deny).
    pub capabilities: BTreeSet<ExtensionCapability>,
    /// Allowed hook points.
    pub hooks: BTreeSet<HookPoint>,
    /// Enforced resource bounds.
    pub limits: ResourceLimits,
    /// Failure handling policy.
    pub failure_policy: FailurePolicy,
}

/// Lifecycle state tracked for every managed extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionLifecycleState {
    /// Manifest parsed from source.
    Discovered,
    /// Manifest and digest validated.
    Validated,
    /// Artifact compiled into a Wasm module.
    Compiled,
    /// Linked and verified ready.
    Ready,
    /// Actively serving traffic.
    Active,
    /// Draining in-flight calls before unload.
    Draining,
    /// Fully unloaded.
    Unloaded,
    /// Explicitly disabled.
    Disabled,
    /// Rejected due to invalid manifest/ABI/digest.
    Rejected,
    /// Failed during compile/link/runtime.
    Failed,
}

/// Engine-neutral request input passed into `on_request_headers`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookInput<'a> {
    /// HTTP method (`"GET"`, `"POST"`, ...).
    pub method: &'a str,
    /// Request path (without sensitive query parameters logged).
    pub path: &'a str,
}

/// Safe decision returned by a guest invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookAction {
    /// Continue processing the request normally.
    Continue,
    /// Reject the request with an explicit HTTP status code (`400..=599`).
    Reject {
        /// Validated HTTP error status code.
        status: u16,
    },
}

/// Complete sanitized outcome returned to the proxy pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookDecision {
    /// Action to take (`Continue` or `Reject`).
    pub action: HookAction,
    /// Validated request header mutations (checked for CRLF & hop-by-hop safety).
    pub set_request_headers: Vec<(String, String)>,
    /// Validated response header mutations (checked for CRLF & hop-by-hop safety).
    pub set_response_headers: Vec<(String, String)>,
}

impl HookDecision {
    /// Creates a plain pass-through [`HookDecision`].
    #[must_use]
    pub const fn pass() -> Self {
        Self {
            action: HookAction::Continue,
            set_request_headers: Vec::new(),
            set_response_headers: Vec::new(),
        }
    }
}
