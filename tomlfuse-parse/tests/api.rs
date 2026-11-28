//! What the reader promises beyond the toml-test suite: what a short index
//! does, how strings decode, where nesting stops, that the index keeps the
//! inside of every value, and how a visitor stops a read.

use std::convert::Infallible;

use notko::lend::{Exhausted, Lend};
use tomlfuse_parse::{
    nodes_for, parse, Error, ErrorKind, KeyPath, Node, Options, Scalar, Str, Version, Visitor,
};

/// Every string value read: decoded, and borrowed where it could be.
#[derive(Default)]
struct Strings(Vec<(String, Option<String>)>);

impl<'s> Visitor<'s> for Strings {
    type Error = Infallible;

    fn scalar(&mut self, value: Scalar<'s>) -> Result<(), Infallible> {
        if let Scalar::String(s) = value {
            self.0
                .push((s.chars().collect(), s.as_borrowed().map(str::to_owned)));
        }
        Ok(())
    }
}

fn read(text: &str, nodes: usize) -> Result<(usize, Strings), ErrorKind> {
    let mut index = vec![Node::EMPTY; nodes];
    let mut v = Strings::default();
    parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut index[..],
        &mut v,
    )
    .map(|doc| (doc.used(), v))
    .map_err(|e| e.kind)
}

#[test]
fn a_short_index_is_refused_and_one_more_node_is_enough() {
    let text = "a = 1\nb = 2\n[t]\nc = 3\n";
    // a, b, t, c: four nodes.
    assert_eq!(read(text, 3).err(), Some(short(3)));
    assert_eq!(read(text, 4).map(|r| r.0), Ok(4));
}

/// The refusal of a lend of `had` nodes: one more than it held is the least
/// the read is known to want, since it stops where the lend ran out.
fn short(had: usize) -> ErrorKind {
    ErrorKind::Exhausted(Exhausted {
        wanted: had + 1,
        had,
    })
}

#[test]
fn a_short_lend_is_refused_at_the_key_that_did_not_fit() {
    let text = "a = 1\nb = 2\n[t]\nc = 3\n";
    let mut index = [Node::EMPTY; 3];
    let e = parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut index,
        &mut (),
    )
    .map(|d| d.used())
    .expect_err("three nodes hold a, b and t, and not c");
    assert_eq!((e.kind, e.at), (short(3), text.find("c =").expect("c")));
    // an empty lend is refused at the first thing that takes a node
    let e = parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut [],
        &mut (),
    )
    .map(|d| d.used())
    .expect_err("nothing fits in no nodes");
    assert_eq!((e.kind, e.at), (short(0), 0));
}

#[test]
fn any_lend_of_nodes_reads_a_document() {
    let text = "a = 1\n[t]\nb = [1, 2]\n";
    let mut array = [Node::EMPTY; nodes_for(22)];
    let by_array = parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut array,
        &mut (),
    )
    .map(|d| d.used())
    .expect("an array");
    let mut vec = vec![Node::EMPTY; nodes_for(text.len())];
    let mut slice: &mut [Node] = &mut vec;
    let by_slice = parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut slice,
        &mut (),
    )
    .map(|d| d.used())
    .expect("a borrowed slice");
    // a lender of the caller's own, which hands out the part it chose
    struct Tail(Vec<Node>);
    impl Lend<Node> for Tail {
        fn lend(&mut self) -> &mut [Node] {
            &mut self.0[1..]
        }
    }
    let mut own = Tail(vec![Node::EMPTY; 6]);
    let doc = parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut own,
        &mut (),
    )
    .expect("a lender of its own");
    assert_eq!((by_array, by_slice, doc.used()), (5, 5, 5));
    assert_eq!(
        doc.get(["t", "b"]).and_then(|e| e.value_text()),
        Some("[1, 2]")
    );
}

#[test]
fn the_inside_of_every_value_is_kept() {
    // The document is read back from the index, so every element of the
    // array and every key of its inline tables keeps its node.
    let text = "a = [{x = 1, y = 2}, {x = 1, y = 2}, {x = 1, y = 2}]\nb = [1, 2]\n";
    let (used, _) = read(text, nodes_for(text.len())).expect("reads");
    // `a`, three elements with an `x` and a `y` each, `b` and its two items.
    assert_eq!(used, 1 + 3 * 3 + 1 + 2);
    assert_eq!(read(text, used - 1).err(), Some(short(used - 1)));
}

#[test]
fn a_duplicate_is_found_through_any_quoting_and_escaping() {
    let text = "\"k\\u0065y\" = 1\n'key' = 2\n";
    assert_eq!(read(text, 8).err(), Some(ErrorKind::DuplicateKey));
}

#[test]
fn strings_borrow_when_decoding_changes_nothing_and_decode_lazily_otherwise() {
    let text =
        "a = \"plain\"\nb = \"tab\\there\"\nc = '''\nraw\\n'''\nd = \"\"\"\\\n   folded\"\"\"\n";
    let (_, v) = read(text, 16).expect("reads");
    let got: Vec<_> =
        v.0.iter()
            .map(|(d, b)| (d.as_str(), b.as_deref()))
            .collect();
    assert_eq!(
        got,
        [
            ("plain", Some("plain")),
            ("tab\there", None),
            ("raw\\n", Some("raw\\n")),
            ("folded", None)
        ]
    );
}

