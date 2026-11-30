//! The reader: one pass over the token stage's tokens, without recursion for
//! values.

use murre_core::{Text, Tok};

use crate::document::Document;
use crate::index::{Index, Kind, NONE};
use crate::key::{self, KeyPath};
use crate::lex::{
    Lexed,
    Lexer,
    BARE,
    COMMA,
    COMMENT,
    EOF,
    EQUALS,
    L_BRACE,
    L_BRACKET,
    NEWLINE,
    R_BRACE,
    R_BRACKET,
};
use crate::{number, string, Error, ErrorKind, Node, Options, Scalar, Version, Visitor};

type Read<T, E> = Result<T, Error<E>>;

/// The scalar value where `lx` is, a string of any quoting, a number, a boolean
/// or a date and time; leaves it after the value.
pub(crate) fn scalar<'s, E>(lx: &mut Lexer<'s>) -> Lexed<Scalar<'s>, E> {
    let start = lx.at();
    let t = lx.value()?;
    let text = lx.text().str();
    if t.tok != BARE {
        return Ok(Scalar::String(string::of_token(text, t)));
    }
    let word = &text.as_bytes()[t.span.start.at() .. t.span.end.at()];
    number::scalar(word, lx.version()).map_err(|kind| (kind, start))
}

pub(crate) struct Parser<'s, 'n, 'v, V> {
    lex:     Lexer<'s>,
    options: Options,
    index:   Index<'s, 'n>,
    visitor: &'v mut V,
    /// The table pairs go into: the root (`NONE`) until the first header.
    table:   u32,
    /// Where the root's first pair starts and its last pair ends.
    root:    Option<(usize, usize)>,
}

