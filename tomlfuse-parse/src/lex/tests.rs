use core::convert::Infallible;

use murre_core::count::index;
use murre_core::{Flags, Text, Tok, Trivia};
use notko::Outcome;

use super::*;

fn lexer(text: &str) -> Lexer<'_> {
    match Text::new(text) {
        Outcome::Ok(t) => Lexer::new(t, Version::V1_1_0),
        Outcome::Err(_) => unreachable!("a test text is short"),
    }
}

/// The tokens of a text, each id and length, up to 32 of them.
struct Tokens {
    all: [(Tok, usize); 32],
    n:   usize,
}

impl Tokens {
    fn push(&mut self, tok: Tok, len: usize) {
        self.all[self.n] = (tok, len);
        self.n += 1;
    }

    fn trivia(&mut self, t: Option<Trivia>) -> bool {
        t.map(|t| self.push(t.tok, index(t.len))).is_some()
    }

    fn get(&self) -> &[(Tok, usize)] {
        &self.all[.. self.n]
    }
}

/// Every token and trivia token of `text`, as a reader in a line of pairs asks
/// for them: a key where a line or a dotted key goes on, a value after `=`.
fn tokens(text: &str) -> Tokens {
    let mut lx = lexer(text);
    let mut out = Tokens {
        all: [(EOF, 0); 32],
        n:   0,
    };
    let mut value = false;
    while lx.peek().is_some() {
        if out.trivia(lx.space()) || out.trivia(lx.comment::<Infallible>().unwrap()) {
            continue;
        }
        if out.trivia(lx.newline::<Infallible>().unwrap()) {
            value = false;
            continue;
        }
        let t = match lx.punct(EQUALS).or_else(|| lx.punct(DOT)) {
            Some(t) => {
                value = t.tok == EQUALS;
                t
            },
            None if value => lx.value::<Infallible>().unwrap(),
            None => lx.key::<Infallible>().unwrap(),
        };
        out.push(t.tok, t.span.end.at() - t.span.start.at());
    }
    out
}

#[test]
fn every_byte_is_in_exactly_one_token() {
    let text = "a.\"b\" = 1.5 # note\r\nc = \"\"\"x\ny\"\"\"\n";
    let lens: usize = tokens(text).get().iter().map(|t| t.1).sum();
    assert_eq!(lens, text.len());
}

#[test]
fn a_number_with_a_dot_is_one_value_and_two_keys() {
    assert_eq!(tokens("1.5 = 1.5").get(), [
        (BARE, 1),
        (DOT, 1),
        (BARE, 1),
        (SPACE, 1),
        (EQUALS, 1),
        (SPACE, 1),
        (BARE, 3)
    ]);
}

#[test]
fn a_date_a_space_and_a_time_are_one_value() {
    assert_eq!(
        tokens("d = 1979-05-27 07:32:00Z").get().last(),
        Some(&(BARE, 20))
    );
}

#[test]
fn three_quotes_open_a_string_of_lines_as_a_value_and_an_empty_key_as_a_key() {
    assert_eq!(tokens("k = '''a'''").get().last(), Some(&(ML_LITERAL, 7)));
    let mut lx = lexer("\"\"\"a\"\"\"");
    let key = lx.key::<Infallible>().unwrap();
    assert_eq!((key.tok, key.span.end.at()), (BASIC, 2));
}

#[test]
fn trivia_carries_murres_flags() {
    let mut lx = lexer("  # c\n");
    let space = lx.space().unwrap();
    let comment = lx.comment::<Infallible>().unwrap().unwrap();
    let newline = lx.newline::<Infallible>().unwrap().unwrap();
    assert_eq!(space.flags, Flags::TRIVIA);
    assert_eq!(comment.flags, Flags::TRIVIA.with(Flags::COMMENT));
    assert_eq!(newline.flags, Flags::TRIVIA);
    assert_eq!(
        (space.tok, comment.tok, newline.tok),
        (SPACE, COMMENT, NEWLINE)
    );
}

#[test]
fn a_bare_carriage_return_is_refused_where_it_stands() {
    let mut lx = lexer("\rx");
    assert_eq!(
        lx.newline::<Infallible>(),
        Err((ErrorKind::BareCarriageReturn, 0))
    );
}

#[test]
fn a_control_character_in_a_comment_is_refused_at_its_byte() {
    let mut lx = lexer("# a\u{1}b");
    assert_eq!(
        lx.comment::<Infallible>(),
        Err((ErrorKind::ControlCharacter, 3))
    );
}

#[test]
fn a_byte_order_mark_is_before_the_first_token() {
    let Outcome::Ok(text) = Text::new("\u{feff}a") else {
        unreachable!()
    };
    assert_eq!(Lexer::document(text, Version::V1_1_0).at(), 3);
    assert_eq!(lexer("\u{feff}a").at(), 0);
}

#[test]
fn a_value_where_none_starts_is_refused_where_it_was_due() {
    let mut lx = lexer("]");
    assert_eq!(
        lx.value::<Infallible>(),
        Err((ErrorKind::Expected("value"), 0))
    );
}
