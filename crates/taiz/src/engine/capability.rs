//! Capability model and deterministic compatibility negotiation (`capabilities-v1`).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::engine::error::{CapabilityFailureReason, CapabilityMismatch, EngineError};

/// Initial roadmap baseline capability identifiers.
///
/// Reporting a capability here does not imply the first adapter supports it;
/// each adapter reports what its actual build and configuration provide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Capability {
    /// HTTP/1.1 client/upstream proxying.
    Http11,
    /// HTTP/2 client/upstream proxying.
    Http2,
    /// HTTP/3 client/upstream proxying.
    Http3,
    /// TLS termination on inbound listeners.
    TlsTermination,
    /// TLS SNI/stream passthrough.
    TlsPassthrough,
    /// Raw TCP stream proxying.
    TcpProxy,
    /// Raw UDP datagram proxying.
    UdpProxy,
    /// Graceful shutdown and connection draining support.
    GracefulShutdown,
    /// Runtime snapshot replacement without process restart.
    RuntimeSnapshotReplacement,
    /// Dynamic listener reconfiguration.
    ListenerReconfiguration,
}

impl Capability {
    /// Deterministic slice of all baseline capabilities defined in `capabilities-v1`.
    pub const ALL: &'static [Self] = &[
        Self::Http11,
        Self::Http2,
        Self::Http3,
        Self::TlsTermination,
        Self::TlsPassthrough,
        Self::TcpProxy,
        Self::UdpProxy,
        Self::GracefulShutdown,
        Self::RuntimeSnapshotReplacement,
        Self::ListenerReconfiguration,
    ];

    /// Returns the stable machine-readable capability name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http11 => "http/1.1",
            Self::Http2 => "http/2",
            Self::Http3 => "http/3",
            Self::TlsTermination => "tls-termination",
            Self::TlsPassthrough => "tls-passthrough",
            Self::TcpProxy => "tcp-proxy",
            Self::UdpProxy => "udp-proxy",
            Self::GracefulShutdown => "graceful-shutdown",
            Self::RuntimeSnapshotReplacement => "runtime-snapshot-replacement",
            Self::ListenerReconfiguration => "listener-reconfiguration",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed, machine-readable constraint governing conditional capability support.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum CapabilityCondition {
    /// Requires TLS server credentials to be configured.
    RequiresTlsCredentials,
    /// Requires TLS termination to be enabled (for example, HTTP/2 over TLS ALPN).
    RequiresTlsEnabled,
    /// Requires explicit cleartext HTTP/2 (h2c) opt-in.
    RequiresCleartextHttp2OptIn,
    /// Requires Linux host platform support.
    RequiresLinuxPlatform,
    /// Requires host permission for controlled process replacement.
    RequiresProcessReplacementSupport,
}

impl CapabilityCondition {
    /// Deterministically evaluates this condition against a startup [`CapabilityContext`].
    #[must_use]
    pub const fn is_satisfied_by(self, context: &CapabilityContext) -> bool {
        match self {
            Self::RequiresTlsCredentials => context.tls_credentials_configured,
            Self::RequiresTlsEnabled => context.tls_enabled,
            Self::RequiresCleartextHttp2OptIn => context.cleartext_http2_enabled,
            Self::RequiresLinuxPlatform => context.linux_platform,
            Self::RequiresProcessReplacementSupport => context.process_replacement_supported,
        }
    }

    /// Returns a stable machine-readable condition name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequiresTlsCredentials => "requires-tls-credentials",
            Self::RequiresTlsEnabled => "requires-tls-enabled",
            Self::RequiresCleartextHttp2OptIn => "requires-cleartext-http2-opt-in",
            Self::RequiresLinuxPlatform => "requires-linux-platform",
            Self::RequiresProcessReplacementSupport => "requires-process-replacement-support",
        }
    }
}

impl fmt::Display for CapabilityCondition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Startup context evaluated against [`CapabilityCondition`] constraints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CapabilityContext {
    /// Whether TLS certificate/key credentials are supplied.
    pub tls_credentials_configured: bool,
    /// Whether TLS termination is enabled.
    pub tls_enabled: bool,
    /// Whether cleartext HTTP/2 (h2c) is explicitly opted into.
    pub cleartext_http2_enabled: bool,
    /// Whether the target platform is Linux.
    pub linux_platform: bool,
    /// Whether controlled process replacement / restart is supported by the host.
    pub process_replacement_supported: bool,
}

impl CapabilityContext {
    /// Builds a default context pre-populating `linux_platform` from the compiled target OS.
    #[must_use]
    pub const fn for_current_platform() -> Self {
        Self {
            tls_credentials_configured: false,
            tls_enabled: false,
            cleartext_http2_enabled: false,
            linux_platform: cfg!(target_os = "linux"),
            process_replacement_supported: false,
        }
    }
}

/// Adapter-reported support level for a single [`Capability`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilitySupport {
    /// Unconditionally supported in this adapter build and configuration.
    Supported,
    /// Unsupported in this adapter build or configuration.
    Unsupported,
    /// Supported only when `condition` is satisfied by the supplied [`CapabilityContext`].
    Conditional {
        /// Typed constraint evaluated deterministically during negotiation.
        condition: CapabilityCondition,
        /// Optional human-readable diagnostic explanation.
        note: Option<Arc<str>>,
    },
}

impl CapabilitySupport {
    /// Convenience constructor for a conditional capability with an optional diagnostic note.
    #[must_use]
    pub fn conditional(condition: CapabilityCondition, note: Option<&str>) -> Self {
        Self::Conditional {
            condition,
            note: note.map(Arc::from),
        }
    }
}

