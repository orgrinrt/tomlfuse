//! Runs the reader over every case of the toml-test suite, for each spec
//! version the data carries, and prints one line per failing case.
//!
//! A valid case passes when the document built from the reader's events,
//! and the document read back from the index it leaves, each equal the
//! case's JSON, compared as values by `toml_test::DecodedValue`.
//! An invalid case passes when the reader refuses it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::convert::Infallible;
use std::panic::{catch_unwind, AssertUnwindSafe};

use toml_test::{DecodedScalar, DecodedValue};
use tomlfuse_parse::{
    nodes_for,
    parse,
    Datetime,
    Entry,
    Error,
    ErrorKind,
    Holds,
    KeyPath,
    Node,
    Offset,
    Options,
    Scalar,
    Version,
    Visitor,
};

/// Per version: valid cases passed and listed, invalid cases refused and
/// listed. Every case toml-test-data 2.14.1 lists for each version, so any
/// change that moves a count turns the test red.
const EXPECTED: [(&str, usize, usize, usize, usize); 2] =
    [("1.0.0", 208, 208, 501, 501), ("1.1.0", 218, 218, 494, 494)];

/// The spec versions the data carries, and the reader's name for each.
const VERSIONS: [(&str, Version); 2] = [("1.0.0", Version::V1_0_0), ("1.1.0", Version::V1_1_0)];

type Table = HashMap<String, DecodedValue>;
type Done = Result<(), Infallible>;

enum Frame {
    Array(Vec<DecodedValue>),
    Table(Table, Vec<String>),
}

/// Builds toml-test's JSON form of a document from the reader's events.
#[derive(Default)]
struct Builder {
    root:    Table,
    table:   Vec<String>,
    pending: Vec<String>,
    stack:   Vec<Frame>,
}

fn names(path: KeyPath<'_>) -> Vec<String> {
    path.keys().map(|k| k.name().chars().collect()).collect()
}

/// The table at `path` under `map`, made where missing; an array on the
/// way is entered at its last element.
fn table_at<'a>(mut map: &'a mut Table, path: &[String]) -> &'a mut Table {
    for k in path {
        let next = map
            .entry(k.clone())
            .or_insert_with(|| DecodedValue::Table(Table::new()));
        map = match next {
            DecodedValue::Table(t) => t,
            DecodedValue::Array(a) => {
                match a.last_mut() {
                    Some(DecodedValue::Table(t)) => t,
                    _ => panic!("array entered at a non-table"),
                }
            },
            DecodedValue::Scalar(_) => panic!("scalar entered as a table"),
        };
    }
    map
}

fn insert(map: &mut Table, path: &[String], value: DecodedValue) {
    let (last, parents) = path.split_last().expect("a key path has a key");
    let held = table_at(map, parents).insert(last.clone(), value);
    // A valid document gives a key one value; a second would merge in the
    // map without a word.
    assert!(held.is_none(), "the events gave {last} a value twice");
}

fn datetime(d: Datetime) -> DecodedScalar {
    let date = d
        .date
        .map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day));
    let time = d.time.map(|t| {
        format!(
            "{:02}:{:02}:{:02}.{:09}",
            t.hour, t.minute, t.second, t.nanosecond
        )
    });
    let offset = d.offset.map(|o| {
        match o {
            Offset::Utc => "Z".to_string(),
            Offset::Minutes(m) => {
                format!(
                    "{}{:02}:{:02}",
                    if m < 0 { '-' } else { '+' },
                    m.abs() / 60,
                    m.abs() % 60
                )
            },
        }
    });
    match (date, time, offset) {
        (Some(d), Some(t), Some(o)) => DecodedScalar::Datetime(format!("{d}T{t}{o}")),
        (Some(d), Some(t), None) => DecodedScalar::DatetimeLocal(format!("{d}T{t}")),
        (Some(d), None, _) => DecodedScalar::DateLocal(d),
        (None, Some(t), _) => DecodedScalar::TimeLocal(t),
        (None, None, _) => unreachable!("a date-time has a date or a time"),
    }
}

fn scalar(s: Scalar<'_>) -> DecodedScalar {
    match s {
        Scalar::String(s) => DecodedScalar::String(s.chars().collect()),
        Scalar::Integer(i) => DecodedScalar::Integer(i.to_string()),
        Scalar::Float(f) if f.is_nan() => DecodedScalar::Float("nan".into()),
        Scalar::Float(f) => DecodedScalar::Float(format!("{f:?}")),
        Scalar::Boolean(b) => DecodedScalar::Bool(b.to_string()),
        Scalar::Datetime(d) => datetime(d),
    }
}

