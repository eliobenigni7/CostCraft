use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A calendar month, written `2026-03`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Period {
    year: u16,
    month: u8,
}

impl Period {
    pub fn new(year: u16, month: u8) -> Option<Self> {
        ((1900..=9998).contains(&year) && (1..=12).contains(&month)).then_some(Self { year, month })
    }

    pub fn year(self) -> u16 {
        self.year
    }

    pub fn month(self) -> u8 {
        self.month
    }

    pub fn next(self) -> Self {
        if self.month == 12 {
            Self {
                year: self.year + 1,
                month: 1,
            }
        } else {
            Self {
                year: self.year,
                month: self.month + 1,
            }
        }
    }

    /// This many months later, or earlier when negative.
    pub fn plus(self, months: i32) -> Option<Self> {
        let at = i32::from(self.year) * 12 + i32::from(self.month) - 1 + months;
        let year = u16::try_from(at.div_euclid(12)).ok()?;
        Self::new(year, at.rem_euclid(12) as u8 + 1)
    }

    /// How many months later than `earlier`.
    pub fn months_since(self, earlier: Self) -> i32 {
        let at = |p: Self| i32::from(p.year()) * 12 + i32::from(p.month());
        at(self) - at(earlier)
    }

    /// From 1 to 4, counted from the first month of the fiscal year.
    pub fn fiscal_quarter(self, start_month: u8) -> u8 {
        (self.month + 12 - start_month.clamp(1, 12)) % 12 / 3 + 1
    }

    /// The fiscal year this month falls in, named after the calendar year in which it ends.
    pub fn fiscal_year(self, start_month: u8) -> u16 {
        self.year + u16::from(start_month > 1 && self.month >= start_month)
    }
}

impl fmt::Display for Period {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

impl FromStr for Period {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let parse = || {
            let (year, month) = s.split_once('-')?;
            if year.len() != 4
                || month.len() != 2
                || !s.bytes().all(|b| b == b'-' || b.is_ascii_digit())
            {
                return None;
            }
            Self::new(year.parse().ok()?, month.parse().ok()?)
        };
        parse().ok_or_else(|| format!("\"{s}\" is not a period such as 2026-03"))
    }
}

impl TryFrom<String> for Period {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl From<Period> for String {
    fn from(p: Period) -> String {
        p.to_string()
    }
}
