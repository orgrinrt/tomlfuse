//! The duplicate checks cost a number of key comparisons logarithmic in a
//! table's size per key, whatever the keys are, so a document of many keys in
//! one table reads in time near its length. Counted, not timed: the reader
//! says how many comparisons it made, and the bound is asserted on that.

use std::fmt::Write;

use tomlfuse_parse::{nodes_for, parse, Node, Options, Version};

/// The comparisons a read of `text` made, and how many keys it holds.
fn comparisons(text: &str) -> u64 {
    let mut nodes = vec![Node::EMPTY; nodes_for(text.len())];
    let doc = parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut nodes[..],
        &mut (),
    )
    .expect("reads");
    doc.test_hook_key_comparisons()
}

/// The bound for `n` keys in one table: each key's lookup and its insertion
/// walk at most the tree's height, `2 log2(n + 1)`.
fn bound(n: u64) -> u64 {
    let height = 2 * (64 - (n + 1).leading_zeros()) as u64;
    n * 2 * height
}

fn keys(n: usize, name: impl Fn(usize) -> String) -> String {
    let mut text = String::new();
    for i in 0 .. n {
        writeln!(text, "{} = 1", name(i)).expect("writes");
    }
    text
}

const N: usize = 80_000;

#[test]
fn many_keys_in_the_root_cost_logarithmic_comparisons_each() {
    for (what, text) in [
        ("rising", keys(N, |i| format!("k{i:06}"))),
        ("falling", keys(N, |i| format!("k{:06}", N - i))),
        ("unordered", keys(N, |i| format!("k{}", (i * 7919) % N))),
    ] {
        let got = comparisons(&text);
        assert!(
            got <= bound(N as u64),
            "{what}: {got} comparisons for {N} keys"
        );
    }
}

#[test]
fn many_subtables_of_one_table_cost_logarithmic_comparisons_each() {
    let mut text = String::new();
    for i in 0 .. N {
        writeln!(text, "[a.t{i}]").expect("writes");
    }
    let got = comparisons(&text);
    // Each header looks `a` up in the root, then its own name in `a`.
    assert!(
        got <= bound(N as u64) + 2 * N as u64,
        "{got} comparisons for {N} subtables"
    );
}

#[test]
fn keys_that_differ_only_late_still_cost_one_comparison_per_level() {
    // A long shared prefix makes each comparison read the whole name, but
    // the count of comparisons does not grow with it.
    let prefix = "x".repeat(200);
    let text = keys(5_000, |i| format!("{prefix}{i:05}"));
    assert!(comparisons(&text) <= bound(5_000));
}

#[test]
fn a_few_keys_take_few_comparisons() {
    // One key: a lookup in an empty table and an insertion at its root.
    assert_eq!(comparisons("a = 1\n"), 0);
    // A second: one comparison to miss, one to place.
    assert_eq!(comparisons("a = 1\nb = 1\n"), 2);
}

#[test]
fn placing_many_keys_fits_a_small_stack() {
    // the tree's insert recurses once per level, at most about 2 log2(n + 1)
    let got = std::thread::Builder::new()
        .stack_size(16 * 1024)
        .spawn(|| comparisons(&keys(N, |i| format!("k{}", (i * 7919) % N))))
        .expect("a thread")
        .join()
        .expect("the read ran on a small stack");
    assert!(got <= bound(N as u64));
}
