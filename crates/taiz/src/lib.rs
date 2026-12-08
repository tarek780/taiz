//! Minimal workspace foundation crate for the `taiz` proxy runtime.
//!
//! Engine abstractions, runtime lifecycle, and proxy behavior are deferred
//! to subsequent work packages.

pub use taiz_domain as domain;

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
