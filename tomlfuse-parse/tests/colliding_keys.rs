//! Two names with the same hash are told apart by the names themselves: both
//! are kept and found, neither is taken for a duplicate of the other, and a
//! real duplicate of either is still refused.

use tomlfuse_parse::{nodes_for, parse, ErrorKind, Node, Options, Version};

/// The crate's key hash, 32-bit FNV-1a over the decoded name's bytes, written
/// out here so the test can find two names it sends to one place.
fn fnv1a(name: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for b in name.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Two distinct bare keys with one hash, found by the birthday bound among
/// short names.
fn a_colliding_pair() -> (String, String) {
    let mut seen = std::collections::HashMap::new();
    for i in 0u32 .. {
        let name = format!("k{i}");
        if let Some(other) = seen.insert(fnv1a(&name), name.clone()) {
            return (other, name);
        }
    }
    unreachable!()
}

fn read(text: &str) -> Result<Vec<(String, String)>, ErrorKind<core::convert::Infallible>> {
    let mut nodes = vec![Node::EMPTY; nodes_for(text.len())];
    let doc = parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut nodes[..],
        &mut (),
    )
    .map_err(|e| e.kind)?;
    Ok(doc
        .root()
        .children()
        .map(|e| {
            (
                e.key().expect("a key").raw().to_string(),
                e.value_text().expect("a value").to_string(),
            )
        })
        .collect())
}

#[test]
fn two_names_of_one_hash_are_both_kept_and_found() {
    let (a, b) = a_colliding_pair();
    assert_eq!(fnv1a(&a), fnv1a(&b), "{a} and {b} collide");
    let text = format!("{a} = 1\n{b} = 2\n");
    assert_eq!(
        read(&text),
        Ok(vec![(a.clone(), "1".into()), (b.clone(), "2".into())])
    );
    let mut nodes = vec![Node::EMPTY; nodes_for(text.len())];
    let doc = parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut nodes[..],
        &mut (),
    )
    .unwrap();
    assert_eq!(
        doc.get([a.as_str()]).and_then(|e| e.value_text()),
        Some("1")
    );
    assert_eq!(
        doc.get([b.as_str()]).and_then(|e| e.value_text()),
        Some("2")
    );
}

#[test]
fn a_duplicate_of_a_colliding_name_is_still_refused() {
    let (a, b) = a_colliding_pair();
    for text in [format!("{a} = 1\n{b} = 2\n{a} = 3\n"), format!("{a} = 1\n{b} = 2\n{b} = 3\n")] {
        assert_eq!(read(&text), Err(ErrorKind::DuplicateKey), "{text}");
    }
}

/// The pair above collides only while this file's hash is the crate's. So the
/// test is run again on a build whose fault takes two names of one hash for
/// one name, and has to fail there: were the hashes apart, the pair would not
/// collide in the crate, the tie would never be settled by the names, and the
/// faulty build would pass.
#[test]
fn the_pair_meets_the_tie_in_the_crate() {
    let target = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("the tmp directory sits under the target directory")
        .join("broken-on-purpose")
        .join("hash_tie");
    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "test",
            "--quiet",
            "--manifest-path",
            concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
            "--test",
            "colliding_keys",
            "--",
            "--exact",
            "two_names_of_one_hash_are_both_kept_and_found",
        ])
        .env("CARGO_TARGET_DIR", &target)
        .env(
            "CARGO_ENCODED_RUSTFLAGS",
            "--cfg\x1ftomlfuse_parse_fault=\"hash_tie\"",
        )
        .env_remove("RUSTFLAGS")
        .output()
        .expect("cargo runs");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success(),
        "the colliding pair passed with `hash_tie` in the crate:\n{printed}"
    );
    assert!(
        printed.contains("DuplicateKey"),
        "the faulty build failed, but not by refusing the pair:\n{printed}"
    );
}
