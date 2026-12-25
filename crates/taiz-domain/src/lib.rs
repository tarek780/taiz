//! Engine-independent domain models and validation contracts (`domain-v1`).
//!
//! This crate intentionally excludes Pingora, Tokio, Hyper, sockets, TLS,
//! configuration parsing, DNS lookups, and routing/load-balancing execution.

pub mod error;
pub mod generation;
pub mod id;
pub mod network;
pub mod route;
pub mod snapshot;
pub mod upstream;

pub use error::{
    DomainError, DomainErrorCode, EndpointErrorKind, HostErrorKind, IdentifierErrorKind,
    IdentifierKind, PortErrorKind, RouteErrorKind,
};
pub use generation::RuntimeGeneration;
pub use id::{BackendId, ListenerId, RouteId, UpstreamGroupId};
pub use network::{DnsName, Host, Port, Scheme, UpstreamEndpoint};
pub use route::{HttpMethod, PathPrefix, Route};
pub use snapshot::DomainSnapshot;
pub use upstream::{Backend, BackendCandidate, UpstreamCandidates, UpstreamGroup};
