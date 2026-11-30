//! The token stage: TOML read into tokens of murre-core's vocabulary, one at a
//! time.
//!
//! A token is a `Tok` of TOML's own numbering over a `Span` of the text;
//! whitespace, newlines and comments come out as `Trivia`, flagged as
//! murre-core flags them. The stage holds no store: the reader asks for the
//! token it expects next, a key where a key stands and a value where a value
//! does, since TOML reads `1.5` as two keys and a dot before `=` and as one
//! float after it. Every byte the reader is handed is in exactly one token or
//! trivia token, so their bytes in order are the text.

use murre_core::count::count_of;
use murre_core::{Cursor, Flags, Offset, Span, Text, Tok, Trivia};
use notko::Maybe;

use crate::{datetime, ErrorKind, Version};

/// The end of the text, token 0 as in every murre language.
pub(crate) const EOF: Tok = murre_core::EOF;
/// A run of spaces and tabs.
pub(crate) const SPACE: Tok = Tok(1);
/// A line feed, or a carriage return and a line feed.
pub(crate) const NEWLINE: Tok = Tok(2);
/// A `#` comment up to, not including, its newline.
pub(crate) const COMMENT: Tok = Tok(3);
/// `[`
pub(crate) const L_BRACKET: Tok = Tok(4);
/// `]`
pub(crate) const R_BRACKET: Tok = Tok(5);
/// `{`
pub(crate) const L_BRACE: Tok = Tok(6);
/// `}`
pub(crate) const R_BRACE: Tok = Tok(7);
/// `=`
pub(crate) const EQUALS: Tok = Tok(8);
/// `,`
pub(crate) const COMMA: Tok = Tok(9);
/// `.`
pub(crate) const DOT: Tok = Tok(10);
/// A bare key where a key stands; a number, a boolean or a date and time where
/// a value does.
pub(crate) const BARE: Tok = Tok(11);
/// `"..."`
pub(crate) const BASIC: Tok = Tok(12);
/// `'...'`
pub(crate) const LITERAL: Tok = Tok(13);
/// `"""..."""`
pub(crate) const ML_BASIC: Tok = Tok(14);
/// `'''...'''`
pub(crate) const ML_LITERAL: Tok = Tok(15);

/// A significant token: its id and the bytes it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) tok:  Tok,
    pub(crate) span: Span,
}

/// What a token stage step gives: the token, or why the text was refused and at
/// which byte.
pub(crate) type Lexed<T, E> = Result<T, (ErrorKind<E>, usize)>;

/// The token stage over one admitted text, at a position the reader moves
/// forward. A copy is a look ahead that the original never took.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lexer<'s> {
    text:    Text<'s>,
    cur:     Cursor<'s>,
    version: Version,
}

fn control(b: u8) -> bool {
    (b < 0x20 && b != b'\t') || b == 0x7F
}

pub(crate) fn bare_key(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

fn bare_value(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b':' | b'+' | b'-')
}

impl<'s> Lexer<'s> {
    /// The stage at the start of `text`.
    pub(crate) const fn new(text: Text<'s>, version: Version) -> Self {
        Self {
            text,
            cur: Cursor::new(text),
            version,
        }
    }

    /// The stage at the start of a whole document, past a leading byte order
    /// mark.
    pub(crate) fn document(text: Text<'s>, version: Version) -> Self {
        let mut lx = Self::new(text, version);
        if text.str().starts_with('\u{feff}') {
            lx.cur.bump_char();
        }
        lx
    }

