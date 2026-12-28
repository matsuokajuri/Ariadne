//! Values of fields.

use std::fmt;

use crate::complex::Complex;

/// The value of a field.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// Byte, Integer, Long Integer, Large Number.
    Int(i64),
    /// Double.
    Real(f64),
    Single(f32),
    /// Currency, in ten-thousandths.
    Money(i64),
    Decimal(Decimal),
    /// Date/Time: days since 1899-12-30, the time as the fraction ([`DateTime::from_days`]).
    Date(f64),
    /// Date/Time Extended.
    DateExt(DateTime),
    Text(String),
    /// Long Text. In a column with the property `TextFormat` = 1 it is HTML.
    Memo(String),
    /// Binary and OLE Object fields, and types that are not known.
    Bytes(Vec<u8>),
    /// Replication ID, as `{...}`.
    Guid(String),
    /// Attachments, multiple values or the versions of a Long Text field.
    Complex(Complex),
    /// The beginning (a `Memo` or `Bytes`) of a long value of `size` bytes: it is longer than
    /// was asked for, or the rest of it is not in the file.
    Cut {
        start: Box<Value>,
        size: u32,
        damaged: bool,
    },
    /// The expression of a calculated column failed, with this error number of Visual Basic (6:
    /// overflow, 11: division by zero, 13: types do not match, ...).
    Error(u32),
    /// There is a value, but it can't be read.
    Damaged,
}

impl Value {
    pub(crate) fn int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Value::Text(s) | Value::Memo(s) => Some(s),
            _ => None,
        }
    }

    /// Bytes of the text or data in it.
    pub(crate) fn size(&self) -> usize {
        match self {
            Value::Text(s) | Value::Memo(s) => s.len(),
            Value::Bytes(b) => b.len(),
            Value::Cut { start, .. } => start.size(),
            _ => 0,
        }
    }
}

/// An exact decimal number, `digits` / 10^`scale`. It displays with all its decimals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decimal {
    pub digits: i128,
    pub scale: u8,
}

impl Decimal {
    /// As a Decimal column stores it: a sign, and 128 bits as four 32-bit parts, the highest
    /// first.
    pub(crate) fn stored(b: &[u8], scale: u8) -> Option<Decimal> {
        let (sign, parts) = b.split_first()?;
        let parts = parts.get(..16)?.as_chunks::<4>().0.iter();
        let digits = parts.fold(0, |n, p| n << 32 | u128::from(u32::from_le_bytes(*p)));
        Decimal::new(digits, *sign != 0, scale)
    }

    /// As the result of an expression is stored: an OLE `DECIMAL`.
    pub(crate) fn ole(b: &[u8]) -> Option<Decimal> {
        let high = u32::from_le_bytes(*b.get(4..)?.first_chunk()?);
        let low = u64::from_le_bytes(*b.get(8..)?.first_chunk()?);
        Decimal::new(u128::from(high) << 64 | u128::from(low), b[3] != 0, b[2])
    }

    fn new(digits: u128, negative: bool, scale: u8) -> Option<Decimal> {
        let digits = i128::try_from(digits).ok()?;
        Some(Decimal {
            digits: if negative { -digits } else { digits },
            scale,
        })
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scale = usize::from(self.scale);
        let digits = format!("{:0>1$}", self.digits.unsigned_abs(), scale + 1);
        let (whole, part) = digits.split_at(digits.len() - scale);
        let sign = if self.digits < 0 { "-" } else { "" };
        let point = if scale > 0 { "." } else { "" };
        write!(f, "{sign}{whole}{point}{part}")
    }
}

/// A date and time of day in the Gregorian calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Hundreds of nanoseconds.
    pub fraction: u32,
}

/// 1899-12-30 and 0001-01-01, in days since 0000-03-01.
const OLE_ZERO: i64 = 693_899;
const EXT_ZERO: i64 = 306;

impl DateTime {
    /// The date of a [`Value::Date`], to the second as Access shows it; `None` when it is not in
    /// the years 100 to 9999. Before 1899-12-30 the time still counts forwards from midnight:
    /// -1.25 is 06:00 on the 29th.
    pub fn from_days(days: f64) -> Option<DateTime> {
        if !(-657_435.0 < days && days < 2_958_466.0) {
            return None;
        }
        let seconds = (days.fract().abs() * 86_400.0).round() as u32;
        let day = days.trunc() as i64 + i64::from(seconds / 86_400);
        DateTime::new(OLE_ZERO + day, seconds % 86_400, 0)
    }