impl<'s, 'n, 'v, V: Visitor<'s>> Parser<'s, 'n, 'v, V> {
    pub(crate) fn new(
        text: Text<'s>,
        options: Options,
        nodes: &'n mut [Node],
        visitor: &'v mut V,
    ) -> Self {
        Self {
            lex: Lexer::document(text, options.version),
            options,
            index: Index::new(text.str(), nodes),
            visitor,
            table: NONE,
            root: None,
        }
    }

    const fn at(&self) -> usize {
        self.lex.at()
    }

    const fn err(&self, kind: ErrorKind<V::Error>) -> Error<V::Error> {
        Error {
            kind,
            at: self.at(),
        }
    }

    /// What the visitor said of an event noticed at `at`.
    fn told(r: Result<(), V::Error>, at: usize) -> Read<(), V::Error> {
        r.map_err(|e| {
            Error {
                kind: ErrorKind::Visitor(e),
                at,
            }
        })
    }

    /// A step of the token stage, its refusal made an error.
    fn lift<T>(r: Lexed<T, V::Error>) -> Read<T, V::Error> {
        r.map_err(|(kind, at)| {
            Error {
                kind,
                at,
            }
        })
    }

    fn eat(&mut self, tok: Tok) -> bool {
        self.lex.punct(tok).is_some()
    }

    fn expect(&mut self, tok: Tok, what: &'static str) -> Read<(), V::Error> {
        if self.eat(tok) {
            Ok(())
        } else {
            Err(self.err(ErrorKind::Expected(what)))
        }
    }

    fn ws(&mut self) {
        self.lex.space();
    }

    /// A comment, where one is next.
    fn comment(&mut self) -> Read<(), V::Error> {
        Self::lift(self.lex.comment()).map(drop)
    }

    /// A newline, or the end of the text.
    fn newline(&mut self) -> Read<bool, V::Error> {
        if self.lex.ahead() == EOF {
            return Ok(true);
        }
        Self::lift(self.lex.newline()).map(|t| t.is_some())
    }

    /// Spaces, newlines and comments, where an array allows them, and an
    /// inline table under TOML 1.1.
    fn blank(&mut self) -> Read<(), V::Error> {
        loop {
            self.ws();
            self.comment()?;
            if self.lex.ahead() == EOF || !self.newline()? {
                return Ok(());
            }
        }
    }

    pub(crate) fn document(mut self) -> Read<Document<'s, 'n>, V::Error> {
        loop {
            self.ws();
            match self.lex.ahead() {
                EOF => {
                    let used = self.index.len() as usize;
                    let src = self.lex.text().str();
                    let (version, span) = (self.options.version, self.root);
                    let (root, steps) = (self.index.root(), self.index.steps());
                    let nodes = &self.index.into_nodes()[.. used];
                    return Ok(Document::new(src, version, nodes, span, root, steps));
                },
                COMMENT => self.comment()?,
                NEWLINE => {},
                L_BRACKET => self.header()?,
                _ => {
                    let table = self.table;
                    let start = self.at();
                    self.pair(table, 0)?;
                    if table == NONE {
                        let first = self.root.map_or(start, |r| r.0);
                        self.root = Some((first, self.at()));
                    } else {
                        self.index.close(table, self.at());
                    }
                },
            }
            self.ws();
            self.comment()?;
            if !self.newline()? {
                return Err(self.err(ErrorKind::Expected("newline")));
            }
        }
    }

    fn header(&mut self) -> Read<(), V::Error> {
        let start = self.at();
        self.eat(L_BRACKET);
        let array = self.eat(L_BRACKET);
        self.ws();
        let path = Self::lift(key::path(&mut self.lex))?;
        self.ws();
        self.expect(R_BRACKET, "]")?;
        if array {
            self.expect(R_BRACKET, "]]")?;
        }
        self.define_header(path, array)?;
        self.index.open(self.table, start);
        self.index.close(self.table, self.at());
        let told = if array {
            self.visitor.array_of_tables_header(path)
        } else {
            self.visitor.table_header(path)
        };
        Self::told(told, start)
    }

    fn define_header(&mut self, path: KeyPath<'s>, array: bool) -> Read<(), V::Error> {
        let src = self.lex.text().str();
        let mut parent = NONE;
        let mut keys = path.keys().peekable();
        while let Some(k) = keys.next() {
            let last = keys.peek().is_none();
            let hash = k.hash();
            let at = k.raw().as_ptr() as usize - src.as_ptr() as usize;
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
        let start = self.at();
        let src = self.lex.text().str();
        let path = Self::lift(key::path(&mut self.lex))?;
        self.ws();
        self.expect(EQUALS, "=")?;
        self.ws();
        let mut parent = table;
        let mut keys = path.keys().peekable();
        while let Some(k) = keys.next() {
            let last = keys.peek().is_none();
            let hash = k.hash();
            let at = k.raw().as_ptr() as usize - src.as_ptr() as usize;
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
            let at = self.at();
            self.index.open(target, at);
            let mut closed = match self.lex.ahead() {
                tok @ (L_BRACKET | L_BRACE) => {
                    depth += 1;
                    self.deeper(depth)?;
                    let begun = if tok == L_BRACKET {
                        self.visitor.begin_array()
                    } else {
                        self.visitor.begin_table()
                    };
                    Self::told(begun, at)?;
                    self.eat(tok);
                    self.index.set_up(target, open);
                    open = target;
                    false
                },
                _ => {
                    let value = Self::lift(scalar(&mut self.lex))?;
                    Self::told(self.visitor.scalar(value), at)?;
                    self.index.close(target, self.at());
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
                let mut finished = false;
                if array {
                    self.blank()?;
                    if self.eat(R_BRACKET) {
                        finished = true;
                    } else if closed {
                        self.expect(COMMA, ", or ]")?;
                        self.blank()?;
                        finished = self.eat(R_BRACKET);
                    }
                    if !finished {
                        let kind =
                            if self.lex.ahead() == L_BRACE { Kind::Element } else { Kind::Item };
                        target = self.index.keyless(open, kind, self.at())?;
                        break;
                    }
                } else {
                    self.gap()?;
                    if self.eat(R_BRACE) {
                        finished = true;
                    } else if closed {
                        self.expect(COMMA, ", or }")?;
                        self.gap()?;
                        finished = self.options.version == Version::V1_1_0 && self.eat(R_BRACE);
                    }
                    if !finished {
                        target = self.pair_head(open)?;
                        break;
                    }
                }
                let ended = if array { self.visitor.end_array() } else { self.visitor.end_table() };
                Self::told(ended, self.at() - 1)?;
                let done = open;
                open = self.index.up(done);
                self.index.close(done, self.at());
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
