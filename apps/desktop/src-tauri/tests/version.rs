//! The app's version is written in one place, the workspace's Cargo.toml.
//! Tauri reads it from there when tauri.conf.json names none, and the
//! frontend's package.json repeats it, since npm wants one.

// Clippy treats only `#[test]` functions as test code; here too, failing
// loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;

/// The version of the desktop crate, inherited from the workspace.
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[test]
fn the_window_takes_its_version_from_cargo() {
    // Read at compile time, so this test is rebuilt when the file changes.
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();

    assert_eq!(config.get("version"), None);
}

#[test]
fn the_frontend_package_carries_the_app_s_version() {
    let package: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
    let lock: Value = serde_json::from_str(include_str!("../../package-lock.json")).unwrap();

    assert_eq!(package["version"], VERSION);
    assert_eq!(lock["version"], VERSION);
    assert_eq!(lock["packages"][""]["version"], VERSION);
}
