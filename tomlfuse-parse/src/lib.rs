#![doc = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/README.md"))]
#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Fault arms, compiled only under `--cfg tomlfuse_parse_fault`, which a few
// tests pass on builds of their own to show they notice: the library taking
// an allocator, a duplicate key taken again, a misdecoded escape, and two
// names with one hash taken for one name.

#[cfg(tomlfuse_parse_fault = "alloc")]
extern crate alloc;

mod datetime;
mod document;
mod index;
mod key;
mod lex;
mod number;
mod parser;
mod string;
mod tree;

use core::convert::Infallible;
use core::fmt;

pub use datetime::{Date, Datetime, Offset, Time};
pub use document::{Children, Document, Entry, Holds};
pub use index::Node;
pub use key::{Key, KeyPath, Keys};
use murre_core::Text;
pub use notko::lend::{Exhausted, Lend};
use notko::Outcome;
pub use string::{Str, StrChars, StrKind};

/// The version of the TOML specification a document is read against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Version {
    /// TOML 1.0.0.
    V1_0_0,
    /// TOML 1.1.0: newlines, comments and a trailing comma in inline tables,
    /// the `\e` and `\xHH` escapes, and times without seconds.
    V1_1_0,
}

/// How a document is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// The specification the document is read against.
    pub version:   Version,
    /// How deep arrays and inline tables may nest. Nesting is read without
    /// recursion, so this bounds the document and not the stack: a read takes
    /// the same stack at any depth.
    pub max_depth: u32,
}

impl Options {
    /// Reading against `version`, with nesting bounded at 128.
    pub const fn new(version: Version) -> Self {
        Self {
            version,
            max_depth: 128,
        }
    }
}

/// A value that holds no other value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scalar<'s> {
    /// A string, still a span of the text; see [`Str`].
    String(Str<'s>),
    /// An integer, decoded.
    Integer(i64),
    /// A float, decoded.
    Float(f64),
    /// A boolean.
    Boolean(bool),
    /// An offset or local date-time, a local date or a local time, decoded.
    Datetime(Datetime),
}

/// What a document says, in the order it says it.
///
/// A key path is always relative: a header's to the root, a key/value
/// pair's to the table it sits in (the last header, or the inline table
/// being read). The value of a pair follows its [`Visitor::key`] call as one
/// [`Visitor::scalar`], or as a bracketed run of further events.
///
/// Every event is a method that does nothing by default, so a visitor
/// implements only the events it wants. An `Err` from any of them stops the
/// read, and [`parse`] gives it back as [`ErrorKind::Visitor`] with the byte
/// offset of the event. `()` is the visitor that wants nothing, for checking
/// a document without reading it.
pub trait Visitor<'s> {
    /// What the visitor stops a read with. [`Infallible`] for one that never
    /// does.
    type Error;

    /// `[path]` was read and is now the table pairs go into.
    fn table_header(&mut self, path: KeyPath<'s>) -> Result<(), Self::Error> {
        let _ = path;
        Ok(())
    }

    /// `[[path]]` was read; a new table was appended to the array at path
    /// and is now the table pairs go into.
    fn array_of_tables_header(&mut self, path: KeyPath<'s>) -> Result<(), Self::Error> {
        let _ = path;
        Ok(())
    }

    /// A key/value pair begins; its value follows.
    fn key(&mut self, path: KeyPath<'s>) -> Result<(), Self::Error> {
        let _ = path;
        Ok(())
    }

    /// A scalar value.
    fn scalar(&mut self, value: Scalar<'s>) -> Result<(), Self::Error> {
        let _ = value;
        Ok(())
    }

    /// An array value begins; its elements follow.
    fn begin_array(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// The innermost open array ends.
    fn end_array(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// An inline table value begins; its pairs follow.
    fn begin_table(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// The innermost open inline table ends.
    fn end_table(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl Visitor<'_> for () {
    type Error = Infallible;
}

/// Why a read stopped, and the byte offset into the text where it did.
///
/// `E` is the visitor's own error, [`Infallible`] for a visitor that never
/// stops a read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error<E = Infallible> {
    /// What was wrong.
    pub kind: ErrorKind<E>,
    /// The byte offset into the text.
    pub at:   usize,
}

/// What was wrong with a document, or the visitor's reason for stopping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind<E = Infallible> {
    /// The text is not UTF-8.
    InvalidUtf8,
    /// The text is longer than the index can address (4 GiB).
    TooLong,
    /// Something else stood where the named thing was expected.
    Expected(&'static str),
    /// A control character where none is allowed.
    ControlCharacter,
    /// A carriage return that does not start a CRLF newline.
    BareCarriageReturn,
    /// A string ran to the end of its line or of the text.
    UnterminatedString,
    /// An escape the specification does not have.
    InvalidEscape,
    /// A `\x`, `\u` or `\U` escape that names no Unicode scalar value.
    InvalidUnicodeEscape,
    /// A number or a bare word that is no TOML value.
    InvalidValue,
    /// An integer outside the signed 64-bit range.
    IntegerOverflow,
    /// A date or time that is malformed or out of range.
    InvalidDatetime,
    /// A key given a value twice in one table.
    DuplicateKey,
    /// A table header naming a table already defined.
    DuplicateTable,
    /// A key path going through, or naming, something it may not extend:
    /// a value, an inline table, a static array, an array of tables where a
    /// table is meant, or a table another header or another table's dotted
    /// keys defined.
    CannotExtend,
    /// Arrays and inline tables nest deeper than [`Options::max_depth`].
    TooDeep,
    /// The lent index is full. A read that stops here has not seen the rest
    /// of the text, so `wanted` is one more than the lend `had`, the least it
    /// is known to want, and not what the whole document takes. The size
    /// that always holds is known before the read, [`nodes_for`] of the
    /// text's length.
    Exhausted(Exhausted),
    /// The visitor stopped the read.
    Visitor(E),
}

impl<E: fmt::Display> fmt::Display for ErrorKind<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 => f.write_str("the text is not UTF-8"),
            Self::TooLong => f.write_str("the text is longer than 4 GiB"),
            Self::Expected(what) => write!(f, "expected {what}"),
            Self::ControlCharacter => f.write_str("a control character"),
            Self::BareCarriageReturn => f.write_str("a carriage return with no line feed after it"),
            Self::UnterminatedString => f.write_str("a string with no end"),
            Self::InvalidEscape => f.write_str("an escape TOML does not have"),
            Self::InvalidUnicodeEscape => {
                f.write_str("an escape that names no Unicode scalar value")
            },
            Self::InvalidValue => f.write_str("not a TOML value"),
            Self::IntegerOverflow => f.write_str("an integer outside the 64-bit range"),
            Self::InvalidDatetime => f.write_str("a malformed or out of range date or time"),
            Self::DuplicateKey => f.write_str("a key defined twice"),
            Self::DuplicateTable => f.write_str("a table defined twice"),
            Self::CannotExtend => f.write_str("a key path through something it may not extend"),
            Self::TooDeep => f.write_str("arrays and inline tables nested too deep"),
            Self::Exhausted(e) => {
                write!(
                    f,
                    "the index is full at {} nodes, and wants at least {}",
                    e.had, e.wanted
                )
            },
            Self::Visitor(e) => e.fmt(f),
        }
    }
}

