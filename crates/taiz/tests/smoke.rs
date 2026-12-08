//! Minimal smoke tests proving the `taiz` library and binary build and run.

use std::error::Error;
use std::process::Command;

#[test]
fn library_smoke_check() {
    assert_eq!(taiz::project_name(), "taiz");
    assert!(!taiz::crate_version().is_empty());
}

#[test]
fn binary_smoke_check() -> Result<(), Box<dyn Error>> {
    let output = Command::new(env!("CARGO_BIN_EXE_taiz")).output()?;
    assert!(
        output.status.success(),
        "taiz binary exited with status {}",
        output.status
    );

    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.starts_with("taiz "),
        "unexpected binary output: {stdout:?}"
    );

    Ok(())
}
