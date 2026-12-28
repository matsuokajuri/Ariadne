//! MPX, the text that Project 98 and older exchanged plans in (version 4.0 of the format).
//!
//! A line is a record: a number that says what it is, and its fields. Two of the records say
//! which fields the records of tasks and of resources have. Dates, times and numbers are
//! written as the user's settings, which are records too, want them.

use std::collections::HashMap;

use crate::modern::{constraint, link_kind};
use crate::time::{self, Time};
use crate::{
    Assignment, Calendar, Currency, Custom, Duration, Error, Kind, Link, LinkKind, Missing,
    Project, Resource, ResourceKind, Result, Task, Unit, Value, Version,
};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const PRIORITIES: [&str; 10] = [
    "lowest",
    "very low",
    "lower",
    "low",
    "medium",
    "high",
    "higher",
    "very high",
    "highest",
    "do not level",
];
const CONSTRAINTS: [&str; 8] = [
    "as soon as possible",
    "as late as possible",
    "must start on",
    "must finish on",
    "start no earlier than",
    "start no later than",
    "finish no earlier than",
    "finish no later than",
];

/// The numbers of the fields that are used, and the names that files without numbers have.
const TASK: [(u16, &str); 23] = [
    (1, "name"),
    (2, "wbs"),
    (3, "outline level"),
    (14, "notes"),
    (20, "work"),
    (30, "cost"),
    (40, "duration"),
    (44, "% complete"),
    (50, "start"),
    (51, "finish"),
    (56, "baseline start"),
    (57, "baseline finish"),
    (58, "actual start"),
    (59, "actual finish"),
    (68, "constraint date"),
    (70, "predecessors"),
    (74, "unique id predecessors"),
    (81, "milestone"),
    (90, "id"),
    (91, "constraint type"),
    (95, "priority"),
    (96, "subproject file"),
    (98, "unique id"),
];
const RESOURCE: [(u16, &str); 12] = [
    (1, "name"),
    (2, "initials"),
    (3, "group"),
    (4, "code"),
    (11, "email address"),
    (20, "work"),
    (30, "cost"),
    (40, "id"),
    (41, "max units"),
    (42, "standard rate"),
    (49, "unique id"),
    (48, "base calendar"),
];
/// The fields with a meaning of the user's, by their numbers.
const CUSTOM: [(Kind, &[u16]); 6] = [
    (Kind::Text, &[4, 5, 6, 7, 8, 9, 10, 11, 12, 13]),
    (Kind::Cost, &[36, 37, 38]),
    (Kind::Duration, &[46, 47, 48]),
    (Kind::Start, &[60, 62, 64, 126, 128]),
    (Kind::Finish, &[61, 63, 65, 127, 129]),
    (Kind::Number, &[140, 141, 142, 143, 144]),
];

/// The records of a text: fields between `sep`, some in quotation marks, which may hold line
/// breaks.
struct Records<'a> {
    rest: std::iter::Peekable<std::str::Chars<'a>>,
    sep: char,
}

impl Iterator for Records<'_> {
    type Item = Vec<String>;

    fn next(&mut self) -> Option<Vec<String>> {
        self.rest.peek()?;
        let mut all = vec![String::new()];
        let mut quoted = false;
        while let Some(c) = self.rest.next() {
            let field = all.last_mut()?;
            match c {
                '"' if quoted => {
                    if self.rest.next_if_eq(&'"').is_some() {
                        field.push('"');
                    } else {
                        quoted = false;
                    }
                }
                '"' if field.is_empty() => quoted = true,
                '\n' if !quoted => break,
                '\r' if !quoted => {}
                c if c == self.sep && !quoted => all.push(String::new()),
                // Line breaks of notes.
                '\u{7F}' => field.push('\n'),
                c => field.push(c),
            }
        }
        Some(all)
    }
}