/// Deterministic capability matrix advertised by a [`crate::engine::ProxyEngine`].
///
/// Any baseline capability not explicitly configured defaults to [`CapabilitySupport::Unsupported`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitySet {
    entries: BTreeMap<Capability, CapabilitySupport>,
}

impl CapabilitySet {
    /// Creates a capability set with all baseline capabilities marked [`CapabilitySupport::Unsupported`].
    #[must_use]
    pub fn new() -> Self {
        let mut entries = BTreeMap::new();
        for &capability in Capability::ALL {
            entries.insert(capability, CapabilitySupport::Unsupported);
        }
        Self { entries }
    }

    /// Builder method setting support for `capability`.
    #[must_use]
    pub fn with(mut self, capability: Capability, support: CapabilitySupport) -> Self {
        self.entries.insert(capability, support);
        self
    }

    /// Sets or updates support for `capability`.
    pub fn set(&mut self, capability: Capability, support: CapabilitySupport) {
        self.entries.insert(capability, support);
    }

    /// Returns the support level for `capability`.
    #[must_use]
    pub fn get(&self, capability: Capability) -> &CapabilitySupport {
        self.entries
            .get(&capability)
            .unwrap_or(&CapabilitySupport::Unsupported)
    }

    /// Iterates over all capabilities in deterministic [`Capability`] order.
    pub fn iter(&self) -> impl Iterator<Item = (Capability, &CapabilitySupport)> {
        self.entries.iter().map(|(&cap, support)| (cap, support))
    }
}

impl Default for CapabilitySet {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether a requested capability is mandatory for startup or optional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RequirementLevel {
    /// Optional capability; unavailability does not block startup.
    Optional,
    /// Mandatory capability; unavailability or unmet condition blocks startup.
    Required,
}

/// Single capability requirement requested before engine startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CapabilityRequirement {
    /// Capability being requested.
    pub capability: Capability,
    /// Whether this capability is required or optional.
    pub level: RequirementLevel,
}

impl CapabilityRequirement {
    /// Constructs a required capability request.
    #[must_use]
    pub const fn required(capability: Capability) -> Self {
        Self {
            capability,
            level: RequirementLevel::Required,
        }
    }

    /// Constructs an optional capability request.
    #[must_use]
    pub const fn optional(capability: Capability) -> Self {
        Self {
            capability,
            level: RequirementLevel::Optional,
        }
    }
}

/// Effective outcome for a single requested capability after negotiation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapabilityNegotiationStatus {
    /// Requested capability is supported and available under the supplied context.
    Available,
    /// Optional capability is unavailable and will remain disabled.
    OptionalUnavailable,
}

/// Successful, deterministic result of capability negotiation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NegotiatedCapabilities {
    outcomes: BTreeMap<Capability, CapabilityNegotiationStatus>,
}

impl NegotiatedCapabilities {
    /// Returns the negotiated status for `capability`, if it was requested.
    #[must_use]
    pub fn status(&self, capability: Capability) -> Option<CapabilityNegotiationStatus> {
        self.outcomes.get(&capability).copied()
    }

    /// Iterates over negotiated outcomes in deterministic [`Capability`] order.
    pub fn iter(&self) -> impl Iterator<Item = (Capability, CapabilityNegotiationStatus)> + '_ {
        self.outcomes.iter().map(|(&cap, &status)| (cap, status))
    }
}

/// Deterministically validates `requirements` against `advertised` capabilities and `context`.
///
/// Rules:
/// - Duplicate requirements for the same capability merge with `Required` taking precedence
///   over `Optional`, independent of insertion order.
/// - Evaluation iterates in deterministic [`Capability`] order.
/// - If any required capability fails, all unmet required capabilities are returned in
///   deterministic [`Capability`] order inside [`EngineError::IncompatibleCapabilities`].
pub fn negotiate_capabilities<'a>(
    advertised: &CapabilitySet,
    requirements: impl IntoIterator<Item = &'a CapabilityRequirement>,
    context: &CapabilityContext,
) -> Result<NegotiatedCapabilities, EngineError> {
    let mut merged: BTreeMap<Capability, RequirementLevel> = BTreeMap::new();
    for req in requirements {
        merged
            .entry(req.capability)
            .and_modify(|existing| {
                if req.level == RequirementLevel::Required {
                    *existing = RequirementLevel::Required;
                }
            })
            .or_insert(req.level);
    }

    let mut mismatches = Vec::new();
    let mut outcomes = BTreeMap::new();

    for (capability, level) in merged {
        match advertised.get(capability) {
            CapabilitySupport::Supported => {
                outcomes.insert(capability, CapabilityNegotiationStatus::Available);
            }
            CapabilitySupport::Unsupported => match level {
                RequirementLevel::Required => mismatches.push(CapabilityMismatch::new(
                    capability,
                    CapabilityFailureReason::Unsupported,
                )),
                RequirementLevel::Optional => {
                    outcomes.insert(capability, CapabilityNegotiationStatus::OptionalUnavailable);
                }
            },
            CapabilitySupport::Conditional { condition, note } => {
                if condition.is_satisfied_by(context) {
                    outcomes.insert(capability, CapabilityNegotiationStatus::Available);
                } else {
                    match level {
                        RequirementLevel::Required => mismatches.push(CapabilityMismatch::new(
                            capability,
                            CapabilityFailureReason::UnmetCondition {
                                condition: *condition,
                                note: note.clone(),
                            },
                        )),
                        RequirementLevel::Optional => {
                            outcomes.insert(
                                capability,
                                CapabilityNegotiationStatus::OptionalUnavailable,
                            );
                        }
                    }
                }
            }
        }
    }

    if !mismatches.is_empty() {
        return Err(EngineError::IncompatibleCapabilities { mismatches });
    }

    Ok(NegotiatedCapabilities { outcomes })
}
