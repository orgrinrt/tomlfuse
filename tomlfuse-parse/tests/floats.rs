//! A float of any length is read, with or without underscores, and rounds to
//! the `f64` nearest its whole decimal value, however many of its digits come
//! after the ones that decide most floats.

use std::convert::Infallible;

use tomlfuse_parse::{nodes_for, parse, Node, Options, Scalar, Version, Visitor};

#[derive(Default)]
struct Float(Option<f64>);

impl<'s> Visitor<'s> for Float {
    type Error = Infallible;

    fn scalar(&mut self, value: Scalar<'s>) -> Result<(), Infallible> {
        if let Scalar::Float(f) = value {
            self.0 = Some(f);
        }
        Ok(())
    }
}

fn float(value: &str) -> f64 {
    let text = format!("f = {value}\n");
    let mut nodes = vec![Node::EMPTY; nodes_for(text.len())];
    let mut f = Float::default();
    parse(
        text.as_bytes(),
        Options::new(Version::V1_1_0),
        &mut nodes,
        &mut f,
    )
    .unwrap_or_else(|e| panic!("{}: {e}", &value[..value.len().min(40)]));
    f.0.expect("a float was read")
}

/// `digits` with an underscore between every pair, which TOML allows.
fn underscored(digits: &str) -> String {
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 {
            out.push('_');
        }
        out.push(c);
    }
    out
}

#[test]
fn a_float_with_a_thousand_zeros_after_its_point_is_read() {
    let zeros = "0".repeat(1100);
    assert_eq!(float(&format!("1.{zeros}")), 1.0);
    assert_eq!(float(&format!("1.{}", underscored(&zeros))), 1.0);
}

#[test]
fn a_float_whose_only_nonzero_digit_comes_after_a_thousand_zeros_is_read() {
    let zeros = "0".repeat(1100);
    // 1e-1101 is far below the smallest subnormal and rounds to zero.
    assert_eq!(float(&format!("0.{zeros}1")), 0.0);
    assert_eq!(
        float(&format!("0.{}", underscored(&format!("{zeros}1")))),
        0.0
    );
    assert_eq!(
        float(&format!("-0.{zeros}1")).to_bits(),
        (-0.0f64).to_bits()
    );
}

#[test]
fn a_digit_past_the_ones_kept_still_breaks_a_tie() {
    // 2^53 + 1 lies halfway between two floats; alone it rounds to even, and
    // any nonzero digit after it, however far, rounds it up.
    let tie = "9007199254740993";
    let far = format!("{tie}.{}1", "0".repeat(800));
    for (value, expected) in [
        (format!("{tie}.0"), 9_007_199_254_740_992.0),
        (far.clone(), 9_007_199_254_740_994.0),
        (format!("{}.0", underscored(tie)), 9_007_199_254_740_992.0),
        (
            format!(
                "{}.{}",
                underscored(tie),
                underscored(&far[tie.len() + 1..])
            ),
            9_007_199_254_740_994.0,
        ),
    ] {
        assert_eq!(float(&value), expected, "{}", &value[..value.len().min(40)]);
    }
}

#[test]
fn underscores_never_change_the_value() {
    let long: String = (0..1500)
        .map(|i| char::from(b'0' + (i * 7 % 10) as u8))
        .collect();
    for value in [
        format!("3.{long}"),
        format!("{}.5", &long[1..400]),
        format!("1.{long}e-300"),
        format!("1.{long}e+300"),
        format!("-2.{long}E5"),
    ] {
        let plain = float(&value);
        let (mantissa, exponent) = value.split_at(value.find(['e', 'E']).unwrap_or(value.len()));
        let (int, frac) = mantissa.split_once('.').expect("a point");
        let sign = if int.starts_with('-') { "-" } else { "" };
        let int = int.trim_start_matches('-');
        let with = format!("{sign}{}.{}{exponent}", underscored(int), underscored(frac));
        assert_eq!(float(&with).to_bits(), plain.to_bits(), "{}", &value[..40]);
    }
}
