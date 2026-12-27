//! Exact amounts: whole numbers of 10⁻¹² of a unit (ADR 0005, ADR 0006).

use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

const DIGITS: usize = 12;
const ONE: i128 = 1_000_000_000_000;

/// An exact amount of money or a quantity, with twelve decimals.
///
/// `+` and `-` panic on overflow, which needs totals above 10²⁶; parsing and multiplying are
/// checked, and [`Decimal::parse`] bounds what can enter so that sums stay in range.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Decimal(i128);

impl Decimal {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(ONE);
    pub const HUNDRED: Self = Self(100 * ONE);
    /// The largest magnitude that can be typed or imported: ten to the fifteenth.
    pub const MAX_INPUT: Self = Self(1_000_000_000_000_000 * ONE);

    pub const fn from_units(units: i64) -> Self {
        Self(units as i128 * ONE)
    }

    pub const fn from_raw(raw: i128) -> Self {
        Self(raw)
    }

    /// The amount as a whole number of 10⁻¹².
    pub const fn raw(self) -> i128 {
        self.0
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn is_negative(self) -> bool {
        self.0 < 0
    }

    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }

    /// For drawing only. Never feed the result back into a figure.
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / ONE as f64
    }

    /// Reads `-1234.5` or `1.2e-3`. The flag is true when digits past the twelfth were rounded.
    pub fn parse(text: &str) -> Result<(Self, bool), String> {
        let fail = || format!("\"{text}\" is not a number");
        let trimmed = text.trim();
        let (negative, body) = match trimmed.as_bytes().first() {
            Some(b'-') => (true, &trimmed[1..]),
            Some(b'+') => (false, &trimmed[1..]),
            _ => (false, trimmed),
        };
        let (mantissa, exponent) = match body.find(['e', 'E']) {
            Some(at) => (
                &body[..at],
                body[at + 1..].parse::<i32>().map_err(|_| fail())?,
            ),
            None => (body, 0),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits: Vec<u8> = whole.bytes().chain(fraction.bytes()).collect();
        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) || digits.len() > 60 {
            return Err(fail());
        }
        if exponent.abs() > 60 {
            return Err(fail());
        }
        // Position, in `digits`, of the first digit beyond the twelfth decimal.
        let keep = whole.len() as i64 + i64::from(exponent) + DIGITS as i64;
        let limit = Self::MAX_INPUT.0;
        let mut value: i128 = 0;
        for at in 0..keep.max(0) {
            let digit = digits.get(at as usize).map_or(0, |d| i128::from(d - b'0'));
            value = value * 10 + digit;
            if value > limit {
                return Err(format!("\"{text}\" is too large"));
            }
        }
        let rest = &digits[(keep.max(0) as usize).min(digits.len())..];
        let dropped = rest.iter().any(|d| *d != b'0');
        if keep >= 0 && rest.first().is_some_and(|d| *d >= b'5') {
            value += 1;
        }
        if value > limit {
            return Err(format!("\"{text}\" is too large"));
        }
        Ok((Self(if negative { -value } else { value }), dropped))
    }

    /// `self × numerator ÷ denominator`, rounded half away from zero.
    pub fn mul_div(self, numerator: Self, denominator: Self) -> Option<Self> {
        if denominator.0 == 0 {
            return None;
        }
        let divisor = denominator.0.unsigned_abs();
        let (mut quotient, rest) =
            mul_div(self.0.unsigned_abs(), numerator.0.unsigned_abs(), divisor)?;
        if rest >= divisor - rest {
            quotient = quotient.checked_add(1)?;
        }
        let value = i128::try_from(quotient).ok()?;
        let negative = (self.0 < 0) ^ (numerator.0 < 0) ^ (denominator.0 < 0);
        Some(Self(if negative { -value } else { value }))
    }

    pub fn times(self, factor: Self) -> Option<Self> {
        self.mul_div(factor, Self::ONE)
    }

    /// Rounded half away from zero to `decimals` places (at most twelve).
    pub fn round(self, decimals: u8) -> Self {
        let unit = unit(decimals);
        let whole = (self.0.abs() + unit / 2) / unit * unit;
        Self(if self.0 < 0 { -whole } else { whole })
    }

    /// Rounded text with exactly `decimals` places and no grouping.
    pub fn to_fixed(self, decimals: u8) -> String {
        let decimals = decimals.min(DIGITS as u8);
        let rounded = self.round(decimals);
        let whole = rounded.0.unsigned_abs() / ONE as u128;
        let fraction = rounded.0.unsigned_abs() % ONE as u128;
        let sign = if rounded.0 < 0 { "-" } else { "" };
        if decimals == 0 {
            return format!("{sign}{whole}");
        }
        let fraction = format!("{fraction:012}");
        format!("{sign}{whole}.{}", &fraction[..decimals as usize])
    }
}

