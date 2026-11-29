//! The crate builds on the oldest Rust its `rust-version` names, which is a
//! stable release, so neither an unstable feature nor an API stabilised after
//! it can enter unseen. The suite itself runs on whatever toolchain it is
//! given, nightly included, so this builds the library again with the
//! toolchain the manifest names, through `rustup`.
//!
//! That toolchain has to be installed: `rustup toolchain install <version>
//! --profile minimal`. Where it is not, the test fails and says so, since a
//! check that cannot run has not checked anything.

use std::fs;
use std::path::Path;
use std::process::Command;

/// The `rust-version` of this crate's manifest.
fn rust_version() -> String {
    let manifest = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .expect("the manifest reads");
    let (_, rest) = manifest
        .split_once("\nrust-version = \"")
        .expect("the manifest names a rust-version");
    rest.split_once('"').expect("a closed value").0.to_string()
}

/// Builds the library with the toolchain `rust-version` names, with `fault`
/// put in where one is given; answers whether it built, and what it said.
fn build(fault: Option<&str>) -> (bool, String) {
    let version = rust_version();
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("msrv")
        .join(fault.unwrap_or("none"));
    let mut cargo = Command::new("rustup");
    cargo
        .args(["run", &version, "cargo", "build", "--lib", "--quiet"])
        .arg("--manifest-path")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", target)
        .env_remove("RUSTUP_TOOLCHAIN")
        .env_remove("RUSTC")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS");
    if let Some(fault) = fault {
        cargo.env(
            "CARGO_ENCODED_RUSTFLAGS",
            format!("--cfg\x1ftomlfuse_parse_fault=\"{fault}\""),
        );
    }
    let output = cargo.output().expect("rustup runs");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        !stderr.contains("is not installed"),
        "the toolchain {version} the manifest names is not installed; install it with \
         `rustup toolchain install {version} --profile minimal`:\n{stderr}"
    );
    (output.status.success(), stderr)
}

#[test]
fn the_library_builds_on_the_rust_version_it_names() {
    let (ok, stderr) = build(None);
    assert!(
        ok,
        "the library does not build on {}:\n{stderr}",
        rust_version()
    );
}

#[test]
fn the_control_a_feature_gate_does_not_build_on_it() {
    let (ok, stderr) = build(Some("feature_gate"));
    assert!(
        !ok,
        "a crate with a feature gate built on {}",
        rust_version()
    );
    assert!(
        stderr.contains("E0554"),
        "the build failed for some reason other than the feature gate:\n{stderr}"
    );
}