/// How this file writes values.
struct Style {
    decimal: char,
    /// 0 month first, 1 day first, 2 year first.
    order: u8,
    /// Between hours and minutes, where that differs from what is in dates.
    colon: Option<char>,
    morning: String,
    evening: String,
    /// In tenths of a minute.
    begin: i32,
    day: f64,
    week: f64,
}

impl Style {
    fn number(&self, s: &str) -> Option<f64> {
        let plain: String = s
            .chars()
            .filter_map(|c| match c {
                c if c == self.decimal => Some('.'),
                c if c.is_ascii_digit() || c == '-' => Some(c),
                _ => None,
            })
            .collect();
        plain.parse().ok().filter(|v: &f64| v.is_finite())
    }

    /// `5d`, `2.5ew`, `3d?`; without a unit, days.
    fn duration(&self, s: &str) -> Option<Duration> {
        let end = s.rfind(|c: char| c.is_ascii_digit())? + 1;
        let value = self.number(&s[..end])?;
        let word = s[end..].trim().to_lowercase();
        let estimated = word.ends_with('?');
        let word = word.trim_end_matches('?').trim();
        let own = |w: &str| {
            Some(match w {
                "m" | "min" | "mins" => (Unit::Minutes, 1.0),
                "h" | "hr" | "hrs" | "hour" | "hours" => (Unit::Hours, 1.0),
                "" | "d" | "day" | "days" => (Unit::Days, 1.0),
                "w" | "wk" | "wks" | "week" | "weeks" => (Unit::Weeks, 1.0),
                "mo" | "mon" | "mons" | "month" | "months" => (Unit::Months, 1.0),
                "y" | "yr" | "yrs" | "year" | "years" => (Unit::Months, 12.0),
                "%" => (Unit::Percent, 1.0),
                _ => return None,
            })
        };
        let ((unit, times), elapsed) = own(word)
            .map(|u| (u, false))
            .or_else(|| Some((own(word.strip_prefix('e')?)?, true)))
            // A word of another language.
            .unwrap_or(((Unit::Days, 1.0), false));
        Some(Duration {
            value: value * times,
            unit,
            elapsed,
            estimated,
        })
    }

    fn hours(&self, s: &str) -> f64 {
        let Some(d) = self.duration(s) else {
            return 0.0;
        };
        d.value
            * match d.unit {
                Unit::Minutes => 1.0 / 60.0,
                Unit::Hours | Unit::Percent => 1.0,
                Unit::Days => self.day,
                Unit::Weeks => self.week,
                Unit::Months | Unit::Years => self.day * 20.0,
            }
    }

    /// A date in the order of the file, with a time or without one, which is then `else_at`.
    fn time(&self, s: &str, else_at: i32) -> Option<Time> {
        let mut numbers: Vec<i32> = Vec::new();
        // How many numbers there are before the hour.
        let mut hour = None;
        let (mut month, mut evening) = (None, None);
        let mut rest = s.trim();
        while let Some(c) = rest.chars().next() {
            let same = |f: fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
            let end = if c.is_ascii_digit() {
                let end = same(|c| c.is_ascii_digit());
                if hour.is_none() && self.colon.is_some() && rest[end..].starts_with(self.colon?) {
                    hour = Some(numbers.len());
                }
                numbers.push(rest[..end].parse().ok()?);
                end
            } else if c.is_alphabetic() {
                let end = same(char::is_alphabetic);
                let word = rest[..end].to_lowercase();
                if word == self.morning {
                    evening = Some(false);
                } else if word == self.evening {
                    evening = Some(true);
                } else if let Some(m) = MONTHS.iter().position(|m| word.starts_with(m)) {
                    month = Some(m as i32 + 1);
                }
                end
            } else {
                c.len_utf8()
            };
            rest = &rest[end..];
        }
        let parts = if month.is_some() { 2 } else { 3 };
        // Some styles leave out the year.
        if hour.is_some_and(|h| h != parts) {
            return None;
        }
        let (date, clock) = numbers.split_at_checked(parts)?;
        let (y, m, d) = match (month, self.order, date) {
            (Some(m), 2, &[y, d]) => (y, m, d),
            (Some(m), _, &[d, y]) => (y, m, d),
            (None, 0, &[m, d, y]) => (y, m, d),
            (None, 1, &[d, m, y]) => (y, m, d),
            (None, _, &[y, m, d]) => (y, m, d),
            _ => return None,
        };
        let y = match y {
            0..50 => y + 2000,
            50..100 => y + 1900,
            y => y,
        };
        let day = time::day(y, m.try_into().ok()?, d.try_into().ok()?)?;
        let at = match clock {
            [] => else_at,
            [h, rest @ ..] => {
                let h = match evening {
                    Some(true) if *h < 12 => h + 12,
                    Some(false) if *h == 12 => 0,
                    _ => *h,
                };
                h.clamp(0, 24) * 600 + rest.first().map_or(0, |m| m.clamp(&0, &59) * 10)
            }
        };
        Some(Time(day.checked_mul(14_400)?.checked_add(at)?))
    }