fn unit(decimals: u8) -> i128 {
    10i128.pow(DIGITS as u32 - u32::from(decimals.min(DIGITS as u8)))
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = self.to_fixed(DIGITS as u8);
        f.pad_integral(true, "", text.trim_end_matches('0').trim_end_matches('.'))
    }
}

impl fmt::Debug for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Exact: refuses text with more than twelve decimals.
impl FromStr for Decimal {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match Self::parse(s)? {
            (value, false) => Ok(value),
            _ => Err(format!("\"{s}\" has more than twelve decimals")),
        }
    }
}

impl TryFrom<String> for Decimal {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl From<Decimal> for String {
    fn from(d: Decimal) -> String {
        d.to_string()
    }
}

impl Add for Decimal {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(self.0.checked_add(other.0).expect("amount out of range"))
    }
}

impl Sub for Decimal {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self(self.0.checked_sub(other.0).expect("amount out of range"))
    }
}

impl Neg for Decimal {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl AddAssign for Decimal {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl SubAssign for Decimal {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

impl Sum for Decimal {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::ZERO, Add::add)
    }
}

/// `a × b ÷ c` with its remainder, exact through 256 bits. `None` if the quotient does not fit.
fn mul_div(a: u128, b: u128, c: u128) -> Option<(u128, u128)> {
    if let Some(product) = a.checked_mul(b) {
        return Some((product / c, product % c));
    }
    let (high, low) = wide_mul(a, b);
    if high >= c {
        return None;
    }
    let (mut rest, mut quotient) = (high, 0u128);
    for bit in (0..128).rev() {
        let carry = rest >> 127 == 1;
        rest = (rest << 1) | ((low >> bit) & 1);
        quotient <<= 1;
        if carry || rest >= c {
            rest = rest.wrapping_sub(c);
            quotient |= 1;
        }
    }
    Some((quotient, rest))
}

fn wide_mul(a: u128, b: u128) -> (u128, u128) {
    const LOW: u128 = u64::MAX as u128;
    let (a1, a0, b1, b0) = (a >> 64, a & LOW, b >> 64, b & LOW);
    let low = a0 * b0;
    let middle = a1 * b0 + (low >> 64);
    let cross = a0 * b1 + (middle & LOW);
    (
        a1 * b1 + (middle >> 64) + (cross >> 64),
        (cross << 64) | (low & LOW),
    )
}

/// Divides `total` in proportion to `weights` so that the parts add up to it exactly.
///
/// Leftover units go to the largest remainders, ties to the earliest. The sign of `total` is set
/// aside first, so an amount and its opposite divide into opposite parts (ADR 0005).
/// `None` when a weight is negative or they add up to nothing.
pub fn apportion(total: Decimal, weights: &[Decimal]) -> Option<Vec<Decimal>> {
    let mut sum = 0u128;
    for weight in weights {
        sum = sum.checked_add(u128::try_from(weight.0).ok()?)?;
    }
    if sum == 0 {
        return None;
    }
    let magnitude = total.0.unsigned_abs();
    let mut given = 0u128;
    let mut parts = Vec::with_capacity(weights.len());
    let mut rests = Vec::with_capacity(weights.len());
    for weight in weights {
        let (part, rest) = mul_div(magnitude, weight.0 as u128, sum)?;
        given += part;
        parts.push(part);
        rests.push(rest);
    }
    let left = (magnitude - given) as usize;
    if left > 0 {
        let mut order: Vec<usize> = (0..parts.len()).collect();
        let rank = |i: &usize| (std::cmp::Reverse(rests[*i]), *i);
        if left < order.len() {
            order.select_nth_unstable_by_key(left - 1, rank);
        }
        for i in &order[..left] {
            parts[*i] += 1;
        }
    }
    Some(
        parts
            .into_iter()
            .map(|part| {
                Decimal(if total.0 < 0 {
                    -(part as i128)
                } else {
                    part as i128
                })
            })
            .collect(),
    )
}

/// Rounds the figures of one delivered table: the total first, then parts that add up to it.
///
/// No figure moves by a full unit of the last place, and opposite tables round to opposites.
pub fn deliver(parts: &[Decimal], decimals: u8) -> (Decimal, Vec<Decimal>) {
    let total: Decimal = parts.iter().copied().sum();
    let total = total.round(decimals);
    (total, deliver_to(total, parts, &[], decimals))
}

/// Rounds parts so that they add up to `target`, which is their sum rounded either way. Parts that
/// are `owed` more from earlier roundings are rounded up first.
pub(crate) fn deliver_to(
    target: Decimal,
    parts: &[Decimal],
    owed: &[Decimal],
    decimals: u8,
) -> Vec<Decimal> {
    let total: Decimal = parts.iter().copied().sum();
    let first = parts.iter().find(|p| !p.is_zero());
    if total.0 < 0 || (total.0 == 0 && first.is_some_and(|p| p.0 < 0)) {
        let mirror = |all: &[Decimal]| -> Vec<Decimal> { all.iter().map(|p| -*p).collect() };
        let parts = deliver_to(-target, &mirror(parts), &mirror(owed), decimals);
        return parts.into_iter().map(Neg::neg).collect();
    }
    let unit = unit(decimals);
    let rest = |i: usize| parts[i].0.rem_euclid(unit);
    let mut rounded: Vec<i128> = (0..parts.len()).map(|i| parts[i].0 - rest(i)).collect();
    let left = (target.0 - rounded.iter().sum::<i128>()) / unit;
    let mut order: Vec<usize> = (0..parts.len()).filter(|i| rest(*i) != 0).collect();
    let owed = |i: usize| owed.get(i).map_or(0, |o| o.0);
    order.sort_by_key(|i| (std::cmp::Reverse(rest(*i) + owed(*i)), *i));
    for i in order.into_iter().take(left.max(0) as usize) {
        rounded[i] += unit;
    }
    rounded.into_iter().map(Decimal).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn reads_and_writes_exactly() {
        for text in ["0", "-0.000000000001", "1234.5", "999999999999999"] {
            assert_eq!(d(text).to_string(), text);
        }
        assert_eq!(d("1.2e-3"), d("0.0012"));
        assert_eq!(d("12E2"), d("1200"));
        assert_eq!(
            Decimal::parse("0.0000000000005").unwrap(),
            (Decimal(1), true)
        );
        assert_eq!(
            Decimal::parse("0.00000000000049").unwrap(),
            (Decimal(0), true)
        );
        assert_eq!(Decimal::parse("7e-30").unwrap(), (Decimal(0), true));
        for bad in [
            "", "-", ".", "1,5", "1.2.3", "abc", "1e999", "1e16", "٣", "NaN",
        ] {
            assert!(Decimal::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(d("-2.345").to_fixed(2), "-2.35");
        assert_eq!(d("-0.001").to_fixed(2), "0.00");
        assert_eq!(d("2.5").to_fixed(0), "3");
    }

    #[test]
    fn wide_multiplication_is_exact() {
        let big = u128::MAX;
        assert_eq!(mul_div(big, big, big), Some((big, 0)));
        assert_eq!(
            mul_div(big, 3, 7).unwrap().0,
            big / 7 * 3 + (big % 7) * 3 / 7
        );
        assert_eq!(mul_div(big, 2, 1), None);
    }

    #[test]
    fn parts_add_up_and_mirror() {
        let ones = [Decimal::ONE; 3];
        let ten = apportion(d("10"), &ones).unwrap();
        assert_eq!(ten.iter().copied().sum::<Decimal>(), d("10"));
        assert!(ten[0] > ten[1] && ten[1] == ten[2]);
        let credit = apportion(d("-10"), &ones).unwrap();
        assert!(ten.iter().zip(&credit).all(|(a, b)| *a == -*b));
        assert_eq!(apportion(d("1"), &[Decimal::ZERO]), None);
        assert_eq!(apportion(d("1"), &[d("2"), d("-1")]), None);
    }

    #[test]
    fn delivered_cents_add_up() {
        let (total, parts) = deliver(&[d("3.335"), d("3.335"), d("3.33")], 2);
        assert_eq!(total, d("10"));
        assert_eq!(parts, [d("3.34"), d("3.33"), d("3.33")]);
        let (total, parts) = deliver(&[d("-0.014"), d("0.014")], 2);
        assert_eq!(
            (total, parts.iter().copied().sum()),
            (Decimal::ZERO, Decimal::ZERO)
        );
    }
}
