//! Sandboxed Wasmtime WebAssembly extension runtime for Taiz (`WP-018`).
//!
//! Enforces default-deny host capabilities, SHA-256 artifact digest verification,
//! versioned ABI v1 negotiation, linear memory caps, instruction fuel budgets,
//! epoch-based deadline interruption, bounded concurrency, atomic LKG reload, and
//! graceful drain — without leaking any `wasmtime` types into public contracts.

pub mod contracts;
pub mod errors;
pub mod host_api;
pub mod manifest;
pub mod metrics;
pub mod runtime;

pub use contracts::{
    AbiVersion, ExtensionCapability, ExtensionId, ExtensionLifecycleState, ExtensionManifest,
    ExtensionVersion, FailurePolicy, HookAction, HookDecision, HookInput, HookPoint,
    ResourceLimits, SUPPORTED_ABI_VERSION,
};
pub use errors::{ExtensionError, ExtensionErrorCode};
pub use host_api::{check_capability, validate_header_mutation};
pub use manifest::{parse_manifest_toml, sha256_hex, verify_artifact_digest};
pub use metrics::{ExtensionMetrics, ExtensionMetricsSnapshot};
pub use runtime::WasmtimeRuntime;
