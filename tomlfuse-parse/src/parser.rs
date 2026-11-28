//! The reader: one pass over the text, recursive descent for values.

use crate::document::Document;
use crate::index::{Index, Kind, NONE};
use crate::key::{self, KeyPath};
use crate::string::{self, Str};
use crate::{number, Error, ErrorKind, Node, Options, Scalar, Spanned, Version, Visitor};

type Read<T, E> = Result<T, Error<E>>;

/// The scalar written at `at`: a string of any quoting, a number, a boolean
/// or a date and time, and the offset after it.
pub(crate) fn scalar_at<'s, E>(src: &'s str, at: usize, v: Version) -> Spanned<Scalar<'s>, E> {
    let b = src.as_bytes();
    let s: Spanned<Str<'s>, E> = match b.get(at) {
        Some(q @ (b'"' | b'\'')) if b[at..].starts_with(&[*q, *q, *q]) => {
            string::multiline(src, at, *q, v)
        },
        Some(b'"') => string::basic(src, at, v),
        Some(b'\'') => string::literal(src, at),
        _ => {
            let end = number::token_end(b, at);
            if end == at {
                return Err((ErrorKind::Expected("value"), at));
            }
            return match number::scalar(&b[at..end], v) {
                Ok(scalar) => Ok((scalar, end)),
                Err(kind) => Err((kind, at)),
            };
        },
    };
    s.map(|(s, end)| (Scalar::String(s), end))
}

pub(crate) struct Parser<'s, 'n, 'v, V> {
    src: &'s str,
    b: &'s [u8],
    pos: usize,
    options: Options,
    index: Index<'s, 'n>,
    visitor: &'v mut V,
    /// The table pairs go into: the root (`NONE`) until the first header.
    table: u32,
    /// Where the root's first pair starts and its last pair ends.
    root: Option<(usize, usize)>,
}

