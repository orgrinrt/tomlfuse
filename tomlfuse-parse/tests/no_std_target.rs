//! This crate builds and links into a program for a target that has neither
//! `std` nor an allocator.
//!
//! `#![no_std]` on the crate says it does not ask for `std`; building on the
//! host proves nothing, because `std` is there to be reached anyway. And
//! `thumbv7em-none-eabihf` ships `core` and `alloc`, so a library that took
//! `alloc` would still build for it. So a consumer program is written out, a
//! `#![no_std]`, `#![no_main]` binary with its own panic handler and no global
//! allocator, that reads a document through this crate, and it is built and
//! linked for that target. A program with `alloc` in its graph and no
//! allocator does not link, so this one linking says nothing in the graph
//! allocates. The consumer monomorphises `parse` with a visitor of its own, so
//! the generic code is built for that target too.
//!
//! Two controls: the same program naming `std`, and the same program taking a
//! `Vec` from `alloc`. Each has to fail, the first for `std` being absent and
//! the second for having no allocator; if either builds, the first case proves
//! nothing. The target is listed in `rust-toolchain.toml`, so rustup installs
//! it.

use std::fs;
use std::path::Path;
use std::process::Command;

const TARGET: &str = "thumbv7em-none-eabihf";

/// Reads a document with a visitor of its own, allocating nothing.
const CONSUMER: &str = r#"#![no_std]
#![no_main]

use tomlfuse_parse::{nodes_for, parse, Node, Options, Scalar, Version, Visitor};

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

const TEXT: &[u8] = b"a = 1\n[t]\nb = [2, 3]\nc = { d = 4 }\n";

fn sum(text: &[u8]) -> Option<i64> {
    let mut nodes = [Node::EMPTY; nodes_for(TEXT.len())];
    let mut sum = Sum(0);
    let doc = parse(text, Options::new(Version::V1_1_0), &mut nodes, &mut sum).ok()?;
    let _ = doc.get(["t", "c", "d"])?.scalar()?;
    Some(sum.0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {}
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let got = sum(core::hint::black_box(TEXT));
    core::hint::black_box(got);
    loop {}
}
"#;

/// Writes the consumer and builds it for the target; gives whether it built
/// and what cargo said.
fn builds(name: &str, body: &str) -> (bool, String) {
    built_with(name, body, None)
}

/// As [`builds`], with the library built with `fault` put in where one is
/// given.
fn built_with(name: &str, body: &str, fault: Option<&str>) -> (bool, String) {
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
    fs::write(root.join("src/main.rs"), body).expect("the consumer source");
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .args(["build", "--quiet", "--target", TARGET])
        .current_dir(&root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS");
    if let Some(fault) = fault {
        // the flag reaches every crate of the build, this one among them
        cargo.env(
            "CARGO_ENCODED_RUSTFLAGS",
            format!("--cfg\x1ftomlfuse_parse_fault=\"{fault}\""),
        );
    }
    let output = cargo.output().expect("cargo runs");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn a_program_builds_and_links_for_a_target_with_no_std_and_no_allocator() {
    let (ok, stderr) = builds("parse_no_std", CONSUMER);
    assert!(
        ok,
        "the program failed to build or link for {TARGET}:\n{stderr}"
    );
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

#[test]
fn a_program_that_takes_alloc_does_not_link_without_an_allocator() {
    let body = CONSUMER.replace(
        "    core::hint::black_box(got);\n",
        "    core::hint::black_box(got);\n    let v: alloc::vec::Vec<u8> = alloc::vec::Vec::with_capacity(core::hint::black_box(8));\n    core::hint::black_box(v);\n",
    ) + "\nextern crate alloc;\n";
    assert_ne!(body, CONSUMER, "the control's edit found its place");
    let (ok, stderr) = builds("parse_no_std_alloc_control", &body);
    assert!(
        !ok,
        "the control took `alloc` and linked for {TARGET} with no allocator, so linking \
         proves nothing about allocation"
    );
    assert!(
        stderr.contains("no global memory allocator found"),
        "the control failed for some reason other than having no allocator:\n{stderr}"
    );
}

#[test]
fn the_library_taking_alloc_does_not_link_for_the_target() {
    // the failure this file guards against, put into the library itself: the
    // same consumer as above, which takes nothing of `alloc`, no longer links
    let (ok, stderr) = built_with("parse_no_std_alloc_fault", CONSUMER, Some("alloc"));
    assert!(
        !ok,
        "the library took `alloc` and the consumer still linked for {TARGET}"
    );
    assert!(
        stderr.contains("no global memory allocator found"),
        "the build failed for some reason other than the library's allocation:\n{stderr}"
    );
}
