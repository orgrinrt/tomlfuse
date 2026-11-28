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
                    let (src, version, span) = (self.src, self.options.version, self.root);
                    let (root, steps) = (self.index.root(), self.index.steps());
                    let nodes = &self.index.into_nodes()[..used];
                    return Ok(Document::new(src, version, nodes, span, root, steps));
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
        let key = self.pair_head(table)?;
        self.value(key, depth)
    }

    /// The `key =` of a pair in `table`, its nodes made; gives the key's node,
    /// whose value follows.
    fn pair_head(&mut self, table: u32) -> Read<u32, V::Error> {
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
        Ok(parent)
    }

    /// Spaces, and under TOML 1.1 newlines and comments, between the pairs
    /// of an inline table.
    fn gap(&mut self) -> Read<(), V::Error> {
        if self.options.version == Version::V1_1_0 {
            return self.blank();
        }
        self.ws();
        Ok(())
    }

    /// The value of `owner`, a key, an element or an item. An array fills
    /// its node with its items, an inline table with its keys.
    ///
    /// Nesting is read without recursion: the container open around each
    /// open container is kept in that container's own node until it closes,
    /// so the stack a read takes is the same at any depth.
    fn value(&mut self, owner: u32, depth: u32) -> Read<(), V::Error> {
        // The innermost container still open, `NONE` once back at `owner`'s
        // level, and how deep the value being read is.
        let mut open = NONE;
        let mut depth = depth;
        let mut target = owner;
        loop {
            let at = self.pos;
            self.index.open(target, at);
            let mut closed = match self.peek() {
                Some(c @ (b'[' | b'{')) => {
                    depth += 1;
                    self.deeper(depth)?;
                    let begun = if c == b'[' {
                        self.visitor.begin_array()
                    } else {
                        self.visitor.begin_table()
                    };
                    Self::told(begun, at)?;
                    self.pos += 1;
                    self.index.set_up(target, open);
                    open = target;
                    false
                },
                _ => {
                    let scalar = scalar_at(self.src, at, self.options.version);
                    let scalar = self.lift(scalar)?;
                    Self::told(self.visitor.scalar(scalar), at)?;
                    self.index.close(target, self.pos);
                    true
                },
            };
            // After a value or an opening, carry on in the innermost open
            // container until a value is due or `owner`'s value is done.
            loop {
                if open == NONE {
                    return Ok(());
                }
                let array = self.index.opens_with(open) == b'[';
                let ends = if array { b']' } else { b'}' };
                let mut finished = false;
                if array {
                    self.blank()?;
                    if self.eat(b']') {
                        finished = true;
                    } else if closed {
                        self.expect(b',', ", or ]")?;
                        self.blank()?;
                        finished = self.eat(b']');
                    }
                    if !finished {
                        let kind =
                            if self.peek() == Some(b'{') { Kind::Element } else { Kind::Item };
                        target = self.index.keyless(open, kind, self.pos)?;
                        break;
                    }
                } else {
                    self.gap()?;
                    if self.eat(b'}') {
                        finished = true;
                    } else if closed {
                        self.expect(b',', ", or }")?;
                        self.gap()?;
                        finished = self.options.version == Version::V1_1_0 && self.eat(b'}');
                    }
                    if !finished {
                        target = self.pair_head(open)?;
                        break;
                    }
                }
                let ended = if array { self.visitor.end_array() } else { self.visitor.end_table() };
                Self::told(ended, self.pos - 1)?;
                debug_assert_eq!(self.b[self.pos - 1], ends);
                let done = open;
                open = self.index.up(done);
                self.index.close(done, self.pos);
                depth -= 1;
                closed = true;
            }
        }
    }

    fn deeper(&self, depth: u32) -> Read<(), V::Error> {
        if depth > self.options.max_depth {
            Err(self.err(ErrorKind::TooDeep))
        } else {
            Ok(())
        }
    }
}
