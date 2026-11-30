//! Strings: validated by the token stage, decoded only when asked.

use crate::lex::{Token, BASIC, ML_BASIC, ML_LITERAL};

/// Which of the four string forms a [`Str`] was written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrKind {
    /// `"..."`, with escapes.
    Basic,
    /// `'...'`, taken as written. A bare key reads as this kind too.
    Literal,
    /// `"""..."""`, with escapes and line-ending backslashes.
    MlBasic,
    /// `'''...'''`, taken as written.
    MlLiteral,
}

/// A string value or key: a span of the caller's text, already validated.
///
/// The span is the content between the delimiters, with the newline right
/// after an opening `"""` or `'''` left out. Nothing is decoded until
/// [`Str::chars`], [`Str::as_borrowed`] or [`Str::decode_into`] is called.
/// A CRLF inside a multi-line string decodes as LF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Str<'s> {
    raw:  &'s str,
    kind: StrKind,
}

impl<'s> Str<'s> {
    pub(crate) const fn new(raw: &'s str, kind: StrKind) -> Self {
        Self {
            raw,
            kind,
        }
    }

    /// The content as written, escapes and all.
    pub const fn raw(&self) -> &'s str {
        self.raw
    }

    /// The form it was written in.
    pub const fn kind(&self) -> StrKind {
        self.kind
    }

    const fn escapes(&self) -> bool {
        matches!(self.kind, StrKind::Basic | StrKind::MlBasic)
    }

    /// The decoded characters, one at a time, with no buffer.
    pub const fn chars(&self) -> StrChars<'s> {
        StrChars {
            rest:    self.raw,
            escapes: self.escapes(),
        }
    }

    /// The decoded string as a borrow of the text, where decoding changes
    /// nothing: no escape and no CRLF in it.
    pub fn as_borrowed(&self) -> Option<&'s str> {
        let ml = matches!(self.kind, StrKind::MlBasic | StrKind::MlLiteral);
        let b = self.raw.as_bytes();
        if (self.escapes() && b.contains(&b'\\')) || (ml && b.contains(&b'\r')) {
            None
        } else {
            Some(self.raw)
        }
    }

    /// The decoded length in bytes.
    pub fn decoded_len(&self) -> usize {
        self.chars().map(char::len_utf8).sum()
    }

    /// Decodes into `buf`, or gives the size in bytes it needs when `buf` is
    /// shorter than that.
    pub fn decode_into<'b>(&self, buf: &'b mut [u8]) -> Result<&'b str, usize> {
        let need = self.decoded_len();
        if need > buf.len() {
            return Err(need);
        }
        let mut at = 0;
        for c in self.chars() {
            at += c.encode_utf8(&mut buf[at ..]).len();
        }
        core::str::from_utf8(&buf[.. at]).map_err(|_| need)
    }

    /// Equal as decoded strings, whatever forms the two were written in.
    pub fn eq_decoded(&self, other: &Str<'_>) -> bool {
        self.chars().eq(other.chars())
    }
}

/// The decoded characters of a [`Str`].
#[derive(Clone, Debug)]
pub struct StrChars<'s> {
    rest:    &'s str,
    escapes: bool,
}

fn hex(s: &str) -> u32 {
    u32::from_str_radix(s, 16).unwrap_or(0xFFFD)
}

impl Iterator for StrChars<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        loop {
            let mut it = self.rest.chars();
            let c = it.next()?;
            self.rest = it.as_str();
            if c == '\r' && self.rest.starts_with('\n') {
                continue;
            }
            if !(self.escapes && c == '\\') {
                return Some(c);
            }
            let mut it = self.rest.chars();
            let e = it.next()?;
            self.rest = it.as_str();
            let width = match e {
                'b' => return Some('\u{8}'),
                't' => return Some('\t'),
                #[cfg(not(tomlfuse_parse_fault = "newline_escape"))]
                'n' => return Some('\n'),
                // Broken on purpose, for the suite's control only; see
                // `tests/broken_on_purpose.rs`.
                #[cfg(tomlfuse_parse_fault = "newline_escape")]
                'n' => return Some('N'),
                'f' => return Some('\u{c}'),
                'r' => return Some('\r'),
                'e' => return Some('\u{1b}'),
                '"' => return Some('"'),
                '\\' => return Some('\\'),
                'x' => 2,
                'u' => 4,
                'U' => 8,
                _ => {
                    // A line-ending backslash: drop every space, tab and
                    // newline up to the next other character.
                    self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
                    continue;
                },
            };
            let (digits, rest) = self.rest.split_at(width);
            self.rest = rest;
            return Some(char::from_u32(hex(digits)).unwrap_or('\u{FFFD}'));
        }
    }
}

/// The string a string token of `text` holds: its content between the
/// delimiters, with the newline right after an opening `"""` or `'''` left out.
pub(crate) fn of_token(text: &str, t: Token) -> Str<'_> {
    let s = &text[t.span.start.at() .. t.span.end.at()];
    let (quotes, kind) = match t.tok {
        BASIC => (1, StrKind::Basic),
        ML_BASIC => (3, StrKind::MlBasic),
        ML_LITERAL => (3, StrKind::MlLiteral),
        _ => (1, StrKind::Literal),
    };
    let body = &s[quotes .. s.len() - quotes];
    let body = match quotes {
        3 => {
            body.strip_prefix("\r\n")
                .or_else(|| body.strip_prefix('\n'))
                .unwrap_or(body)
        },
        _ => body,
    };
    Str::new(body, kind)
}
