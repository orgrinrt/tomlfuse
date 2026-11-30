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
        &mut nodes[..],
        &mut f,
    )
    .unwrap_or_else(|e| panic!("{}: {e}", &value[.. value.len().min(40)]));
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
                underscored(&far[tie.len() + 1 ..])
            ),
            9_007_199_254_740_994.0,
        ),
    ] {
        assert_eq!(
            float(&value),
            expected,
            "{}",
            &value[.. value.len().min(40)]
        );
    }
}

#[test]
fn underscores_never_change_the_value() {
    let long: String = (0 .. 1500)
        .map(|i| char::from(b'0' + (i * 7 % 10) as u8))
        .collect();
    for value in [
        format!("3.{long}"),
        format!("{}.5", &long[1 .. 400]),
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
        assert_eq!(float(&with).to_bits(), plain.to_bits(), "{}", &value[.. 40]);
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
        (
            "underscored mantissa",
            format!("{underscored_mantissa}e1200000"),
        ),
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
        let forms =
            [format!("{f:e}"), format!("{f:.15e}"), format!("{f:.17e}"), format!("{f:.25e}")];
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

/// A whole number in base 10^9, lowest limb first, for the exact decimal
/// of a binary fraction.
struct Big(Vec<u64>);

impl Big {
    fn from(n: u64) -> Self {
        Big(vec![n % 1_000_000_000, n / 1_000_000_000])
    }

    fn times(&mut self, m: u64) {
        let mut carry = 0;
        for limb in &mut self.0 {
            let v = *limb * m + carry;
            *limb = v % 1_000_000_000;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            self.0.push(carry % 1_000_000_000);
            carry /= 1_000_000_000;
        }
    }

    fn digits(&self) -> String {
        let mut limbs = self.0.iter().rev().skip_while(|l| **l == 0);
        let Some(first) = limbs.next() else {
            return "0".into();
        };
        let mut out = first.to_string();
        for l in limbs {
            out.push_str(&format!("{l:09}"));
        }
        out
    }
}

/// The exact decimal digits of the point halfway between the positive
/// finite `x` and the float above it, and the power of ten they stand over:
/// the halfway point is `digits * 10^-scale`.
fn halfway(x: f64) -> (String, usize) {
    let bits = x.to_bits();
    let (exp, frac) = ((bits >> 52) as i64, bits & ((1 << 52) - 1));
    // x = m * 2^e with m whole, so the halfway point is (2m + 1) * 2^(e - 1)
    let (m, e) = if exp == 0 { (frac, -1074) } else { (frac | 1 << 52, exp - 1075) };
    let mut n = Big::from(2 * m + 1);
    let e = e - 1;
    if e >= 0 {
        for _ in 0 .. e {
            n.times(2);
        }
        (n.digits(), 0)
    } else {
        // 2^-k = 5^k / 10^k
        for _ in 0 .. -e {
            n.times(5);
        }
        (n.digits(), (-e) as usize)
    }
}

/// `digits * 10^-scale` as a TOML float in exponent form.
fn literal(digits: &str, scale: usize) -> String {
    let exp = digits.len() as i64 - 1 - scale as i64;
    format!(
        "{}.{}e{exp}",
        &digits[.. 1],
        if digits.len() > 1 { &digits[1 ..] } else { "0" }
    )
}

#[test]
fn a_float_long_enough_to_need_every_digit_rounds_as_core_rounds_it() {
    // 1 + 2^-53 exactly is the point halfway between 1 and the float above,
    // and a 1 sixty digits on decides it upward
    agrees_with_core("1.000000000000000111022302462515654042363166809082031250000001");
    // every other pattern is masked to a subnormal, so the longest
    // expansions, near 750 digits, are met as often as the normal ones
    let patterns = SplitMix(0x6861_6C66_7761_7973)
        .enumerate()
        .map(|(i, bits)| if i % 2 == 0 { bits } else { bits & 0x000F_FFFF_FFFF_FFFF })
        .map(|bits| f64::from_bits(bits & 0x7FFF_FFFF_FFFF_FFFF))
        .filter(|f| f.is_finite() && *f < f64::MAX)
        .take(1_500);
    for x in patterns {
        let (digits, scale) = halfway(x);
        // the halfway point itself ties to even, and one unit in a far digit
        // above or below it decides the rounding either way
        let above = format!("{digits}{}1", "0".repeat(20));
        let below = {
            let mut d: Vec<u8> = format!("{digits}{}", "0".repeat(21)).into_bytes();
            let mut i = d.len() - 1;
            while d[i] == b'0' {
                d[i] = b'9';
                i -= 1;
            }
            d[i] -= 1;
            String::from_utf8(d).unwrap()
        };
        for (text, scale) in [(digits.clone(), scale), (above, scale + 21), (below, scale + 21)] {
            agrees_with_core(&literal(&text, scale));
        }
    }
}
