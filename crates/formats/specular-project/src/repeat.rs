//! Exceptions of a calendar that come again.

use crate::Lost;
use crate::time;

/// Single days that repeated exceptions stand for. Project makes at most 999 of each.
const MAX_DAYS: usize = 1 << 16;

/// How an exception repeats. What a field is for depends on the kind.
#[derive(Clone, Copy, Debug, Default)]
pub struct Repeat {
    /// 2 every year on a date, 3 every year on a weekday, 4 every month on a date, 5 every
    /// month on a weekday, 6 on days of the week, 7 every so many days; the others do not.
    pub kind: i32,
    /// From 1.
    pub month: u32,
    /// Of the month.
    pub day: u32,
    /// Which one in the month, from 0 (the fifth is the last), and which day of the week, as
    /// they are stored: 3 is Sunday.
    pub nth: i32,
    pub weekday: i32,
    /// The days of the week, Sunday first.
    pub week: u8,
    /// Every so many days, weeks or months.
    pub every: i32,
}

impl Repeat {
    /// Adds the days from `from` to `to` that this stands for.
    pub fn add(
        &self,
        (from, to, works): (i32, i32, bool),
        all: &mut Vec<(i32, i32, bool)>,
    ) -> Result<(), Lost> {
        if !matches!(self.kind, 2..=6) && (self.kind != 7 || self.every < 2) {
            all.push((from, to, works));
            return Ok(());
        }
        let days = self.days(from, to).ok_or(Lost::One)?;
        if all.len() + days.len() > MAX_DAYS {
            return Err(Lost::Rest);
        }
        all.extend(days.into_iter().map(|d| (d, d, works)));
        Ok(())
    }

    /// The days it repeats on; `None` when that can't be told.
    fn days(&self, from: i32, to: i32) -> Option<Vec<i32>> {
        let (first, last) = (time::date(from), time::date(to));
        let years = first.0..=last.0;
        let every = self.every.max(1) as usize;
        let months = || {
            let number = |(y, m, _): (i32, u32, u32)| y * 12 + m.cast_signed() - 1;
            let all = (number(first)..=number(last)).step_by(every);
            all.map(|n| (n.div_euclid(12), n.rem_euclid(12).cast_unsigned() + 1))
        };
        let place = || {
            let (nth, day) = (self.nth, self.weekday);
            ((0..5).contains(&nth) && (3..10).contains(&day)).then_some((nth, day - 3))
        };
        let mut days: Vec<i32> = match self.kind {
            // Every year on the same date.
            2 => {
                time::day(2000, self.month, self.day)?;
                years
                    .filter_map(|y| time::day(y, self.month, self.day))
                    .collect()
            }
            // Every year, such as on the fourth Thursday of November.
            3 => {
                let (nth, weekday) = place()?;
                time::day(2000, self.month, 1)?;
                let day = |y| nth_weekday(y, self.month, nth, weekday);
                years.filter_map(day).collect()
            }
            // On a date of some months; the last one of those that are too short.
            4 => {
                let day = Some(self.day).filter(|d| (1..=31).contains(d))?;
                let day = |(y, m)| (0..4).find_map(|less| time::day(y, m, day - less));
                months().filter_map(day).collect()
            }
            5 => {
                let (nth, weekday) = place()?;
                let day = |(y, m)| nth_weekday(y, m, nth, weekday);
                months().filter_map(day).collect()
            }
            6 if self.week & 0x7F == 0 => Vec::new(),
            6 => {
                let on = |d: &i32| self.week >> time::weekday(*d) & 1 != 0;
                let weeks = (from..=to).step_by(7 * every);
                weeks.flat_map(|d| d..d + 7).filter(on).collect()
            }
            // Every so many days.
            _ => (from..=to).step_by(every).collect(),
        };
        days.retain(|d| (from..=to).contains(d));
        Some(days)
    }
}

/// A day of a month by its day of the week. The fifth is the last one.
fn nth_weekday(y: i32, m: u32, nth: i32, weekday: i32) -> Option<i32> {
    let first = time::day(y, m, 1)?;
    let ahead = (weekday - time::weekday(first) as i32).rem_euclid(7);
    let day = first + ahead + 7 * nth;
    Some(if time::date(day).1 == m { day } else { day - 7 })
}