    /// The text.
    pub(crate) const fn text(&self) -> Text<'s> {
        self.text
    }

    /// The version of TOML it reads against.
    pub(crate) const fn version(&self) -> Version {
        self.version
    }

    /// Which token starts where it is, by its first byte, without taking it:
    /// `EOF` at the end, the trivia and punctuation by their ids, and `BARE`
    /// for anything else, a key, a value or a byte that starts nothing, which
    /// the read that takes it says.
    pub(crate) const fn ahead(&self) -> Tok {
        match self.peek() {
            None => EOF,
            Some(b' ' | b'\t') => SPACE,
            Some(b'\n' | b'\r') => NEWLINE,
            Some(b'#') => COMMENT,
            Some(b'[') => L_BRACKET,
            Some(b']') => R_BRACKET,
            Some(b'{') => L_BRACE,
            Some(b'}') => R_BRACE,
            Some(b'=') => EQUALS,
            Some(b',') => COMMA,
            Some(b'.') => DOT,
            Some(_) => BARE,
        }
    }

    /// The byte offset it is at.
    pub(crate) const fn at(&self) -> usize {
        self.cur.offset().at()
    }

    /// The byte `ahead` bytes on, none past the end.
    pub(crate) const fn byte(&self, ahead: usize) -> Option<u8> {
        match self.cur.byte(ahead) {
            Maybe::Is(b) => Some(b.raw() as u8),
            Maybe::Isnt => None,
        }
    }

    /// The next byte, none at the end.
    pub(crate) const fn peek(&self) -> Option<u8> {
        self.byte(0)
    }

    fn bump(&mut self, n: usize) {
        for _ in 0 .. n {
            self.cur.bump_byte();
        }
    }

    /// The span from `start` to where it is now.
    fn since(&self, start: usize) -> Span {
        Span {
            start: Offset::new(count_of(start)),
            end:   self.cur.offset(),
        }
    }

    fn trivia(&self, tok: Tok, start: usize, flags: Flags) -> Trivia {
        Trivia {
            tok,
            len: count_of(self.at() - start),
            flags: Flags::TRIVIA.with(flags),
        }
    }

    /// A run of spaces and tabs, none where the next byte is neither.
    pub(crate) fn space(&mut self) -> Option<Trivia> {
        let start = self.at();
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.bump(1);
        }
        (self.at() > start).then(|| self.trivia(SPACE, start, Flags::NONE))
    }

    /// A `#` comment, none where the next byte is no `#`. A control character
    /// in it is refused where it stands.
    pub(crate) fn comment<E>(&mut self) -> Lexed<Option<Trivia>, E> {
        if self.peek() != Some(b'#') {
            return Ok(None);
        }
        let start = self.at();
        self.bump(1);
        loop {
            match self.peek() {
                None | Some(b'\n') => break,
                Some(b'\r') if self.byte(1) == Some(b'\n') => break,
                Some(c) if control(c) => return Err((ErrorKind::ControlCharacter, self.at())),
                Some(_) => self.bump(1),
            }
        }
        Ok(Some(self.trivia(COMMENT, start, Flags::COMMENT)))
    }

    /// A newline, none where the next bytes are none. A carriage return with no
    /// line feed after it is refused.
    pub(crate) fn newline<E>(&mut self) -> Lexed<Option<Trivia>, E> {
        let start = self.at();
        match self.peek() {
            Some(b'\n') => self.bump(1),
            Some(b'\r') if self.byte(1) == Some(b'\n') => self.bump(2),
            Some(b'\r') => return Err((ErrorKind::BareCarriageReturn, start)),
            _ => return Ok(None),
        }
        Ok(Some(self.trivia(NEWLINE, start, Flags::NONE)))
    }

    /// The one-byte token `tok` where it is next, taken; none otherwise.
    pub(crate) fn punct(&mut self, tok: Tok) -> Option<Token> {
        let want = match tok {
            L_BRACKET => b'[',
            R_BRACKET => b']',
            L_BRACE => b'{',
            R_BRACE => b'}',
            EQUALS => b'=',
            COMMA => b',',
            DOT => b'.',
            _ => return None,
        };
        if self.peek() != Some(want) {
            return None;
        }
        let start = self.at();
        self.bump(1);
        Some(Token {
            tok,
            span: self.since(start),
        })
    }

    /// One key: bare, `"basic"` or `'literal'`.
    pub(crate) fn key<E>(&mut self) -> Lexed<Token, E> {
        let start = self.at();
        let tok = match self.peek() {
            Some(b'"') => self.basic()?,
            Some(b'\'') => self.literal()?,
            Some(c) if bare_key(c) => {
                while self.peek().is_some_and(bare_key) {
                    self.bump(1);
                }
                BARE
            },
            _ => return Err((ErrorKind::Expected("key"), start)),
        };
        Ok(Token {
            tok,
            span: self.since(start),
        })
    }

    /// One scalar value: a string of any quoting, or a bare word that a number,
    /// a boolean or a date and time is read from. A date, a space and a time
    /// are one word.
    pub(crate) fn value<E>(&mut self) -> Lexed<Token, E> {
        let start = self.at();
        let tok = match self.peek() {
            Some(q @ (b'"' | b'\'')) if self.byte(1) == Some(q) && self.byte(2) == Some(q) => {
                self.multiline(q)?
            },
            Some(b'"') => self.basic()?,
            Some(b'\'') => self.literal()?,
            _ => {
                self.word();
                if self.at() == start {
                    return Err((ErrorKind::Expected("value"), start));
                }
                BARE
            },
        };
        Ok(Token {
            tok,
            span: self.since(start),
        })
    }

    fn word(&mut self) {
        let start = self.at();
        while self.peek().is_some_and(bare_value) {
            self.bump(1);
        }
        let digit = |b: Option<u8>| b.is_some_and(|b| b.is_ascii_digit());
        let t = &self.text.bytes()[start .. self.at()];
        if t.len() == 10
            && datetime::looks_like(t)
            && self.peek() == Some(b' ')
            && digit(self.byte(1))
            && digit(self.byte(2))
            && self.byte(3) == Some(b':')
        {
            self.bump(1);
            while self.peek().is_some_and(bare_value) {
                self.bump(1);
            }
        }
    }

    /// An escape whose backslash is next, held to the version's escapes.
    fn escape<E>(&mut self) -> Lexed<(), E> {
        let at = self.at();
        let v = self.version;
        let width = match self.byte(1) {
            Some(b'b' | b't' | b'n' | b'f' | b'r' | b'"' | b'\\') => 0,
            Some(b'e') if v == Version::V1_1_0 => 0,
            Some(b'x') if v == Version::V1_1_0 => 2,
            Some(b'u') => 4,
            Some(b'U') => 8,
            _ => return Err((ErrorKind::InvalidEscape, at)),
        };
        let mut n: u32 = 0;
        for i in 0 .. width {
            match self.byte(2 + i).and_then(|d| (d as char).to_digit(16)) {
                Some(d) => n = n * 16 + d,
                None => return Err((ErrorKind::InvalidUnicodeEscape, at)),
            }
        }
        if width > 0 && char::from_u32(n).is_none() {
            return Err((ErrorKind::InvalidUnicodeEscape, at));
        }
        self.bump(2 + width);
        Ok(())
    }

    /// A `"..."` string, its opening quote next.
    fn basic<E>(&mut self) -> Lexed<Tok, E> {
        self.bump(1);
        loop {
            match self.peek() {
                None | Some(b'\n') => return Err((ErrorKind::UnterminatedString, self.at())),
                Some(b'"') => {
                    self.bump(1);
                    return Ok(BASIC);
                },
                Some(b'\\') => self.escape()?,
                Some(c) if control(c) => return Err((ErrorKind::ControlCharacter, self.at())),
                Some(_) => self.bump(1),
            }
        }
    }

    /// A `'...'` string, its opening quote next.
    fn literal<E>(&mut self) -> Lexed<Tok, E> {
        self.bump(1);
        loop {
            match self.peek() {
                None | Some(b'\n') => return Err((ErrorKind::UnterminatedString, self.at())),
                Some(b'\'') => {
                    self.bump(1);
                    return Ok(LITERAL);
                },
                Some(c) if control(c) => return Err((ErrorKind::ControlCharacter, self.at())),
                Some(_) => self.bump(1),
            }
        }
    }

    /// The length of the newline next, none where there is none.
    fn newline_len(&self, ahead: usize) -> Option<usize> {
        match self.byte(ahead) {
            Some(b'\n') => Some(1),
            Some(b'\r') if self.byte(ahead + 1) == Some(b'\n') => Some(2),
            _ => None,
        }
    }

    /// A `"""..."""` or `'''...'''` string, its opening quotes next.
    fn multiline<E>(&mut self, quote: u8) -> Lexed<Tok, E> {
        let escapes = quote == b'"';
        self.bump(3);
        loop {
            match self.peek() {
                None => return Err((ErrorKind::UnterminatedString, self.at())),
                Some(q) if q == quote => {
                    let mut run = 0;
                    while self.byte(run) == Some(quote) {
                        run += 1;
                    }
                    if run > 5 {
                        return Err((ErrorKind::Expected("end of string"), self.at() + 5));
                    }
                    self.bump(run);
                    if run >= 3 {
                        return Ok(if escapes { ML_BASIC } else { ML_LITERAL });
                    }
                },
                Some(b'\\') if escapes => {
                    let mut j = 1;
                    while matches!(self.byte(j), Some(b' ' | b'\t')) {
                        j += 1;
                    }
                    if let Some(n) = self.newline_len(j) {
                        self.bump(j + n);
                    } else if j > 1 {
                        return Err((ErrorKind::InvalidEscape, self.at()));
                    } else {
                        self.escape()?;
                    }
                },
                Some(b'\n') => self.bump(1),
                Some(b'\r') => {
                    match self.newline_len(0) {
                        Some(n) => self.bump(n),
                        None => return Err((ErrorKind::BareCarriageReturn, self.at())),
                    }
                },
                Some(c) if control(c) => return Err((ErrorKind::ControlCharacter, self.at())),
                Some(_) => self.bump(1),
            }
        }
    }
}

#[cfg(test)]
mod tests;
