//! The document a read leaves in the index: every key, table and value it
//! read, in the order the text has them, with the span of each key and value,
//! and lookups over it.

use tomlfuse_parse::{nodes_for, parse, Document, Entry, Holds, Node, Options, Scalar, Version};

fn read<'s, 'n>(text: &'s str, nodes: &'n mut Vec<Node>) -> Document<'s, 'n> {
    nodes.clear();
    nodes.resize(nodes_for(text.len()), Node::EMPTY);
    parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        nodes.as_mut_slice(),
        &mut (),
    )
    .expect("reads")
}

fn at<'s, 'n>(doc: &Document<'s, 'n>, path: &[&str]) -> Entry<'s, 'n> {
    doc.get(path.iter().copied())
        .unwrap_or_else(|| panic!("no {path:?}"))
}

fn keys(e: Entry<'_, '_>) -> Vec<String> {
    e.children()
        .map(|c| c.key().map_or("-".into(), |k| k.name().chars().collect()))
        .collect()
}

fn text<'s>(e: Entry<'s, '_>) -> &'s str {
    e.value_text().expect("a value span")
}

#[test]
fn a_key_is_found_by_name_through_tables_and_dotted_keys() {
    let mut n = Vec::new();
    let doc = read("a = 1\nb.c = 'x'\n[t]\nd = true\n[t.u]\ne = 2\n", &mut n);
    assert_eq!(at(&doc, &["a"]).scalar(), Some(Scalar::Integer(1)));
    assert_eq!(text(at(&doc, &["b", "c"])), "'x'");
    assert_eq!(at(&doc, &["t", "d"]).scalar(), Some(Scalar::Boolean(true)));
    assert_eq!(
        at(&doc, &["t", "u", "e"]).scalar(),
        Some(Scalar::Integer(2))
    );
    assert!(doc.root().child("e").is_none());
    assert!(at(&doc, &["t"]).child("e").is_none());
}

#[test]
fn a_quoted_key_is_found_by_its_decoded_name() {
    let mut n = Vec::new();
    let doc = read("\"a b\" = 1\n'c.d' = 2\n\"\\u0065\" = 3\n", &mut n);
    assert_eq!(at(&doc, &["a b"]).scalar(), Some(Scalar::Integer(1)));
    assert_eq!(at(&doc, &["c.d"]).scalar(), Some(Scalar::Integer(2)));
    assert_eq!(at(&doc, &["e"]).scalar(), Some(Scalar::Integer(3)));
}

#[test]
fn children_come_in_the_order_the_text_has_them() {
    let mut n = Vec::new();
    let doc = read("z = 1\na = 2\nm.y = 3\nm.b = 4\n[k]\n[c]\n", &mut n);
    assert_eq!(keys(doc.root()), ["z", "a", "m", "k", "c"]);
    assert_eq!(keys(at(&doc, &["m"])), ["y", "b"]);
}

#[test]
fn every_value_has_its_span_and_what_it_holds() {
    let mut n = Vec::new();
    let src = "s = \"\"\"\none\ntwo\"\"\"\nl = [1, \"two\", [3], { x = 4 }]\ni = { host = \"h\", port = 80 }\n";
    let doc = read(src, &mut n);
    let s = at(&doc, &["s"]);
    assert_eq!(s.holds(), Holds::Scalar);
    assert_eq!(text(s), "\"\"\"\none\ntwo\"\"\"");
    assert_eq!(&src[s.value_span().expect("span")], text(s));
    assert_eq!(&src[s.key_span().expect("span")], "s");

    let l = at(&doc, &["l"]);
    assert_eq!(l.holds(), Holds::Array);
    let items: Vec<_> = l.children().map(|c| (c.holds(), text(c))).collect();
    assert_eq!(
        items,
        [
            (Holds::Scalar, "1"),
            (Holds::Scalar, "\"two\""),
            (Holds::Array, "[3]"),
            (Holds::InlineTable, "{ x = 4 }"),
        ]
    );
    let inner = l.children().nth(3).expect("the fourth item");
    assert_eq!(
        inner.child("x").and_then(|x| x.scalar()),
        Some(Scalar::Integer(4))
    );
    assert!(l.children().all(|c| c.key().is_none()));

    let i = at(&doc, &["i"]);
    assert_eq!(i.holds(), Holds::InlineTable);
    assert_eq!(text(at(&doc, &["i", "port"])), "80");
    assert_eq!(keys(i), ["host", "port"]);
}

