//! Points in time as Project counts them: tenths of a minute since the last day of 1983.

/// 1983-12-31 in days since 1970-01-01.
const EPOCH: i64 = 5112;
const DAY: i32 = 14_400;

/// A date and a time of day, with no time zone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(pub i32);

impl Time {
    /// Two halves of four bytes: the time of day and the day.
    pub(crate) fn read(b: &[u8]) -> Option<Time> {
        let half = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
        let (tenths, day) = (half(0)?, half(2)?);
        if matches!(day, 0 | 1 | u16::MAX) {
            return None;
        }
        let tenths = if tenths == u16::MAX { 0 } else { tenths };
        Some(Time(i32::from(day) * DAY + i32::from(tenths)))
    }

    /// Days since the last day of 1983.
    pub fn day(self) -> i32 {
        self.0.div_euclid(DAY)
    }

    /// Hour and minute.
    pub fn clock(self) -> (u32, u32) {
        let minutes = self.0.rem_euclid(DAY) / 10;
        ((minutes / 60) as u32, (minutes % 60) as u32)
    }

    /// Year, month and day.
    pub fn date(self) -> (i32, u32, u32) {
        date(self.day())
    }

    /// Days with a fraction, to place it on an axis.
    pub fn days(self) -> f64 {
        f64::from(self.0) / f64::from(DAY)
    }

    pub fn midnight(day: i32) -> Time {
        Time(day.saturating_mul(DAY))
    }
}

/// 0 is Sunday. The last day of 1983 was a Saturday.
pub fn weekday(day: i32) -> usize {
    (day - 1).rem_euclid(7) as usize
}

/// Howard Hinnant's algorithm.
pub fn date(day: i32) -> (i32, u32, u32) {
    let z = i64::from(day) + EPOCH + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        (yoe + era * 400 + i64::from(m <= 2)) as i32,
        m as u32,
        d as u32,
    )
}

/// The day of a date, or `None` when there is no such date.
pub fn day(y: i32, m: u32, d: u32) -> Option<i32> {
    let year = i64::from(y) - i64::from(m <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let n = i32::try_from(era * 146_097 + doe - 719_468 - EPOCH).ok()?;
    (date(n) == (y, m, d)).then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_become_dates_and_back() {
        assert_eq!(date(0), (1983, 12, 31));
        assert_eq!(date(1), (1984, 1, 1));
        assert_eq!(weekday(1), 0);
        // 2026-09-14 was a Monday.
        assert_eq!(date(15_598), (2026, 9, 14));
        assert_eq!(weekday(15_598), 1);
        for d in (-4000..60_000).step_by(17) {
            let (y, m, n) = date(d);
            assert_eq!(day(y, m, n), Some(d));
        }
        assert_eq!(day(2023, 2, 29), None);
        assert_eq!(
            Time::read(&[0xc0, 0x12, 0xee, 0x3c]).unwrap().clock(),
            (8, 0)
        );
        assert_eq!(Time::read(&[0, 0, 0, 0]), None);
    }
}
