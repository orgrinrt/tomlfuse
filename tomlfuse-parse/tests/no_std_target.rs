//! This crate builds for a target that has no `std` at all.
//!
//! `#![no_std]` on the crate says it does not ask for `std`; building on the
//! host proves nothing, because `std` is there to be reached anyway. So a
//! consumer crate is written out that reads a document through this one, and
//! it is built for `thumbv7em-none-eabihf`, which ships `core` and nothing
//! else. The consumer monomorphises `parse` with a visitor of its own, so the
//! generic code is built for that target too, not only the parts that are
//! compiled ahead.
//!
//! The control is the same consumer naming `std`, which has to fail. If it
//! builds, the target has a `std` after all and the first case proves nothing.
//! The target is listed in `rust-toolchain.toml`, so rustup installs it.

use std::fs;
use std::path::Path;
use std::process::Command;

const TARGET: &str = "thumbv7em-none-eabihf";

/// Reads a document with a visitor of its own, allocating nothing.
const CONSUMER: &str = r#"#![no_std]

use tomlfuse_parse::{parse, Node, Options, Scalar, Version, Visitor};

struct Sum(i64);

impl<'s> Visitor<'s> for Sum {
    type Error = ();

    fn scalar(&mut self, value: Scalar<'s>) -> Result<(), ()> {
        match value {
            Scalar::Integer(n) => {
                self.0 += n;
                Ok(())
            },
            Scalar::String(s) if s.as_borrowed().is_none() => Err(()),
            _ => Ok(()),
        }
    }
}

pub fn sum(text: &[u8]) -> Option<i64> {
    let mut nodes = [Node::EMPTY; 32];
    let mut sum = Sum(0);
    parse(text, Options::new(Version::V1_1_0), &mut nodes, &mut sum).ok()?;
    Some(sum.0)
}
"#;

/// Writes the consumer and builds it for the target; gives whether it built
/// and what cargo said.
fn builds(name: &str, body: &str) -> (bool, String) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("the tmp directory sits under the target directory")
        .join("no-std-target")
        .join(name);
    fs::create_dir_all(root.join("src")).expect("the consumer directory");
    fs::write(
        root.join("Cargo.toml"),
        format!(
            r#"[package]
name = "{name}"
version = "0.0.0"
edition = "2021"

[dependencies.tomlfuse-parse]
path = "{crate_dir}"

[workspace]
"#,
            crate_dir = env!("CARGO_MANIFEST_DIR"),
        ),
    )
    .expect("the consumer manifest");
    fs::write(root.join("src/lib.rs"), body).expect("the consumer source");
    let output = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "--target", TARGET])
        .current_dir(&root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("cargo runs");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn a_consumer_builds_for_a_target_with_no_std() {
    let (ok, stderr) = builds("parse_no_std", CONSUMER);
    assert!(ok, "the consumer failed to build for {TARGET}:\n{stderr}");
}

#[test]
fn the_target_really_has_no_std() {
    let body = format!("{CONSUMER}\nextern crate std;\n");
    let (ok, stderr) = builds("parse_no_std_control", &body);
    assert!(
        !ok,
        "the control named `std` and built for {TARGET}, so the target has a `std` and the \
         other case proves nothing"
    );
    assert!(
        stderr.contains("can't find crate for `std`"),
        "the control failed for some reason other than `std` being absent:\n{stderr}"
    );
}
