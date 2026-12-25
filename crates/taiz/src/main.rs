//! Composition-root binary entrypoint for the `taiz` proxy runtime.
//!
//! Uses `anyhow::Result` strictly at the application boundary and initializes
//! local observability through `taiz::observability` (no remote collector required).

use taiz::observability::{OtelBoundaryConfig, try_init_local_subscriber};
use taiz::{crate_version, project_name};

fn main() -> anyhow::Result<()> {
    let obs_cfg = OtelBoundaryConfig::default();
    obs_cfg.validate()?;
    let _ = try_init_local_subscriber("info");

    tracing::info!(
        project = project_name(),
        version = crate_version(),
        "taiz composition root initialized"
    );

    println!("{} {}", project_name(), crate_version());
    Ok(())
}
