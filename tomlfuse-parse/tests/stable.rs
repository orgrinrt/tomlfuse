//! The crate builds on stable Rust. The suite runs on whatever toolchain it
//! is given, nightly included, where an unstable feature would build without
//! a word; so this reads the crate's own source and refuses a feature gate,
//! the one way an unstable language or library feature enters a crate.

use std::fs;
use std::path::Path;

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).expect("the source directory reads") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = fs::read_to_string(&path).expect("a source file reads");
            out.push((path.display().to_string(), text));
        }
    }
}

fn gates(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .filter(|l| l.contains("feature(") && (l.starts_with("#!") || l.contains("cfg_attr")))
        .collect()
}

#[test]
fn no_source_file_turns_on_an_unstable_feature() {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 5, "the crate's sources were found");
    for (path, text) in &files {
        assert_eq!(gates(text), Vec::<&str>::new(), "{path} turns on a feature");
    }
}

#[test]
fn the_check_sees_a_feature_gate() {
    assert_eq!(
        gates("#![feature(never_type)]\n"),
        ["#![feature(never_type)]"]
    );
    assert_eq!(
        gates("#![cfg_attr(docsrs, feature(doc_cfg))]\n"),
        ["#![cfg_attr(docsrs, feature(doc_cfg))]"]
    );
    assert!(gates("// #![feature(x)] in a comment\n").is_empty());
}
