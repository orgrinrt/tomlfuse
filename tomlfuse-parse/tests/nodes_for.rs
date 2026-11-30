//! `nodes_for(len)` is always enough. Held over the shapes that spend the
//! most nodes for their bytes, each written as tightly as TOML allows and at
//! many sizes: a read with exactly that many nodes succeeds, and for the
//! tightest shapes the margin left is small, so a bound one node smaller per
//! few bytes would fail.

use tomlfuse_parse::{nodes_for, parse, Node, Options, Version};

fn used(text: &str) -> usize {
    let mut nodes = vec![Node::EMPTY; nodes_for(text.len())];
    let mut options = Options::new(Version::V1_1_0);
    options.max_depth = u32::MAX;
    parse(text.as_bytes(), options, &mut nodes[..], &mut ())
        .unwrap_or_else(|e| panic!("{e} in {}", &text[.. text.len().min(60)]))
        .used()
}

/// Single-letter names, distinct for any `i`.
fn name(i: usize) -> String {
    let mut s = String::new();
    let mut i = i;
    loop {
        s.push(char::from(b'a' + (i % 26) as u8));
        i /= 26;
        if i == 0 {
            return s;
        }
    }
}

fn shapes(n: usize) -> Vec<(&'static str, String)> {
    let items = |item: &str| format!("a=[{}]", vec![item; n].join(","));
    vec![
        ("integer items", items("1")),
        ("empty string items", items("\"\"")),
        ("empty array items", items("[]")),
        ("empty inline table items", items("{}")),
        (
            "nested arrays",
            format!("a={}{}", "[".repeat(n), "]".repeat(n)),
        ),
        (
            "nested inline tables",
            format!("a={}{}", "{b=".repeat(n), "{}".to_string() + &"}".repeat(n)),
        ),
        (
            "a dotted key",
            format!("{}=1", (0 .. n).map(name).collect::<Vec<_>>().join(".")),
        ),
        (
            "a deep header",
            format!("[{}]", (0 .. n).map(name).collect::<Vec<_>>().join(".")),
        ),
        ("an array of tables run", "[[a]]\n".repeat(n)),
        (
            "root keys",
            (0 .. n).map(|i| format!("{}=1\n", name(i))).collect(),
        ),
        (
            "inline table keys",
            format!(
                "a={{{}}}",
                (0 .. n)
                    .map(|i| format!("{}=1", name(i)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        ),
        (
            "headers",
            (0 .. n).map(|i| format!("[{}]\n", name(i))).collect(),
        ),
    ]
}

#[test]
fn every_tight_shape_reads_with_exactly_nodes_for_its_length() {
    for n in [1, 2, 3, 5, 8, 13, 100, 1000, 5000] {
        for (what, text) in shapes(n) {
            let used = used(&text);
            assert!(used <= nodes_for(text.len()), "{what} at {n}: {used} nodes");
        }
    }
}

#[test]
fn the_tightest_shapes_come_close_to_the_bound() {
    // An integer item spends one node for its two bytes, `1,`, so the bound
    // is met within the few bytes of `a=[` and `]`.
    let text = shapes(1000).remove(0).1;
    assert_eq!(nodes_for(text.len()) - used(&text), 1);
}