    /// Date/Time Extended: digits of the days since the year 1, a colon, the time of day in
    /// hundreds of nanoseconds, a colon and the number of decimals. Mostly the first two have 19
    /// digits, but the engine also writes fewer days.
    pub(crate) fn extended(b: &[u8]) -> Option<DateTime> {
        let number = |b: &[u8]| {
            b.iter().try_fold(0u64, |n, d| {
                let d = d.is_ascii_digit().then(|| u64::from(d - b'0'))?;
                n.checked_mul(10)?.checked_add(d)
            })
        };
        let mut parts = b.splitn(3, |b| *b == b':');
        let day = i64::try_from(number(parts.next()?)?).ok()?;
        let time = number(parts.next()?)?;
        if parts.next()?.first() != Some(&b'7') {
            return None;
        }
        let second = u32::try_from(time / 10_000_000).ok()?;
        DateTime::new(
            EXT_ZERO.checked_add(day)?,
            second,
            (time % 10_000_000) as u32,
        )
    }

    /// `day` counts from 0000-03-01, so that leap days end the years.
    fn new(day: i64, second: u32, fraction: u32) -> Option<DateTime> {
        if !(0..=3_652_364).contains(&day) || second >= 86_400 {
            return None;
        }
        let era = day / 146_097;
        let d = day % 146_097;
        let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
        let d = d - (365 * y + y / 4 - y / 100);
        let m = (5 * d + 2) / 153;
        let (month, next) = if m < 10 { (m + 3, 0) } else { (m - 9, 1) };
        Some(DateTime {
            year: (era * 400 + y + next) as i32,
            month: month as u8,
            day: (d - (153 * m + 2) / 5 + 1) as u8,
            hour: (second / 3600) as u8,
            minute: (second / 60 % 60) as u8,
            second: (second % 60) as u8,
            fraction,
        })
    }
}

pub(crate) fn guid(b: &[u8; 16]) -> String {
    let [a0, a1, a2, a3, b0, b1, c0, c1, d0, d1, rest @ ..] = *b;
    let mut s = format!(
        "{{{:08X}-{:04X}-{:04X}-{d0:02X}{d1:02X}-",
        u32::from_le_bytes([a0, a1, a2, a3]),
        u16::from_le_bytes([b0, b1]),
        u16::from_le_bytes([c0, c1]),
    );
    rest.iter().for_each(|b| s.push_str(&format!("{b:02X}")));
    s.push('}');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(days: f64) -> (i32, u8, u8, u8, u8, u8) {
        let d = DateTime::from_days(days).unwrap();
        (d.year, d.month, d.day, d.hour, d.minute, d.second)
    }

    #[test]
    fn dates() {
        assert_eq!(at(0.0), (1899, 12, 30, 0, 0, 0));
        assert_eq!(at(-1.25), (1899, 12, 29, 6, 0, 0));
        assert_eq!(at(36_585.5), (2000, 2, 29, 12, 0, 0));
        assert_eq!(at(36_586.0), (2000, 3, 1, 0, 0, 0));
        assert_eq!(at(-657_434.0), (100, 1, 1, 0, 0, 0));
        assert_eq!(at(2_958_465.999_988_426), (9999, 12, 31, 23, 59, 59));
        // Rounds up to midnight.
        assert_eq!(at(0.999_999_9), (1899, 12, 31, 0, 0, 0));
        for bad in [f64::NAN, f64::INFINITY, -657_436.0, 2_958_466.0, 1e300] {
            assert_eq!(DateTime::from_days(bad), None);
        }
    }

    #[test]
    fn extended_dates() {
        let d = DateTime::extended(b"0000000000000737954:0000000819123456789:7\0").unwrap();
        assert_eq!((d.year, d.month, d.day), (2021, 6, 14));
        assert_eq!((d.hour, d.minute, d.second), (22, 45, 12));
        assert_eq!(d.fraction, 3_456_789);
        let first = DateTime::extended(b"0000000000000000000:0000000000000000000:7\0").unwrap();
        assert_eq!((first.year, first.month, first.day), (1, 1, 1));
        let short =
            DateTime::extended(b"000000003652058:0000000863999999999:7\0\0\x003\0").unwrap();
        assert_eq!((short.year, short.month, short.day), (9999, 12, 31));
        assert!(DateTime::extended(b"000000000000073795x:0000000819123456789:7\0").is_none());
        assert!(DateTime::extended(b"9999999999999999999:0000000819123456789:7\0").is_none());
        assert!(DateTime::extended(b"").is_none());
    }

    #[test]
    fn decimals() {
        let text = |digits, scale| Decimal { digits, scale }.to_string();
        assert_eq!(text(-12_345, 4), "-1.2345");
        assert_eq!(text(5, 3), "0.005");
        assert_eq!(text(-5, 0), "-5");
        assert_eq!(text(0, 2), "0.00");
        let mut b = [0u8; 17];
        b[0] = 0x80;
        b[13] = 1;
        b[9] = 1;
        let d = Decimal::stored(&b, 0).unwrap();
        assert_eq!(d.digits, -0x1_0000_0001);
        assert_eq!(Decimal::stored(&[0xFF; 17], 0), None);
    }

    #[test]
    fn guids() {
        let b: [u8; 16] = std::array::from_fn(|i| i as u8);
        assert_eq!(guid(&b), "{03020100-0504-0706-0809-0A0B0C0D0E0F}");
    }
}