impl Builder {
    fn deliver(&mut self, value: DecodedValue) {
        match self.stack.last_mut() {
            None => {
                let path: Vec<String> = self.table.iter().chain(&self.pending).cloned().collect();
                insert(&mut self.root, &path, value);
            },
            Some(Frame::Array(a)) => a.push(value),
            Some(Frame::Table(t, pending)) => insert(t, pending, value),
        }
    }
}

impl<'s> Visitor<'s> for Builder {
    type Error = Infallible;

    fn table_header(&mut self, path: KeyPath<'s>) -> Done {
        self.table = names(path);
        table_at(&mut self.root, &self.table);
        Ok(())
    }

    fn array_of_tables_header(&mut self, path: KeyPath<'s>) -> Done {
        self.table = names(path);
        let (last, parents) = self.table.split_last().expect("a header has a key");
        let parent = table_at(&mut self.root, parents);
        match parent
            .entry(last.clone())
            .or_insert_with(|| DecodedValue::Array(Vec::new()))
        {
            DecodedValue::Array(a) => a.push(DecodedValue::Table(Table::new())),
            _ => panic!("array of tables over a non-array"),
        }
        Ok(())
    }

    fn key(&mut self, path: KeyPath<'s>) -> Done {
        match self.stack.last_mut() {
            Some(Frame::Table(_, pending)) => *pending = names(path),
            _ => self.pending = names(path),
        }
        Ok(())
    }

    fn scalar(&mut self, value: Scalar<'s>) -> Done {
        self.deliver(DecodedValue::Scalar(scalar(value)));
        Ok(())
    }

    fn begin_array(&mut self) -> Done {
        self.stack.push(Frame::Array(Vec::new()));
        Ok(())
    }

    fn end_array(&mut self) -> Done {
        let Some(Frame::Array(a)) = self.stack.pop() else {
            panic!("unbalanced array")
        };
        self.deliver(DecodedValue::Array(a));
        Ok(())
    }

    fn begin_table(&mut self) -> Done {
        self.stack.push(Frame::Table(Table::new(), Vec::new()));
        Ok(())
    }

    fn end_table(&mut self) -> Done {
        let Some(Frame::Table(t, _)) = self.stack.pop() else {
            panic!("unbalanced table")
        };
        self.deliver(DecodedValue::Table(t));
        Ok(())
    }
}

/// toml-test's JSON form of one entry of a read document, walked through the
/// document's own view rather than the events.
fn from_entry(e: Entry<'_, '_>) -> DecodedValue {
    match e.holds() {
        Holds::Table | Holds::InlineTable => {
            let table: Table = e
                .children()
                .map(|c| {
                    let name = c.key().expect("a table's child has a key").name();
                    (name.chars().collect(), from_entry(c))
                })
                .collect();
            // Two children of one name would merge in the map without a word.
            assert_eq!(
                table.len(),
                e.children().count(),
                "a table holds a name twice"
            );
            DecodedValue::Table(table)
        },
        Holds::Array | Holds::ArrayOfTables => {
            DecodedValue::Array(e.children().map(from_entry).collect())
        },
        Holds::Scalar => DecodedValue::Scalar(scalar(e.scalar().expect("a scalar decodes"))),
    }
}

/// The document as the events built it and as the view reads it back, and
/// how many nodes it filled.
fn read(text: &[u8], version: Version) -> Result<(DecodedValue, DecodedValue, usize), Error> {
    let mut nodes = vec![Node::EMPTY; nodes_for(text.len())];
    let mut builder = Builder::default();
    let doc = parse(text, Options::new(version), &mut nodes[..], &mut builder)?;
    let viewed = from_entry(doc.root());
    Ok((DecodedValue::Table(builder.root), viewed, doc.used()))
}

fn listed(label: &str) -> HashSet<String> {
    toml_test_data::version(label)
        .map(|p| p.display().to_string())
        .collect()
}

fn pretty(v: &DecodedValue) -> String {
    v.to_string_pretty().unwrap_or_default().replace('\n', " ")
}

