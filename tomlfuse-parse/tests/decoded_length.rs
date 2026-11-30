//! A decoded string is never longer than its source, so a buffer as long as
//! the text always holds every string decoded out of it. Held here over every
//! escape TOML 1.1.0 has, each Unicode scalar value through every escape that
//! can name it, and the line-ending backslash of a multi-line string.

use std::convert::Infallible;

use tomlfuse_parse::{nodes_for, parse, Node, Options, Scalar, Version, Visitor};

/// The decoded and source lengths of every string a document holds.
#[derive(Default)]
struct Lengths(Vec<(usize, usize)>);

impl<'s> Visitor<'s> for Lengths {
    type Error = Infallible;

    fn scalar(&mut self, value: Scalar<'s>) -> Result<(), Infallible> {
        if let Scalar::String(s) = value {
            self.0.push((s.decoded_len(), s.raw().len()));
        }
        Ok(())
    }
}

/// Reads `s = <value>` and gives the decoded and source length of the string.
fn lengths(value: &str) -> (usize, usize) {
    let text = format!("s = {value}\n");
    let mut nodes = vec![Node::EMPTY; nodes_for(text.len())];
    let mut l = Lengths::default();
    parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut nodes[..],
        &mut l,
    )
    .unwrap_or_else(|e| panic!("{value}: {e}"));
    assert_eq!(l.0.len(), 1, "{value}");
    l.0[0]
}

fn holds(value: &str) {
    let (decoded, source) = lengths(value);
    assert!(
        decoded <= source,
        "{value} decodes to {decoded} bytes from {source}"
    );
}

#[test]
fn every_single_character_escape_decodes_no_longer_than_it_is_written() {
    for e in ["\\b", "\\t", "\\n", "\\f", "\\r", "\\\"", "\\\\", "\\e"] {
        holds(&format!("\"{e}\""));
        holds(&format!("\"\"\"{e}\"\"\""));
    }
}

#[test]
fn every_scalar_value_through_every_escape_that_names_it_decodes_no_longer() {
    let mut checked = 0usize;
    for c in (0u32 ..= 0x10_FFFF).filter_map(char::from_u32) {
        let n = c as u32;
        let mut forms = vec![format!("\\U{n:08X}")];
        if n <= 0xFFFF {
            forms.push(format!("\\u{n:04X}"));
        }
        if n <= 0xFF {
            forms.push(format!("\\x{n:02X}"));
        }
        for f in forms {
            let (decoded, source) = lengths(&format!("\"{f}\""));
            // The quotes are not part of the string's source span.
            assert!(
                decoded <= source,
                "{f} decodes to {decoded} bytes from {source}"
            );
            assert_eq!(decoded, c.len_utf8(), "{f}");
            checked += 1;
        }
    }
    // Every scalar value through `\U`, the BMP's through `\u`, and the first
    // 256 through `\x`.
    assert_eq!(checked, 1_112_064 + 63_488 + 256);
}

#[test]
fn a_line_ending_backslash_removes_bytes() {
    let (decoded, source) = lengths("\"\"\"a\\\n    \n  b\"\"\"");
    assert_eq!(decoded, 2);
    assert!(decoded < source);
}
