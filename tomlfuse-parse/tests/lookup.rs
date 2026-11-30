//! Looking an entry up by a dotted key written as TOML writes one: the path
//! is read with the document's own key grammar, so a quoted segment holding a
//! dot is one key, the spaces around a dot are skipped, and an escape in a
//! basic key is compared decoded.

use tomlfuse_parse::{
    nodes_for,
    parse,
    Document,
    ErrorKind,
    Holds,
    KeyPath,
    Node,
    Options,
    Scalar,
    Version,
};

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

fn path(text: &str) -> KeyPath<'_> {
    KeyPath::parse(text, Version::V1_1_0).unwrap_or_else(|e| panic!("{text:?} is a key path: {e}"))
}

const DOC: &str =
    "a = 1\nb.c = 'x'\n\"d.e\".f = 2\n[t . \"u v\"]\nw = true\n[[s]]\nn = 1\n[[s]]\nn = 2\n";

#[test]
fn a_dotted_path_finds_what_its_keys_name_one_by_one() {
    let mut n = Vec::new();
    let doc = read(DOC, &mut n);
    assert_eq!(
        doc.lookup(path("a")).and_then(|e| e.scalar()),
        Some(Scalar::Integer(1))
    );
    assert_eq!(
        doc.lookup(path("b.c")).and_then(|e| e.value_text()),
        Some("'x'")
    );
    assert_eq!(
        doc.lookup(path("\"d.e\".f")).and_then(|e| e.scalar()),
        Some(Scalar::Integer(2))
    );
    assert_eq!(
        doc.lookup(path("t.'u v'.w")).and_then(|e| e.scalar()),
        Some(Scalar::Boolean(true))
    );
    assert_eq!(
        doc.lookup(path("t . \"u\\u0020v\" . w"))
            .and_then(|e| e.scalar()),
        Some(Scalar::Boolean(true))
    );
    // the same entries as a path of names gives them
    let by_names = doc.get(["t", "u v", "w"]).expect("by names");
    assert_eq!(
        doc.lookup(path("t.\"u v\".w")).and_then(|e| e.value_span()),
        by_names.value_span()
    );
}

#[test]
fn a_path_through_nothing_finds_nothing() {
    let mut n = Vec::new();
    let doc = read(DOC, &mut n);
    assert!(
        doc.lookup(path("d.e.f")).is_none(),
        "the quoted `d.e` is one key, not two"
    );
    assert!(
        doc.lookup(path("a.b")).is_none(),
        "a scalar has no children"
    );
    assert!(doc.lookup(path("nope")).is_none());
}

#[test]
fn an_array_of_tables_is_found_and_its_tables_are_its_children() {
    let mut n = Vec::new();
    let doc = read(DOC, &mut n);
    let s = doc.lookup(path("s")).expect("s");
    assert_eq!(s.holds(), Holds::ArrayOfTables);
    let ns: Vec<_> = s
        .children()
        .map(|t| t.lookup(path("n")).and_then(|e| e.scalar()))
        .collect();
    assert_eq!(ns, [Some(Scalar::Integer(1)), Some(Scalar::Integer(2))]);
}

#[test]
fn an_entry_looks_up_from_itself() {
    let mut n = Vec::new();
    let doc = read(DOC, &mut n);
    let t = doc.lookup(path("t")).expect("t");
    assert_eq!(
        t.lookup(path("\"u v\".w")).and_then(|e| e.scalar()),
        Some(Scalar::Boolean(true))
    );
}

#[test]
fn a_path_is_read_whole_or_refused_where_it_stops_being_one() {
    assert_eq!(path("a.b").raw(), "a.b");
    // a string with no end is refused where the text ends, as a document's is
    for (bad, at) in [
        ("", 0),
        ("a.", 2),
        (".a", 0),
        ("a b", 2),
        ("a..b", 2),
        ("\"a", 2),
        ("a=1", 1),
        (" a", 0),
        ("a ", 1),
    ] {
        let e = KeyPath::parse(bad, Version::V1_1_0).expect_err(bad);
        assert_eq!(
            (
                e.at,
                matches!(
                    e.kind,
                    ErrorKind::Expected(_) | ErrorKind::UnterminatedString
                )
            ),
            (at, true),
            "{bad:?}: {e:?}"
        );
    }
    // a space after the last key is refused where it stands, as the end the
    // path wanted there
    assert_eq!(
        KeyPath::parse("a ", Version::V1_1_0).map_err(|e| (e.kind, e.at)),
        Err((ErrorKind::Expected("the end of the key path"), 1))
    );
    // a 1.1.0 escape is a 1.0.0 mistake, in a path as in a document
    assert!(KeyPath::parse("\"\\e\"", Version::V1_1_0).is_ok());
    assert_eq!(
        KeyPath::parse("\"\\e\"", Version::V1_0_0).map_err(|e| e.kind),
        Err(ErrorKind::InvalidEscape)
    );
}