#[test]
fn an_array_of_tables_holds_its_elements_in_order_each_with_its_section() {
    let mut n = Vec::new();
    let src = "[[h]]\nrun = \"a\"\n\n[[h]]\nrun = \"b\"\nwhen = 1\n# trailing\n[other]\n";
    let doc = read(src, &mut n);
    let h = at(&doc, &["h"]);
    assert_eq!(h.holds(), Holds::ArrayOfTables);
    let runs: Vec<_> = h
        .children()
        .map(|e| text(e.child("run").expect("run")))
        .collect();
    assert_eq!(runs, ["\"a\"", "\"b\""]);
    let second = h.children().nth(1).expect("two elements");
    assert_eq!(second.holds(), Holds::Table);
    assert_eq!(
        &src[second.value_span().expect("a section")],
        "[[h]]\nrun = \"b\"\nwhen = 1"
    );
}

#[test]
fn a_table_spans_its_header_to_its_last_pair_and_the_root_its_own_pairs() {
    let mut n = Vec::new();
    let src = "a = 1\nb = 2\n\n[t] # note\nc = 3\n\n[u]\n";
    let doc = read(src, &mut n);
    assert_eq!(&src[doc.root().value_span().expect("root")], "a = 1\nb = 2");
    assert_eq!(
        &src[at(&doc, &["t"]).value_span().expect("t")],
        "[t] # note\nc = 3"
    );
    assert_eq!(&src[at(&doc, &["u"]).value_span().expect("u")], "[u]");
}

#[test]
fn a_table_only_named_on_the_way_to_another_has_no_section() {
    let mut n = Vec::new();
    let doc = read("[a.b]\nc = 1\n", &mut n);
    assert_eq!(at(&doc, &["a"]).holds(), Holds::Table);
    assert_eq!(at(&doc, &["a"]).value_span(), None);
    assert_eq!(keys(at(&doc, &["a"])), ["b"]);
}

#[test]
fn an_empty_document_has_a_root_with_no_children_and_no_span() {
    let mut n = Vec::new();
    let doc = read("# only a comment\n", &mut n);
    assert_eq!(doc.root().children().count(), 0);
    assert_eq!(doc.root().value_span(), None);
    assert_eq!(doc.used(), 0);
}

#[test]
fn a_path_of_names_is_looked_up_whole_and_a_name_may_hold_a_dot() {
    let mut n = Vec::new();
    let doc = read("\"a.b\".c = 1\na.b.c = 2\n[t.'x.y']\nz = 3\n", &mut n);
    assert_eq!(
        doc.get(["a.b", "c"]).and_then(|e| e.scalar()),
        Some(Scalar::Integer(1))
    );
    assert_eq!(
        doc.get(["a", "b", "c"]).and_then(|e| e.scalar()),
        Some(Scalar::Integer(2))
    );
    let t = doc.get(["t"]).expect("t");
    assert_eq!(
        t.get(["x.y", "z"]).and_then(|e| e.scalar()),
        Some(Scalar::Integer(3))
    );
    assert!(doc.get(["a.b.c"]).is_none());
    assert!(doc.get(["t", "x", "y"]).is_none());
    // The empty path is where it starts.
    assert_eq!(t.get([]).and_then(|e| e.key()).map(|k| k.raw()), Some("t"));
}

#[test]
fn a_name_that_looks_quoted_is_looked_up_as_written_not_unquoted() {
    let mut n = Vec::new();
    let doc = read("'\"q\"' = 1\nq = 2\n", &mut n);
    assert_eq!(
        doc.get(["\"q\""]).and_then(|e| e.scalar()),
        Some(Scalar::Integer(1))
    );
    assert_eq!(
        doc.get(["q"]).and_then(|e| e.scalar()),
        Some(Scalar::Integer(2))
    );
}
