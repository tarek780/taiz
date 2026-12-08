//! Engine-independent network values: hosts, ports, schemes, and upstream endpoints.
//!
//! All constructors validate syntax only and never perform DNS resolution or
//! network/socket I/O.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::num::NonZeroU16;
use std::str::FromStr;
use std::sync::Arc;

use crate::error::{DomainError, EndpointErrorKind, HostErrorKind, PortErrorKind};

const MAX_DNS_NAME_LEN: usize = 253;
const MAX_DNS_LABEL_LEN: usize = 63;

/// Validated, normalized ASCII DNS hostname (without trailing root dot).
///
/// Normalization rules:
/// - A single trailing dot (`.`) is stripped (`api.example.com.` -> `api.example.com`).
/// - Leading dots, consecutive dots (`..`), and multiple trailing dots (`..`) are rejected.
/// - Normalized to ASCII lowercase (`Api.Example.COM` -> `api.example.com`).
/// - Every label is `1..=63` bytes, starts and ends with ASCII alphanumeric, and
///   contains only ASCII alphanumeric or `-`.
/// - The rightmost label must not be all-numeric (prevents malformed IPv4 like
///   `999.0.0.1` or `127.0.0.1.` from parsing as DNS).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DnsName(Arc<str>);

impl DnsName {
    /// Validates syntax and normalizes a DNS hostname without performing DNS lookup.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        if raw.is_empty() || raw == "." {
            return Err(DomainError::InvalidHost {
                reason: HostErrorKind::Empty,
            });
        }

        let trimmed = raw.strip_suffix('.').unwrap_or(raw);
        if trimmed.is_empty() {
            return Err(DomainError::InvalidHost {
                reason: HostErrorKind::Empty,
            });
        }
        if trimmed.starts_with('.') || trimmed.ends_with('.') || trimmed.contains("..") {
            return Err(DomainError::InvalidHost {
                reason: HostErrorKind::InvalidDots,
            });
        }
        if trimmed.len() > MAX_DNS_NAME_LEN {
            return Err(DomainError::InvalidHost {
                reason: HostErrorKind::TooLong,
            });
        }

        let mut last_label = "";
        for label in trimmed.split('.') {
            if label.is_empty() || label.len() > MAX_DNS_LABEL_LEN {
                return Err(DomainError::InvalidHost {
                    reason: HostErrorKind::InvalidLabelLength,
                });
            }

            let bytes = label.as_bytes();
            if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric()
            {
                return Err(DomainError::InvalidHost {
                    reason: HostErrorKind::InvalidLabelCharacter,
                });
            }
            if !bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
            {
                return Err(DomainError::InvalidHost {
                    reason: HostErrorKind::InvalidLabelCharacter,
                });
            }
            last_label = label;
        }

        if last_label.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DomainError::InvalidHost {
                reason: HostErrorKind::NumericTopLevelLabel,
            });
        }

        let normalized = trimmed.to_ascii_lowercase();
        Ok(Self(Arc::from(normalized)))
    }

    /// Returns the normalized lowercase DNS hostname without trailing dot.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for DnsName {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for DnsName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for DnsName {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Engine-independent host target: IPv4 literal, IPv6 literal, or DNS name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Host {
    /// IPv4 address literal.
    Ipv4(Ipv4Addr),
    /// IPv6 address literal.
    Ipv6(Ipv6Addr),
    /// Normalized DNS hostname.
    Dns(DnsName),
}

impl Host {
    /// Parses an IPv4 literal, unbracketed IPv6 literal, or DNS hostname.
    ///
    /// Performs syntax validation only; never resolves DNS.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        if raw.is_empty() {
            return Err(DomainError::InvalidHost {
                reason: HostErrorKind::Empty,
            });
        }
        if let Ok(ip) = raw.parse::<Ipv4Addr>() {
            return Ok(Self::Ipv4(ip));
        }
        if let Ok(ip) = raw.parse::<Ipv6Addr>() {
            return Ok(Self::Ipv6(ip));
        }
        DnsName::parse(raw).map(Self::Dns)
    }
}

impl From<Ipv4Addr> for Host {
    fn from(addr: Ipv4Addr) -> Self {
        Self::Ipv4(addr)
    }
}

impl From<Ipv6Addr> for Host {
    fn from(addr: Ipv6Addr) -> Self {
        Self::Ipv6(addr)
    }
}

impl From<IpAddr> for Host {
    fn from(addr: IpAddr) -> Self {
        match addr {
            IpAddr::V4(v4) => Self::Ipv4(v4),
            IpAddr::V6(v6) => Self::Ipv6(v6),
        }
    }
}

impl From<DnsName> for Host {
    fn from(name: DnsName) -> Self {
        Self::Dns(name)
    }
}

impl FromStr for Host {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ipv4(addr) => write!(f, "{addr}"),
            Self::Ipv6(addr) => write!(f, "{addr}"),
            Self::Dns(name) => write!(f, "{name}"),
        }
    }
}

/// Validated TCP/HTTP destination port in the inclusive range `1..=65535`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Port(NonZeroU16);

