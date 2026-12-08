//! Minimal binary entrypoint for the `taiz` workspace foundation.

use taiz::{crate_version, project_name};

fn main() {
    println!("{} {}", project_name(), crate_version());
}