    fn begin(&self, s: &str) -> Option<Time> {
        self.time(s, self.begin)
    }

    fn end(&self, s: &str) -> Option<Time> {
        self.time(s, 17 * 600)
    }

    /// `3FS+2d`: the number of a task, and how the other one hangs on it.
    fn link(&self, s: &str) -> Option<(i32, LinkKind, Duration)> {
        let s = s.trim();
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        let from = s[..end].parse().ok()?;
        let rest = s[end..].trim_start();
        let kind = rest.get(..2).and_then(|k| {
            let all = ["FF", "FS", "SF", "SS"];
            link_kind(all.iter().position(|n| n.eq_ignore_ascii_case(k))? as i16)
        });
        let lag = rest.find(['+', '-']).map_or("", |i| &rest[i..]);
        let kind = kind.unwrap_or(LinkKind::FinishToStart);
        Some((from, kind, self.duration(lag).unwrap_or_default()))
    }
}

/// The places of the fields in a record, by their numbers.
#[derive(Default)]
struct Columns {
    at: HashMap<u16, usize>,
    /// By their numbers, which is surer than by their names.
    sure: bool,
}

impl Columns {
    fn numbered(&mut self, f: &[String]) {
        if !std::mem::replace(&mut self.sure, true) {
            self.at.clear();
            for (i, n) in f.iter().enumerate() {
                if let Ok(n) = n.trim().parse() {
                    self.at.entry(n).or_insert(i);
                }
            }
        }
    }

    fn named(&mut self, f: &[String], names: &[(u16, &str)]) {
        if self.at.is_empty() {
            for (i, name) in f.iter().enumerate() {
                let name = name.trim().to_lowercase();
                if let Some(n) = names.iter().find(|n| n.1 == name) {
                    self.at.entry(n.0).or_insert(i);
                }
            }
        }
    }

    fn get<'a>(&self, f: &'a [String], n: u16) -> &'a str {
        let at = self.at.get(&n);
        at.and_then(|&i| f.get(i)).map_or("", |s| s.trim())
    }
}

#[derive(Default)]
struct Days {
    name: String,
    week: [bool; 7],
    exceptions: Vec<(i32, i32, bool)>,
}

