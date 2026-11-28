//! Bare values: booleans, integers in every base, floats, and the token
//! scan that hands dates and times on.

use crate::{datetime, ErrorKind, Scalar, Version};

fn token_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b':' | b'+' | b'-')
}

/// The end of the bare value token starting at `at`. A date followed by a
/// space and a time is one token.
pub(crate) fn token_end(b: &[u8], at: usize) -> usize {
    let mut i = at;
    while b.get(i).is_some_and(|c| token_byte(*c)) {
        i += 1;
    }
    let t = &b[at..i];
    let digit = |j: usize| b.get(j).is_some_and(u8::is_ascii_digit);
    if t.len() == 10
        && datetime::looks_like(t)
        && b.get(i) == Some(&b' ')
        && digit(i + 1)
        && digit(i + 2)
        && b.get(i + 3) == Some(&b':')
    {
        i += 1;
        while b.get(i).is_some_and(|c| token_byte(*c)) {
            i += 1;
        }
    }
    i
}

/// Digits of `radix` with single underscores between them, from `at`;
/// gives the offset after them.
fn digits(t: &[u8], at: usize, radix: u32) -> Option<usize> {
    let is = |j: usize| t.get(j).is_some_and(|c| (*c as char).is_digit(radix));
    if !is(at) {
        return None;
    }
    let mut i = at + 1;
    loop {
        if is(i) {
            i += 1;
        } else if t.get(i) == Some(&b'_') && is(i + 1) {
            i += 2;
        } else if t.get(i) == Some(&b'_') {
            return None;
        } else {
            return Some(i);
        }
    }
}

fn radix_integer<E>(t: &[u8], radix: u32) -> Result<i64, ErrorKind<E>> {
    if digits(t, 2, radix) != Some(t.len()) {
        return Err(ErrorKind::InvalidValue);
    }
    let mut n: i64 = 0;
    for c in &t[2..] {
        if let Some(d) = (*c as char).to_digit(radix) {
            n = n
                .checked_mul(i64::from(radix))
                .and_then(|n| n.checked_add(i64::from(d)))
                .ok_or(ErrorKind::IntegerOverflow)?;
        }
    }
    Ok(n)
}

fn decimal_integer<E>(t: &[u8]) -> Result<i64, ErrorKind<E>> {
    let negative = t[0] == b'-';
    let mut n: i64 = 0;
    for c in t {
        if c.is_ascii_digit() {
            let d = i64::from(c - b'0');
            n = n
                .checked_mul(10)
                .and_then(|n| if negative { n.checked_sub(d) } else { n.checked_add(d) })
                .ok_or(ErrorKind::IntegerOverflow)?;
        }
    }
    Ok(n)
}

/// Significant digits kept of a float. 767 decide every `f64`, so the digits
/// past 768 only say whether any is nonzero, which one more `1` carries.
const SIGNIFICANT: usize = 768;

/// Where an exponent stops growing as its digits are read. Far past what
/// any shift of the point can cancel, since a token that long does not fit
/// in memory, and far below where an `i64` wraps.
const EXPONENT_CEILING: i64 = 10_000_000_000;

/// The exponent of `0.<digits>` past which every value is infinite, and below
/// whose negation every value is zero: the mantissa is in `[0.1, 1)`, and
/// `f64` reaches neither `1e309` nor `1e-324`.
const EXPONENT_BOUND: i64 = 400;