impl<E: fmt::Display> fmt::Display for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.kind, self.at)
    }
}

impl<E: fmt::Debug + fmt::Display> core::error::Error for Error<E> {}

/// How many index nodes always suffice for a text of `len` bytes.
///
/// Every node the reader keeps is paid for by at least two bytes of text: a
/// key and the separator after it, an array item and the comma or bracket
/// after it, a `[[k]]` header that makes two nodes from at least five bytes.
/// Most documents need far fewer, and [`Document::used`] says how many a
/// read filled.
pub const fn nodes_for(len: usize) -> usize {
    len / 2 + 1
}

/// Reads `text` against `options`, telling `visitor` what it says, and gives
/// back the [`Document`] it read.
///
/// `nodes` lends the index: every key, table, element and array item of the
/// document, with the span of each key and value, which the checks read for
/// a key or a table defined twice and the [`Document`] reads afterwards. Any
/// [`Lend`] of nodes will do, an array, a slice, or storage of the caller's
/// own, whatever an earlier read left in it: every slot is written before it
/// is read. Its size bounds the document:
/// [`nodes_for`] of the text's length always suffices, and a smaller lend
/// suffices for most documents; when it does not, the read stops with
/// [`ErrorKind::Exhausted`].
///
/// A leading byte order mark is skipped. Nothing is allocated.
pub fn parse<'s, 'n, L: Lend<Node> + ?Sized, V: Visitor<'s>>(
    text: &'s [u8],
    options: Options,
    nodes: &'n mut L,
    visitor: &mut V,
) -> Result<Document<'s, 'n>, Error<V::Error>> {
    let nodes = nodes.lend();
    #[cfg(tomlfuse_parse_fault = "alloc")]
    core::hint::black_box(alloc::vec::Vec::<u8>::with_capacity(core::hint::black_box(
        8,
    )));
    let src = match core::str::from_utf8(text) {
        Ok(s) => s,
        Err(e) => {
            return Err(Error {
                kind: ErrorKind::InvalidUtf8,
                at:   e.valid_up_to(),
            });
        },
    };
    let text = match Text::new(src) {
        Outcome::Ok(text) if !too_long(src.len()) => text,
        _ => {
            return Err(Error {
                kind: ErrorKind::TooLong,
                at:   0,
            });
        },
    };
    parser::Parser::new(text, options, nodes, visitor).document()
}

/// Whether a text is too long for the index. murre-core's door admits a text of
/// `u32::MAX` bytes; the index keeps `u32::MAX` as the offset no node has, so
/// it takes one byte less.
const fn too_long(len: usize) -> bool {
    len >= u32::MAX as usize
}

#[cfg(test)]
mod tests {
    // A text of 4 GiB cannot be made in a test, so the bound is held here,
    // on the one function `parse` asks.
    #[test]
    fn a_text_is_too_long_from_the_last_offset_the_index_cannot_name() {
        assert!(!super::too_long(u32::MAX as usize - 1));
        assert!(super::too_long(u32::MAX as usize));
        assert!(super::too_long(usize::MAX));
    }
}