/// Reads the plan in `text`.
pub fn read(text: &str) -> Result<Project> {
    let text = text.trim_start_matches('\u{FEFF}');
    let sep = text
        .strip_prefix("MPX")
        .and_then(|t| t.chars().next())
        .filter(|c| !c.is_alphanumeric())
        .ok_or(Error::NotProject)?;
    let mut style = Style {
        decimal: '.',
        order: 0,
        colon: Some(':'),
        morning: "am".into(),
        evening: "pm".into(),
        begin: 8 * 600,
        day: 8.0,
        week: 40.0,
    };
    let mut p = Project {
        version: Version::V8,
        title: String::new(),
        author: String::new(),
        company: String::new(),
        start: None,
        finish: None,
        currency: Currency {
            symbol: String::new(),
            digits: 2,
            after: false,
            space: false,
        },
        tasks: Vec::new(),
        links: Vec::new(),
        resources: Vec::new(),
        assignments: Vec::new(),
        calendar: Calendar::default(),
        names: Vec::new(),
        missing: Missing::default(),
    };
    let (mut tasks, mut staff) = (Columns::default(), Columns::default());
    let mut calendars: Vec<Days> = Vec::new();
    let mut calendar = String::new();
    // Whether the records of a calendar belong to a resource.
    let mut own = false;
    // Links and work by the numbers of rows, which are known at the end.
    let mut links: Vec<(i32, bool, i32, LinkKind, Duration)> = Vec::new();
    let mut work: Vec<(i32, bool, Assignment)> = Vec::new();

    let records = Records {
        rest: text.chars().peekable(),
        sep,
    };
    for mut r in records.skip(1) {
        let Ok(kind) = r[0].trim().parse::<u16>() else {
            continue;
        };
        let f = r.split_off(1);
        let get = |i: usize| f.get(i).map_or("", |s| s.trim());
        let int = |i: usize| get(i).parse::<i32>().ok();
        match kind {
            10 => {
                p.currency.symbol = get(0).to_owned();
                // After, before, and both with a space.
                let place = int(1).unwrap_or(1);
                p.currency.after = place & 1 == 0;
                p.currency.space = place & 2 != 0;
                p.currency.digits = int(2).unwrap_or(2).clamp(0, 4) as u8;
                style.decimal = get(4).chars().next().unwrap_or('.');
            }
            11 => {
                let positive = |v: Option<f64>, or| v.filter(|&v| v > 0.0).unwrap_or(or);
                style.day = positive(style.number(get(3)), 8.0);
                style.week = positive(style.number(get(4)), 40.0);
            }
            12 => {
                style.order = int(0).unwrap_or(0).clamp(0, 2) as u8;
                style.begin = int(2).unwrap_or(480).clamp(0, 1440) * 10;
                let (dates, times) = (get(3).chars().next(), get(4).chars().next());
                style.colon = times.or(Some(':')).filter(|_| times != dates);
                let word = |i, or: &str| {
                    let w = get(i).to_lowercase();
                    if w.is_empty() { or.to_owned() } else { w }
                };
                (style.morning, style.evening) = (word(5, "am"), word(6, "pm"));
            }
            20 => {
                own = false;
                let usual = Calendar::default().week;
                calendars.push(Days {
                    name: get(0).to_owned(),
                    week: std::array::from_fn(|i| match get(i + 1) {
                        "1" => true,
                        "0" => false,
                        _ => usual[i],
                    }),
                    exceptions: Vec::new(),
                });
            }
            55 => own = true,
            26 if !own => {
                let from = style.begin(get(0)).map(Time::day);
                let to = style.begin(get(1)).map(Time::day).or(from);
                match (calendars.last_mut(), from, to) {
                    (Some(c), Some(from), Some(to)) => {
                        c.exceptions.push((from, to.max(from), get(2) == "1"));
                    }
                    _ => p.missing.values += 1,
                }
            }
            30 => {
                p.title = get(0).to_owned();
                p.company = get(1).to_owned();
                calendar = get(3).to_owned();
                p.start = style.begin(get(4));
                p.finish = style.end(get(5));
                p.author = get(27).to_owned();
            }
            40 => staff.named(&f, &RESOURCE),
            41 => staff.numbered(&f),
            60 => tasks.named(&f, &TASK),
            61 => tasks.numbered(&f),
            50 => {
                let get = |n| staff.get(&f, n);
                let id = get(40).parse();
                let id = id.unwrap_or(p.resources.len() as i32 + 1);
                let (rate, unit) = get(42).split_once('/').unwrap_or((get(42), "h"));
                let unit = unit.trim().to_lowercase();
                let most = style.number(get(41)).unwrap_or(1.0);
                p.resources.push(Resource {
                    uid: get(49).parse().unwrap_or(id),
                    id,
                    kind: ResourceKind::Work,
                    name: get(1).to_owned(),
                    initials: get(2).to_owned(),
                    group: get(3).to_owned(),
                    code: get(4).to_owned(),
                    email: get(11).to_owned(),
                    label: String::new(),
                    max_units: if get(41).ends_with('%') {
                        most / 100.0
                    } else {
                        most
                    },
                    rate: style.number(rate).unwrap_or(0.0),
                    rate_unit: Some(match unit.chars().next() {
                        Some('d') => Unit::Days,
                        Some('w') => Unit::Weeks,
                        Some('y') => Unit::Years,
                        Some('m') if unit.starts_with("mo") => Unit::Months,
                        Some('m') => Unit::Minutes,
                        _ => Unit::Hours,
                    }),
                    work: style.hours(get(20)),
                    cost: style.number(get(30)).unwrap_or(0.0),
                    notes: Vec::new(),
                });
            }
            51 => {
                if let Some(r) = p.resources.last_mut() {
                    r.notes = get(0).as_bytes().to_vec();
                }
            }
            70 => {
                let task = one(&tasks, &f, &style, p.tasks.len());
                let (list, by_id) = match tasks.get(&f, 74) {
                    "" => (tasks.get(&f, 70), true),
                    s => (s, false),
                };
                for l in list.split([sep, ',', ';']).filter(|l| !l.trim().is_empty()) {
                    match style.link(l) {
                        Some((from, kind, lag)) => links.push((from, by_id, task.uid, kind, lag)),
                        None => p.missing.links += 1,
                    }
                }
                p.tasks.push(task);
            }
            71 => {
                if let Some(t) = p.tasks.last_mut() {
                    t.notes = get(0).as_bytes().to_vec();
                }
            }
            75 => {
                let Some(t) = p.tasks.last() else { continue };
                let (who, by_id) = match int(12) {
                    Some(uid) => (uid, false),
                    None => (int(0).unwrap_or(-1), true),
                };
                let units = style.number(get(1)).unwrap_or(1.0);
                let a = Assignment {
                    task: t.uid,
                    resource: who,
                    units: if get(1).ends_with('%') {
                        units / 100.0
                    } else {
                        units
                    },
                    work: style.hours(get(2)),
                };
                work.push((who, by_id, a));
            }
            _ => {}
        }
    }

    let rows: HashMap<i32, i32> = p.tasks.iter().map(|t| (t.id, t.uid)).collect();
    p.links = links
        .into_iter()
        .filter_map(|(from, by_id, to, kind, lag)| {
            let from = if by_id { *rows.get(&from)? } else { from };
            Some(Link {
                from,
                to,
                kind,
                lag,
            })
        })
        .collect();
    let rows: HashMap<i32, i32> = p.resources.iter().map(|r| (r.id, r.uid)).collect();
    p.assignments = work
        .into_iter()
        .filter_map(|(who, by_id, a)| {
            let resource = if by_id { *rows.get(&who)? } else { who };
            Some(Assignment { resource, ..a })
        })
        .collect();
    let i = calendars.iter().position(|c| c.name == calendar);
    if let Some(c) = calendars.into_iter().nth(i.unwrap_or(0)) {
        p.calendar = Calendar {
            week: c.week,
            exceptions: c.exceptions,
        };
    }
    crate::settle(&mut p);
    Ok(p)
}