/// A float token, any length and any exponent. Every one is rewritten into a
/// buffer as `0.<digits>e<exponent>`: underscores dropped, its significant
/// digits cut at [`SIGNIFICANT`] with a sticky `1` where a nonzero digit was
/// cut, and the point's shift added to the exponent before the sum is
/// bounded, so a long run of zeros and a large exponent cancel as their whole
/// values do. Rust's own decoder reads the rewritten text.
fn float<E>(t: &[u8]) -> Result<f64, ErrorKind<E>> {
    let decode = |b: &[u8]| {
        core::str::from_utf8(b)
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .ok_or(ErrorKind::InvalidValue)
    };
    let (negative, body) = match t.first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let mut buf = [0u8; SIGNIFICANT + 32];
    let mut n = 0;
    let mut put = |buf: &mut [u8], c: u8| {
        buf[n] = c;
        n += 1;
    };
    if negative {
        put(&mut buf, b'-');
    }
    put(&mut buf, b'0');
    put(&mut buf, b'.');
    let (mut kept, mut sticky, mut nonzero) = (0usize, false, false);
    let (mut fraction, mut in_exponent, mut exponent_negative) = (false, false, false);
    // Where the point goes, in digits from the first significant one.
    let mut shift: i64 = 0;
    let mut exponent: i64 = 0;
    for &c in body {
        match c {
            b'_' => {},
            b'.' => fraction = true,
            b'e' | b'E' => in_exponent = true,
            b'+' if in_exponent => {},
            b'-' if in_exponent => exponent_negative = true,
            d if in_exponent => {
                exponent = (exponent * 10 + i64::from(d - b'0')).min(EXPONENT_CEILING);
            },
            b'0' if !nonzero => shift -= i64::from(fraction),
            d => {
                nonzero = true;
                shift += i64::from(!fraction);
                if kept < SIGNIFICANT {
                    put(&mut buf, d);
                    kept += 1;
                } else if d != b'0' {
                    sticky = true;
                }
            },
        }
    }
    if !nonzero {
        return Ok(if negative { -0.0 } else { 0.0 });
    }
    if sticky {
        put(&mut buf, b'1');
    }
    put(&mut buf, b'e');
    let e = (shift + if exponent_negative { -exponent } else { exponent })
        .clamp(-EXPONENT_BOUND, EXPONENT_BOUND);
    if e < 0 {
        put(&mut buf, b'-');
    }
    let mut digits = [0u8; 20];
    let (mut m, mut d) = (e.unsigned_abs(), 0);
    loop {
        digits[d] = b'0' + (m % 10) as u8;
        d += 1;
        m /= 10;
        if m == 0 {
            break;
        }
    }
    for &c in digits[..d].iter().rev() {
        put(&mut buf, c);
    }
    decode(&buf[..n])
}

/// Decodes a whole bare value token.
pub(crate) fn scalar<'s, E>(t: &[u8], v: Version) -> Result<Scalar<'s>, ErrorKind<E>> {
    match t {
        b"true" => return Ok(Scalar::Boolean(true)),
        b"false" => return Ok(Scalar::Boolean(false)),
        b"inf" | b"+inf" => return Ok(Scalar::Float(f64::INFINITY)),
        b"-inf" => return Ok(Scalar::Float(f64::NEG_INFINITY)),
        b"nan" | b"+nan" => return Ok(Scalar::Float(f64::NAN)),
        b"-nan" => return Ok(Scalar::Float(-f64::NAN)),
        [b'0', b'x', ..] => return radix_integer(t, 16).map(Scalar::Integer),
        [b'0', b'o', ..] => return radix_integer(t, 8).map(Scalar::Integer),
        [b'0', b'b', ..] => return radix_integer(t, 2).map(Scalar::Integer),
        _ => {},
    }
    if datetime::looks_like(t) {
        return datetime::parse(t, v)
            .map(Scalar::Datetime)
            .ok_or(ErrorKind::InvalidDatetime);
    }
    let start = usize::from(matches!(t.first(), Some(b'+' | b'-')));
    let int_end = digits(t, start, 10).ok_or(ErrorKind::InvalidValue)?;
    if t[start] == b'0' && int_end - start > 1 {
        return Err(ErrorKind::InvalidValue);
    }
    if int_end == t.len() {
        return decimal_integer(t).map(Scalar::Integer);
    }
    let mut i = int_end;
    if t[i] == b'.' {
        i = digits(t, i + 1, 10).ok_or(ErrorKind::InvalidValue)?;
    }
    if matches!(t.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(t.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        i = digits(t, i, 10).ok_or(ErrorKind::InvalidValue)?;
    }
    if i != t.len() {
        return Err(ErrorKind::InvalidValue);
    }
    float(t).map(Scalar::Float)
}