/// Reads one valid case: the nodes it filled, or why it failed.
fn valid_case(fixture: &[u8], expected: &[u8], version: Version) -> Result<usize, String> {
    let expected = DecodedValue::from_slice(expected).expect("the case's JSON reads");
    catch_unwind(AssertUnwindSafe(|| {
        match read(fixture, version) {
            Ok((built, viewed, used)) if built == expected && viewed == expected => Ok(used),
            Ok((built, ..)) if built != expected => {
                Err(format!("decoded differently: {}", pretty(&built)))
            },
            Ok((_, viewed, _)) => Err(format!("read back differently: {}", pretty(&viewed))),
            Err(e) => Err(format!("refused: {e}")),
        }
    }))
    .unwrap_or_else(|_| Err("the comparison panicked".into()))
}

#[test]
fn every_case_of_every_version() {
    let valid: BTreeMap<String, _> = toml_test_data::valid()
        .map(|c| (c.name().display().to_string(), c))
        .collect();
    let invalid: BTreeMap<String, _> = toml_test_data::invalid()
        .map(|c| (c.name().display().to_string(), c))
        .collect();
    let mut table = Vec::new();
    for (label, version) in VERSIONS {
        let listed = listed(label);
        let (mut vp, mut vt, mut ip, mut it) = (0, 0, 0, 0);
        let mut most = (0, 0, String::new());
        for (name, case) in valid.iter().filter(|(n, _)| listed.contains(*n)) {
            vt += 1;
            match valid_case(case.fixture(), case.expected(), version) {
                Ok(peak) => {
                    vp += 1;
                    if peak > most.0 {
                        most = (peak, case.fixture().len(), name.clone());
                    }
                },
                Err(why) => println!("FAIL {label} {name}: {why}"),
            }
        }
        for (name, case) in invalid.iter().filter(|(n, _)| listed.contains(*n)) {
            it += 1;
            match catch_unwind(AssertUnwindSafe(|| read(case.fixture(), version))) {
                // Running out of nodes or depth is the reader's limit, not the
                // document's fault, so a refusal for either does not count.
                Ok(Err(Error {
                    kind: kind @ (ErrorKind::Exhausted(_) | ErrorKind::TooDeep),
                    ..
                })) => println!("FAIL {label} {name}: refused for a limit, {kind:?}"),
                Ok(Err(_)) => ip += 1,
                Ok(Ok(_)) => println!("FAIL {label} {name}: accepted"),
                Err(_) => {
                    println!(
                        "FAIL {label} {name}: the builder panicked on what the reader accepted"
                    )
                },
            }
        }
        println!("TOTAL {label}: valid {vp}/{vt} passed, invalid {ip}/{it} refused");
        println!(
            "NODES {label}: most filled {} (by {}, {} bytes)",
            most.0, most.2, most.1
        );
        table.push((label, vp, vt, ip, it));
    }
    assert_eq!(table, EXPECTED.to_vec());
}

/// The suite above reads every version the data carries, and no other.
#[test]
fn the_versions_read_are_every_version_the_data_carries() {
    let mut carried: Vec<&str> = toml_test_data::versions().into_keys().collect();
    carried.sort_unstable();
    let read: Vec<&str> = VERSIONS.iter().map(|(label, _)| *label).collect();
    assert_eq!(read, carried);
}

/// The cases one version lists and the other does not, outside the spec
/// example directories, read under the other version: each must flip.
#[test]
fn the_cases_that_differ_between_versions_flip_with_the_version() {
    let (v10, v11) = (listed("1.0.0"), listed("1.1.0"));
    let only = |a: &HashSet<String>, b: &HashSet<String>, n: &str| {
        a.contains(n) && !b.contains(n) && !n.contains("/spec-")
    };
    let mut flipped = Vec::new();
    let mut held = Vec::new();
    for case in toml_test_data::valid() {
        let name = case.name().display().to_string();
        if only(&v11, &v10, &name) {
            let refused = read(case.fixture(), Version::V1_0_0).is_err();
            if refused {
                flipped.push(name)
            } else {
                held.push(name)
            }
        }
    }
    for case in toml_test_data::invalid() {
        let name = case.name().display().to_string();
        if only(&v10, &v11, &name) {
            let accepted = read(case.fixture(), Version::V1_1_0).is_ok();
            if accepted {
                flipped.push(name)
            } else {
                held.push(name)
            }
        }
    }
    for n in &held {
        println!("HELD {n}");
    }
    assert_eq!((flipped.len(), held.len()), (15, 0));
}