impl Port {
    /// Port `80`.
    pub const HTTP_DEFAULT: Self = Self(NonZeroU16::new(80).expect("80 is non-zero"));
    /// Port `443`.
    pub const HTTPS_DEFAULT: Self = Self(NonZeroU16::new(443).expect("443 is non-zero"));

    /// Constructs a port from `u16`, rejecting `0`.
    pub const fn new(port: u16) -> Result<Self, DomainError> {
        match NonZeroU16::new(port) {
            Some(nz) => Ok(Self(nz)),
            None => Err(DomainError::InvalidPort {
                port: Some(0),
                reason: PortErrorKind::Zero,
            }),
        }
    }

    /// Constructs a port from a validated [`NonZeroU16`].
    #[must_use]
    pub const fn from_non_zero(port: NonZeroU16) -> Self {
        Self(port)
    }

    /// Returns the numeric port value (`1..=65535`).
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0.get()
    }
}

impl From<NonZeroU16> for Port {
    fn from(port: NonZeroU16) -> Self {
        Self(port)
    }
}

impl From<Port> for u16 {
    fn from(port: Port) -> Self {
        port.get()
    }
}

impl TryFrom<u16> for Port {
    type Error = DomainError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl FromStr for Port {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DomainError::InvalidPort {
                port: None,
                reason: PortErrorKind::InvalidSyntaxOrRange,
            });
        }
        let parsed = s.parse::<u16>().map_err(|_| DomainError::InvalidPort {
            port: None,
            reason: PortErrorKind::InvalidSyntaxOrRange,
        })?;
        Self::new(parsed)
    }
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Minimum HTTP scheme distinction for upstream connection intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scheme {
    /// Plaintext HTTP (`http`).
    Http,
    /// HTTP over TLS (`https`).
    Https,
}

impl Scheme {
    /// Returns the canonical lowercase scheme name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }
}

impl fmt::Display for Scheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Validated upstream destination endpoint (`http` or `https`, host, and explicit port).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UpstreamEndpoint {
    scheme: Scheme,
    host: Host,
    port: Port,
}

impl UpstreamEndpoint {
    /// Creates an upstream endpoint from already-validated parts.
    #[must_use]
    pub const fn new(scheme: Scheme, host: Host, port: Port) -> Self {
        Self { scheme, host, port }
    }

    /// Parses an endpoint string in `scheme://host:port` or `scheme://[ipv6]:port` form.
    ///
    /// Scheme matching is ASCII case-insensitive (`http` or `https`). Explicit port is
    /// required; userinfo (`@`), paths, queries, and fragments are rejected.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let Some((raw_scheme, authority)) = raw.split_once("://") else {
            return Err(DomainError::InvalidEndpoint {
                reason: EndpointErrorKind::MissingScheme,
            });
        };

        let scheme = if raw_scheme.eq_ignore_ascii_case("http") {
            Scheme::Http
        } else if raw_scheme.eq_ignore_ascii_case("https") {
            Scheme::Https
        } else {
            return Err(DomainError::InvalidEndpoint {
                reason: EndpointErrorKind::UnsupportedScheme,
            });
        };

        if authority.contains('@') {
            return Err(DomainError::InvalidEndpoint {
                reason: EndpointErrorKind::UnexpectedUserInfo,
            });
        }
        if authority.contains(['/', '?', '#']) {
            return Err(DomainError::InvalidEndpoint {
                reason: EndpointErrorKind::UnexpectedPathOrQuery,
            });
        }

        let (host, port_str) = if let Some(rest) = authority.strip_prefix('[') {
            let Some((ipv6_str, port_part)) = rest.split_once("]:") else {
                return Err(DomainError::InvalidEndpoint {
                    reason: EndpointErrorKind::MalformedIpv6Brackets,
                });
            };
            let ipv6 = ipv6_str
                .parse::<Ipv6Addr>()
                .map_err(|_| DomainError::InvalidEndpoint {
                    reason: EndpointErrorKind::MalformedIpv6Brackets,
                })?;
            (Host::Ipv6(ipv6), port_part)
        } else {
            let Some((host_str, port_str)) = authority.rsplit_once(':') else {
                return Err(DomainError::InvalidEndpoint {
                    reason: EndpointErrorKind::MissingPort,
                });
            };
            if host_str.contains(':') {
                return Err(DomainError::InvalidEndpoint {
                    reason: EndpointErrorKind::MalformedIpv6Brackets,
                });
            }
            (Host::parse(host_str)?, port_str)
        };

        let port = Port::from_str(port_str)?;
        Ok(Self::new(scheme, host, port))
    }

    /// Returns the upstream connection scheme intent.
    #[must_use]
    pub const fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// Returns the destination host.
    #[must_use]
    pub const fn host(&self) -> &Host {
        &self.host
    }

    /// Returns the destination port.
    #[must_use]
    pub const fn port(&self) -> Port {
        self.port
    }
}

impl FromStr for UpstreamEndpoint {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for UpstreamEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.host {
            Host::Ipv6(addr) => write!(f, "{}://[{addr}]:{}", self.scheme, self.port),
            Host::Ipv4(_) | Host::Dns(_) => {
                write!(f, "{}://{}:{}", self.scheme, self.host, self.port)
            }
        }
    }
}
