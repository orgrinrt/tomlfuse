//! What the reader promises beyond the toml-test suite: what a short index
//! does, how strings decode, where nesting stops, that the index forgets the
//! inside of a value once it is closed, and how a visitor stops a read.

use std::convert::Infallible;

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
        &mut index,
        &mut v,
    )
    .map(|peak| (peak, v))
    .map_err(|e| e.kind)
}

#[test]
fn a_short_index_is_refused_and_one_more_node_is_enough() {
    let text = "a = 1\nb = 2\n[t]\nc = 3\n";
    // a, b, t, c: four nodes.
    assert_eq!(read(text, 3).err(), Some(ErrorKind::OutOfNodes));
    assert_eq!(read(text, 4).map(|r| r.0), Ok(4));
}

#[test]
fn the_inside_of_a_closed_value_is_forgotten() {
    // Each element's inline table needs an element node and its keys while
    // it is read, and none of them once the array is closed.
    let text = "a = [{x = 1, y = 2}, {x = 1, y = 2}, {x = 1, y = 2}]\nb = 1\n";
    let (peak, _) = read(text, nodes_for(text.len())).expect("reads");
    // `a`, then one element and its `x` and `y`; `b` reuses a freed slot.
    assert_eq!(peak, 4);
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
    assert_eq!(read(&deep, 8).err(), Some(ErrorKind::TooDeep));
    let fits = format!("a = {}{}", "[".repeat(128), "]".repeat(128));
    assert!(read(&fits, 8).is_ok());
}

#[test]
fn a_node_is_twenty_eight_bytes() {
    assert_eq!(size_of::<Node>(), 28);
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
    let got = parse(text, Options::new(Version::V1_1_0), &mut index, &mut v);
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
    assert_eq!(got.map_err(|e| e.kind), Err(ErrorKind::DuplicateKey));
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
    assert_eq!(ok, Ok(2));
    let refused = parse(
        b"[t]\n[t]\n",
        Options::new(Version::V1_0_0),
        &mut index,
        &mut (),
    );
    assert_eq!(
        refused,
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
