//! The toml-test run in `toml_test.rs` notices a broken reader.
//!
//! A suite that passes says nothing until it has been seen to fail. So each
//! test here builds the reader again with one fault put in on purpose and
//! runs that suite against it, and the run has to fail and count failing
//! cases. The faults:
//!
//! - `duplicate_key`: a key given a value twice in one table is taken again
//!   instead of refused, which only the invalid cases can see.
//! - `newline_escape`: `\n` decodes as `N`, which only a comparison of the
//!   decoded values can see, so this shows the valid cases are compared by
//!   value and not only read.
//!
//! A fault is switched on only by `--cfg tomlfuse_parse_fault="<name>"` in
//! the rustflags of that build, which nothing but this file passes. It is no
//! cargo feature, so no dependency can turn it on, and a build without the
//! flag has no fault path compiled in. Each faulty build goes to a target
//! directory of its own, so it neither fights the outer `cargo test` for the
//! build lock nor overwrites the artifacts it is running from.

use std::path::Path;
use std::process::Command;

/// One spec version's line of the run: valid passed and listed, invalid
/// refused and listed.
#[derive(Debug, PartialEq)]
struct Total {
    version: String,
    valid:   (usize, usize),
    invalid: (usize, usize),
}

impl Total {
    fn failing(&self) -> usize {
        (self.valid.1 - self.valid.0) + (self.invalid.1 - self.invalid.0)
    }
}

fn ratio(s: &str) -> (usize, usize) {
    let (a, b) = s.split_once('/').expect("a count reads passed/listed");
    (
        a.parse().expect("a passed count"),
        b.parse().expect("a listed count"),
    )
}

/// `TOTAL 1.0.0: valid 208/208 passed, invalid 501/501 refused`.
fn total(line: &str) -> Option<Total> {
    let rest = line.strip_prefix("TOTAL ")?;
    let (version, rest) = rest.split_once(": valid ")?;
    let (valid, rest) = rest.split_once(" passed, invalid ")?;
    let invalid = rest.strip_suffix(" refused")?;
    Some(Total {
        version: version.to_string(),
        valid:   ratio(valid),
        invalid: ratio(invalid),
    })
}

/// Runs the toml-test suite against a reader built with `fault`; gives
/// whether it passed, its totals and everything it printed.
fn run_with(fault: &str) -> (bool, Vec<Total>, String) {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("the tmp directory sits under the target directory")
        .join("broken-on-purpose")
        .join(fault);
    let output = Command::new(env!("CARGO"))
        .args([
            "test",
            "--quiet",
            "--manifest-path",
            concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
            "--test",
            "toml_test",
            "--",
            "--exact",
            "every_case_of_every_version",
            "--nocapture",
        ])
        .env("CARGO_TARGET_DIR", &target)
        .env(
            "CARGO_ENCODED_RUSTFLAGS",
            format!("--cfg\x1ftomlfuse_parse_fault=\"{fault}\""),
        )
        .env_remove("RUSTFLAGS")
        .output()
        .expect("cargo runs");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let totals = printed.lines().filter_map(total).collect();
    (output.status.success(), totals, printed)
}

/// The run against `fault` failed, and counted failing cases where the
/// fault can be seen.
fn assert_noticed(fault: &str, seen_by_valid: bool) {
    let (passed, totals, printed) = run_with(fault);
    for t in &totals {
        println!("{fault}: {t:?}");
    }
    assert!(
        !passed,
        "the suite passed with `{fault}` in the reader:\n{printed}"
    );
    let versions: Vec<&str> = totals.iter().map(|t| t.version.as_str()).collect();
    assert_eq!(
        versions,
        ["1.0.0", "1.1.0"],
        "the faulty run did not report every version:\n{printed}"
    );
    for t in &totals {
        assert!(t.failing() > 0, "no failing case under {fault}: {t:?}");
        let (valid, invalid) = (t.valid.1 - t.valid.0, t.invalid.1 - t.invalid.0);
        if seen_by_valid {
            assert!(valid > 0, "{fault} turned no valid case red: {t:?}");
        } else {
            assert!(invalid > 0, "{fault} turned no invalid case red: {t:?}");
        }
    }
}

#[test]
fn a_duplicate_key_taken_again_is_noticed() {
    assert_noticed("duplicate_key", false);
}

#[test]
fn a_misdecoded_newline_escape_is_noticed() {
    assert_noticed("newline_escape", true);
}

#[test]
fn a_total_line_reads_back() {
    assert_eq!(
        total("TOTAL 1.1.0: valid 212/218 passed, invalid 494/494 refused"),
        Some(Total {
            version: "1.1.0".into(),
            valid:   (212, 218),
            invalid: (494, 494),
        })
    );
    assert_eq!(total("NODES 1.1.0: most filled 42"), None);
}
