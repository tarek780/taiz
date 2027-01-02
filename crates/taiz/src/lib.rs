//! Product-owned composition root and proxy runtime foundation for `taiz`.
//!
//! Exports domain contracts (`domain`), bounded observability foundation (`observability`),
//! engine-neutral load balancing (`lb`), engine-neutral resilience (`resilience`),
//! routing (`routing`), runtime snapshot lifecycle (`runtime`), HTTP pipeline (`pipeline`),
//! and engine adapters (`engine`).

pub use taiz_cache as cache;
pub use taiz_config as config;
pub use taiz_domain as domain;
#[cfg(feature = "wasmtime")]
pub use taiz_extensions_wasmtime as extensions;
pub use taiz_lb as lb;
pub use taiz_network as network;
pub use taiz_observability as observability;

pub mod engine;
#[cfg(feature = "http3")]
pub mod http3_bridge;
pub mod pipeline;
#[path = "resilience_bridge.rs"]
pub mod resilience;
pub mod routing;
pub mod runtime;

/// Returns the canonical project name.
#[must_use]
pub const fn project_name() -> &'static str {
    "taiz"
}

/// Returns the crate version declared in `Cargo.toml`.
#[must_use]
pub const fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::{crate_version, project_name};

    #[test]
    fn foundation_metadata_is_populated() {
        assert_eq!(project_name(), "taiz");
        assert!(!crate_version().is_empty());
    }
}