fn one(c: &Columns, f: &[String], style: &Style, before: usize) -> Task {
    let get = |n| c.get(f, n);
    let id = get(90).parse().unwrap_or(before as i32 + 1);
    let uid = get(98).parse().unwrap_or(id);
    let duration = style.duration(get(40));
    let place = |list: &[&str], s: &str| {
        let s = s.to_lowercase();
        list.iter().position(|n| *n == s)
    };
    let limit = place(&CONSTRAINTS, get(91)).and_then(|n| constraint(n as i16));
    let mut custom = Vec::new();
    for (kind, fields) in CUSTOM {
        for (i, &n) in fields.iter().enumerate() {
            let s = get(n);
            let value = match kind {
                Kind::Text => (!s.is_empty()).then(|| Value::Text(s.to_owned())),
                Kind::Number => style.number(s).filter(|&v| v != 0.0).map(Value::Number),
                Kind::Cost => style.number(s).filter(|&v| v != 0.0).map(Value::Cost),
                Kind::Duration => {
                    let d = style.duration(s).filter(|d| d.value != 0.0);
                    d.map(Value::Duration)
                }
                Kind::Finish => style.end(s).map(Value::Date),
                Kind::Date | Kind::Start => style.begin(s).map(Value::Date),
            };
            custom.extend(value.map(|value| Custom {
                kind,
                index: i as u8 + 1,
                value,
            }));
        }
    }
    Task {
        uid,
        id,
        level: get(3).parse().unwrap_or(1).max(1),
        blank: get(1).is_empty() && get(50).is_empty() && duration.is_none(),
        name: get(1).to_owned(),
        wbs: get(2).to_owned(),
        milestone: match get(81).to_lowercase().as_str() {
            "yes" | "1" => true,
            "no" | "0" => false,
            _ => duration.is_some_and(|d| d.value == 0.0),
        },
        start: style.begin(get(50)),
        finish: style.end(get(51)),
        duration,
        percent: style.number(get(44)).unwrap_or(0.0).clamp(0.0, 100.0) as u8,
        actual_start: style.begin(get(58)),
        actual_finish: style.end(get(59)),
        baseline_start: style.begin(get(56)),
        baseline_finish: style.end(get(57)),
        constraint: limit.map(|l| (l, style.begin(get(68)))),
        priority: place(&PRIORITIES, get(95)).map_or(500, |n| (n as i16 + 1) * 100),
        work: style.hours(get(20)),
        cost: style.number(get(30)).unwrap_or(0.0),
        notes: get(14).as_bytes().to_vec(),
        subproject: get(96).to_owned(),
        custom,
        ..Task::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_the_user_writes_them() {
        let mut style = Style {
            decimal: ',',
            order: 1,
            colon: Some(':'),
            morning: "am".into(),
            evening: "pm".into(),
            begin: 4800,
            day: 8.0,
            week: 40.0,
        };
        let shown = |s: &Style, t: &str| {
            let t = s.time(t, 4800)?;
            Some((t.date(), t.clock()))
        };
        assert_eq!(
            shown(&style, "25/12/98 12:56"),
            Some(((1998, 12, 25), (12, 56)))
        );
        assert_eq!(
            shown(&style, "Fri 25-Dec-98"),
            Some(((1998, 12, 25), (8, 0)))
        );
        assert_eq!(
            shown(&style, "25 December 2001 1:05 PM"),
            Some(((2001, 12, 25), (13, 5)))
        );
        // No year to tell.
        assert_eq!(shown(&style, "25 Dec 12:56"), None);
        assert_eq!((shown(&style, "NA"), shown(&style, "")), (None, None));
        style.order = 0;
        assert_eq!(
            shown(&style, "12/25/04 12:00 AM"),
            Some(((2004, 12, 25), (0, 0)))
        );
        style.order = 2;
        assert_eq!(shown(&style, "2004.02.29"), Some(((2004, 2, 29), (8, 0))));
        let d = style.duration("2,5ew?").unwrap();
        assert_eq!(
            (d.value, d.unit, d.elapsed, d.estimated),
            (2.5, Unit::Weeks, true, true)
        );
        assert_eq!(style.duration("3").unwrap().unit, Unit::Days);
        assert_eq!(style.hours("3d"), 24.0);
        let (from, kind, lag) = style.link("12SS-50%").unwrap();
        assert_eq!((from, kind), (12, LinkKind::StartToStart));
        assert_eq!((lag.value, lag.unit), (-50.0, Unit::Percent));
    }
}