#[test]
fn a_crlf_in_a_multi_line_string_decodes_as_lf_and_is_not_borrowed() {
    let (_, v) = read("s = '''\r\none\r\ntwo'''\r\n", 4).expect("reads");
    assert_eq!(v.0, [("one\ntwo".to_string(), None)]);
}

#[test]
fn decode_into_says_the_size_it_needs() {
    struct First<'s>(Option<Str<'s>>);
    impl<'s> Visitor<'s> for First<'s> {
        type Error = Infallible;

        fn scalar(&mut self, value: Scalar<'s>) -> Result<(), Infallible> {
            if let Scalar::String(s) = value {
                self.0 = Some(s);
            }
            Ok(())
        }
    }
    let text = b"s = \"\\u00e9t\\u00e9\"";
    let mut index = [Node::EMPTY; 2];
    let mut first = First(None);
    parse(text, Options::new(Version::V1_0_0), &mut index, &mut first).expect("reads");
    let s = first.0.expect("a string was read");
    // "été" is five bytes of UTF-8.
    let mut short = [0u8; 4];
    assert_eq!(s.decode_into(&mut short), Err(5));
    let mut enough = [0u8; 5];
    assert_eq!(s.decode_into(&mut enough), Ok("été"));
}

#[test]
fn nesting_past_the_bound_is_refused() {
    let deep = format!("a = {}{}", "[".repeat(129), "]".repeat(129));
    assert_eq!(
        read(&deep, nodes_for(deep.len())).err(),
        Some(ErrorKind::TooDeep)
    );
    let fits = format!("a = {}{}", "[".repeat(128), "]".repeat(128));
    assert!(read(&fits, nodes_for(fits.len())).is_ok());
}

#[test]
fn a_node_is_forty_eight_bytes() {
    assert_eq!(size_of::<Node>(), 48);
}

/// Stops the read at the first key named `stop`, and counts the keys before.
#[derive(Default)]
struct StopAt {
    seen: usize,
}

#[derive(Debug, PartialEq)]
struct Stopped;

impl<'s> Visitor<'s> for StopAt {
    type Error = Stopped;

    fn key(&mut self, path: KeyPath<'s>) -> Result<(), Stopped> {
        if path.raw() == "stop" {
            return Err(Stopped);
        }
        self.seen += 1;
        Ok(())
    }
}

#[test]
fn a_visitor_error_stops_the_read_at_the_event() {
    let text = b"a = 1\nstop = 2\nb = 3\n";
    let mut index = [Node::EMPTY; nodes_for(20)];
    let mut v = StopAt::default();
    let got = parse(text, Options::new(Version::V1_1_0), &mut index, &mut v).map(|d| d.used());
    assert_eq!(
        got,
        Err(Error {
            kind: ErrorKind::Visitor(Stopped),
            at: 6,
        })
    );
    assert_eq!(v.seen, 1);
}

#[test]
fn a_document_refused_before_the_visitor_is_reached_is_the_documents_error() {
    // The duplicate is found before its key event, so the visitor never
    // gets to stop the read.
    let text = b"a = 1\na = 2\nstop = 3\n";
    let mut index = [Node::EMPTY; nodes_for(20)];
    let got = parse(
        text,
        Options::new(Version::V1_1_0),
        &mut index,
        &mut StopAt::default(),
    );
    assert_eq!(
        got.map(|d| d.used()).map_err(|e| e.kind),
        Err(ErrorKind::DuplicateKey)
    );
}

#[test]
fn the_unit_visitor_checks_a_document_and_reads_nothing() {
    let mut index = [Node::EMPTY; 8];
    let ok = parse(
        b"[t]\nk = 1\n",
        Options::new(Version::V1_0_0),
        &mut index,
        &mut (),
    );
    assert_eq!(ok.map(|d| d.used()), Ok(2));
    let refused = parse(
        b"[t]\n[t]\n",
        Options::new(Version::V1_0_0),
        &mut index,
        &mut (),
    );
    assert_eq!(
        refused.map(|d| d.used()),
        Err(Error {
            kind: ErrorKind::DuplicateTable,
            at: 5,
        })
    );
}

#[test]
fn an_error_says_what_and_where() {
    let e: Error = Error {
        kind: ErrorKind::DuplicateKey,
        at: 6,
    };
    assert_eq!(e.to_string(), "a key defined twice at byte 6");
    let e = Error {
        kind: ErrorKind::Visitor("the visitor's own reason"),
        at: 0,
    };
    assert_eq!(e.to_string(), "the visitor's own reason at byte 0");
}

#[test]
fn text_that_is_not_utf8_is_refused_where_it_stops_being_utf8() {
    let mut index = [Node::EMPTY; 8];
    let got = parse(
        b"a = \"ok\"\nb = \"\xFF\"\n",
        Options::new(Version::V1_1_0),
        &mut index,
        &mut (),
    );
    assert_eq!(
        got.map(|d| d.used()),
        Err(Error {
            kind: ErrorKind::InvalidUtf8,
            at: 14,
        })
    );
}
