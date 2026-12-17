//! What `cargo metadata` says of this crate's dependencies, for the tests
//! that keep this crate's lists in step with the llama.cpp it is built
//! with.

use std::path::PathBuf;
use std::process::Command;

/// The entry of `cargo metadata` for the package `name`, which this crate
/// is built with.
fn package(name: &str) -> serde_json::Value {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--offline"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"] == name)
        .unwrap_or_else(|| panic!("{name} is not among the dependencies"))
        .clone()
}

/// The folder of the package `name`'s sources.
pub(crate) fn folder(name: &str) -> PathBuf {
    let manifest = PathBuf::from(package(name)["manifest_path"].as_str().unwrap());
    manifest.parent().unwrap().to_owned()
}

/// The version of the package `name`, such as "0.1.161".
pub(crate) fn version(name: &str) -> String {
    package(name)["version"].as_str().unwrap().to_owned()
}