impl<'s, 'n, 'v, V: Visitor<'s>> Parser<'s, 'n, 'v, V> {
    pub(crate) fn new(
        src: &'s str,
        options: Options,
        nodes: &'n mut [Node],
        visitor: &'v mut V,
    ) -> Self {
        let pos = if src.starts_with('\u{feff}') { 3 } else { 0 };
        Self {
            src,
            b: src.as_bytes(),
            pos,
            options,
            index: Index::new(src, nodes),
            visitor,
            table: NONE,
            root: None,
        }
    }

    const fn err(&self, kind: ErrorKind<V::Error>) -> Error<V::Error> {
        Error {
            kind,
            at: self.pos,
        }
    }

    /// What the visitor said of an event noticed at `at`.
    fn told(r: Result<(), V::Error>, at: usize) -> Read<(), V::Error> {
        r.map_err(|e| Error {
            kind: ErrorKind::Visitor(e),
            at,
        })
    }

    fn lift<T>(&mut self, r: Spanned<T, V::Error>) -> Read<T, V::Error> {
        match r {
            Ok((t, end)) => {
                self.pos = end;
                Ok(t)
            },
            Err((kind, at)) => Err(Error {
                kind,
                at,
            }),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        let hit = self.peek() == Some(c);
        self.pos += usize::from(hit);
        hit
    }

    fn expect(&mut self, c: u8, what: &'static str) -> Read<(), V::Error> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(self.err(ErrorKind::Expected(what)))
        }
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    /// A `#` comment up to, not including, its newline.
    fn comment(&mut self) -> Read<(), V::Error> {
        self.pos += 1;
        loop {
            match self.peek() {
                None | Some(b'\n') => return Ok(()),
                Some(b'\r') if self.b.get(self.pos + 1) == Some(&b'\n') => return Ok(()),
                Some(c) if (c < 0x20 && c != b'\t') || c == 0x7F => {
                    return Err(self.err(ErrorKind::ControlCharacter));
                },
                Some(_) => self.pos += 1,
            }
        }
    }

    /// A newline, or the end of the text.
    fn newline(&mut self) -> Read<bool, V::Error> {
        match self.peek() {
            None => Ok(true),
            Some(b'\n') => {
                self.pos += 1;
                Ok(true)
            },
            Some(b'\r') if self.b.get(self.pos + 1) == Some(&b'\n') => {
                self.pos += 2;
                Ok(true)
            },
            Some(b'\r') => Err(self.err(ErrorKind::BareCarriageReturn)),
            Some(_) => Ok(false),
        }
    }

    /// Spaces, newlines and comments, where an array allows them, and an
    /// inline table under TOML 1.1.
    fn blank(&mut self) -> Read<(), V::Error> {
        loop {
            self.ws();
            if self.peek() == Some(b'#') {
                self.comment()?;
            }
            if self.peek().is_none() || !self.newline()? {
                return Ok(());
            }
        }
    }

    pub(crate) fn document(mut self) -> Read<Document<'s, 'n>, V::Error> {
        loop {
            self.ws();
            match self.peek() {
                None => {
                    let used = self.index.len() as usize;
                    let (src, version, root) = (self.src, self.options.version, self.root);
                    let nodes = &self.index.into_nodes()[..used];
                    return Ok(Document::new(src, version, nodes, root));
                },
                Some(b'#') => self.comment()?,
                Some(b'\n' | b'\r') => {},
                Some(b'[') => self.header()?,
                Some(_) => {
                    let table = self.table;
                    let start = self.pos;
                    self.pair(table, 0)?;
                    if table == NONE {
                        let first = self.root.map_or(start, |r| r.0);
                        self.root = Some((first, self.pos));
                    } else {
                        self.index.close(table, self.pos);
                    }
                },
            }
            self.ws();
            if self.peek() == Some(b'#') {
                self.comment()?;
            }
            if !self.newline()? {
                return Err(self.err(ErrorKind::Expected("newline")));
            }
        }
    }

    fn header(&mut self) -> Read<(), V::Error> {
        let start = self.pos;
        self.pos += 1;
        let array = self.eat(b'[');
        self.ws();
        let at = self.pos;
        let path = key::path(self.src, at, self.options.version);
        let path = self.lift(path)?;
        self.ws();
        self.expect(b']', "]")?;
        if array {
            self.expect(b']', "]]")?;
        }
        self.define_header(path, array)?;
        self.index.open(self.table, start);
        self.index.close(self.table, self.pos);
        let told = if array {
            self.visitor.array_of_tables_header(path)
        } else {
            self.visitor.table_header(path)
        };
        Self::told(told, start)
    }

    fn define_header(&mut self, path: KeyPath<'s>, array: bool) -> Read<(), V::Error> {
        let mut parent = NONE;
        let mut keys = path.keys().peekable();
        while let Some(k) = keys.next() {
            let last = keys.peek().is_none();
            let hash = k.hash();
            let at = k.raw().as_ptr() as usize - self.src.as_ptr() as usize;
            let refuse = |kind| {
                Err(Error {
                    kind,
                    at,
                })
            };
            let Some(n) = self.index.find(parent, &k, hash) else {
                parent = match (last, array) {
                    (false, _) => self.index.child(parent, &k, hash, Kind::Implicit)?,
                    (true, false) => self.index.child(parent, &k, hash, Kind::Header)?,
                    (true, true) => {
                        let a = self.index.child(parent, &k, hash, Kind::ArrayOfTables)?;
                        self.index.keyless(a, Kind::Element, at)?
                    },
                };
                continue;
            };
            parent = match (self.index.kind(n), last, array) {
                (Kind::Implicit | Kind::Header | Kind::Dotted, false, _) => n,
                (Kind::ArrayOfTables, false, _) => self.index.last_element(n),
                (Kind::Implicit, true, false) => {
                    self.index.set_kind(n, Kind::Header);
                    n
                },
                (Kind::ArrayOfTables, true, true) => self.index.keyless(n, Kind::Element, at)?,
                (Kind::Header, true, false) => return refuse(ErrorKind::DuplicateTable),
                _ => return refuse(ErrorKind::CannotExtend),
            };
        }
        self.table = parent;
        Ok(())
    }

    /// `key = value`, into `table`.
    fn pair(&mut self, table: u32, depth: u32) -> Read<(), V::Error> {
        let start = self.pos;
        let path = key::path(self.src, start, self.options.version);
        let path = self.lift(path)?;
        self.ws();
        self.expect(b'=', "=")?;
        self.ws();
        let mut parent = table;
        let mut keys = path.keys().peekable();
        while let Some(k) = keys.next() {
            let last = keys.peek().is_none();
            let hash = k.hash();
            let at = k.raw().as_ptr() as usize - self.src.as_ptr() as usize;
            parent = match (self.index.find(parent, &k, hash), last) {
                (None, false) => self.index.child(parent, &k, hash, Kind::Dotted)?,
                (None, true) => self.index.child(parent, &k, hash, Kind::Value)?,
                (Some(n), false) if self.index.kind(n) == Kind::Dotted => n,
                (Some(_), false) => {
                    return Err(Error {
                        kind: ErrorKind::CannotExtend,
                        at,
                    });
                },
                // Broken on purpose, for the suite's control only; see
                // `tests/broken_on_purpose.rs`.
                #[cfg(tomlfuse_parse_fault = "duplicate_key")]
                (Some(n), true) => n,
                #[cfg(not(tomlfuse_parse_fault = "duplicate_key"))]
                (Some(_), true) => {
                    return Err(Error {
                        kind: ErrorKind::DuplicateKey,
                        at,
                    });
                },
            };
        }
        Self::told(self.visitor.key(path), start)?;
        self.value(parent, depth)
    }

    /// The value of `owner`, a key, an element or an item; an inline table
    /// fills `owner` with its keys, an array with its items.
    fn value(&mut self, owner: u32, depth: u32) -> Read<(), V::Error> {
        let at = self.pos;
        self.index.open(owner, at);
        match self.peek() {
            Some(b'[') => self.array(owner, depth + 1)?,
            Some(b'{') => self.inline_table(owner, depth + 1)?,
            _ => {
                let scalar = scalar_at(self.src, at, self.options.version);
                let scalar = self.lift(scalar)?;
                Self::told(self.visitor.scalar(scalar), at)?;
            },
        }
        self.index.close(owner, self.pos);
        Ok(())
    }

    fn deeper(&self, depth: u32) -> Read<(), V::Error> {
        if depth > self.options.max_depth {
            Err(self.err(ErrorKind::TooDeep))
        } else {
            Ok(())
        }
    }

    fn array(&mut self, owner: u32, depth: u32) -> Read<(), V::Error> {
        self.deeper(depth)?;
        Self::told(self.visitor.begin_array(), self.pos)?;
        self.pos += 1;
        loop {
            self.blank()?;
            if self.eat(b']') {
                break;
            }
            let kind = if self.peek() == Some(b'{') { Kind::Element } else { Kind::Item };
            let item = self.index.keyless(owner, kind, self.pos)?;
            self.value(item, depth)?;
            self.blank()?;
            if self.eat(b']') {
                break;
            }
            self.expect(b',', ", or ]")?;
        }
        Self::told(self.visitor.end_array(), self.pos - 1)
    }

    fn inline_table(&mut self, table: u32, depth: u32) -> Read<(), V::Error> {
        self.deeper(depth)?;
        Self::told(self.visitor.begin_table(), self.pos)?;
        self.pos += 1;
        let v11 = self.options.version == Version::V1_1_0;
        let gap = |p: &mut Self| {
            if v11 {
                return p.blank();
            }
            p.ws();
            Ok(())
        };
        gap(self)?;
        if !self.eat(b'}') {
            loop {
                self.pair(table, depth)?;
                gap(self)?;
                if self.eat(b'}') {
                    break;
                }
                self.expect(b',', ", or }")?;
                gap(self)?;
                if v11 && self.eat(b'}') {
                    break;
                }
            }
        }
        Self::told(self.visitor.end_table(), self.pos - 1)
    }
}
