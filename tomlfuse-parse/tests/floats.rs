//! A float of any length and any exponent is read, with or without
//! underscores, and rounds to the `f64` nearest its whole decimal value,
//! however many of its digits come after the ones that decide most floats.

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

#[test]
fn a_huge_exponent_against_a_long_run_of_zeros_rounds_by_their_sum() {
    // 0.(1 100 000 zeros)1e1200000 is 10^99999, far past the largest f64
    let zeros = "0".repeat(1_100_000);
    let mantissa = format!("0.{zeros}1");
    let underscored_mantissa = format!("0.{}", underscored(&format!("{zeros}1")));
    for (what, value) in [
        ("plain", format!("{mantissa}e1200000")),
        ("underscored mantissa", format!("{underscored_mantissa}e1200000")),
        ("underscored exponent", format!("{mantissa}e1_200_000")),
    ] {
        assert_eq!(float(&value), f64::INFINITY, "{what}");
    }
    // and the mirror, a long run of digits before the point against a huge
    // negative exponent, is 10^-99999, which rounds to zero
    let ones = "1".repeat(1_100_000);
    for (what, value) in [
        ("plain", format!("{ones}e-1200000")),
        ("underscored", format!("{}e-1_200_000", underscored(&ones))),
    ] {
        assert_eq!(float(&value), 0.0, "{what}");
    }
    // the controls: what they cancel to stays near one
    assert_eq!(float(&format!("{mantissa}e1100001")), 1.0);
    assert_eq!(float(&format!("{ones}e-1099999")), 1.111_111_111_111_111_2);
}

#[test]
fn an_exponent_past_every_integer_saturates_instead_of_wrapping() {
    let huge = "9".repeat(40);
    assert_eq!(float(&format!("1e{huge}")), f64::INFINITY);
    assert_eq!(float(&format!("1e-{huge}")), 0.0);
    assert_eq!(float(&format!("1.5e{}", underscored(&huge))), f64::INFINITY);
    assert_eq!(float(&format!("-1e{huge}")), f64::NEG_INFINITY);
}

/// A fixed sequence of bit patterns, the same on every run, so a mismatch is
/// found again by the same seed.
struct SplitMix(u64);

impl Iterator for SplitMix {
    type Item = u64;

    fn next(&mut self) -> Option<u64> {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        Some(z ^ (z >> 31))
    }
}

/// `text` reads to the bits `core`'s own parser gives it.
fn agrees_with_core(text: &str) {
    let want: f64 = text.parse().expect("core reads it");
    assert_eq!(float(text).to_bits(), want.to_bits(), "{text}");
}

#[test]
fn every_finite_float_reads_as_core_reads_it_in_four_lengths() {
    // every other pattern is masked to a subnormal, so they are met as often
    // as the normal ones
    let patterns = SplitMix(0x746F_6D6C_6675_7365)
        .enumerate()
        .map(|(i, bits)| if i % 2 == 0 { bits } else { bits & 0x800F_FFFF_FFFF_FFFF })
        .map(f64::from_bits)
        .filter(|f| f.is_finite())
        .take(60_000);
    for f in patterns {
        // the shortest form, one digit short of what decides every float, and
        // two lengths that sit past the halfway points
        let forms = [format!("{f:e}"), format!("{f:.15e}"), format!("{f:.17e}"), format!("{f:.25e}")];
        for text in forms {
            agrees_with_core(&text);
        }
    }
}

#[test]
fn the_boundary_floats_read_as_core_reads_them() {
    for text in [
        // the smallest subnormal, the halfway point below it and just past
        "5e-324",
        "4.9406564584124654e-324",
        "2.4703282292062327e-324",
        "2.4703282292062328e-324",
        // the largest subnormal and the smallest normal, and between them
        "2.2250738585072009e-308",
        "2.2250738585072011e-308",
        "2.2250738585072014e-308",
        // the largest float, the halfway point past it and just under
        "1.7976931348623157e308",
        "1.7976931348623158e308",
        "1.7976931348623158079e308",
        "1.797693134862315807e308",
        // halfway between two neighbours, ties to even both ways
        "9007199254740993.0",
        "9007199254740995.0",
        "0.1",
        "-0.0",
        "0.0",
    ] {
        agrees_with_core(text);
    }
}
