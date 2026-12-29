//! The XML that Project and other planners exchange plans in (schema
//! `http://schemas.microsoft.com/project`).
//!
//! A plan's day by day figures make most of a file and are not kept, so records are read one
//! at a time.

use quick_xml::escape::unescape;
use quick_xml::events::Event;

use crate::modern::{constraint, link_kind, names_of, rate_unit};
use crate::repeat::Repeat;
use crate::tables::Lengths;
use crate::time::{self, Time};
use crate::{
    Assignment, Calendar, Currency, Custom, Duration, Error, Kind, Link, LinkKind, Lost, Missing,
    Project, Resource, ResourceKind, Result, Task, Value, Version,
};

/// Deeper than any plan goes.
const DEEPEST: usize = 64;

/// Whether `head` starts such a plan.
pub fn sniff(head: &str) -> bool {
    let root = head.find("<Project").map(|i| &head[i + 8..]);
    root.is_some_and(|r| {
        let tag = r.split('>').next().unwrap_or_default();
        r.starts_with(char::is_whitespace) && tag.contains("http://schemas.microsoft.com/project")
    })
}

#[derive(Default)]
struct El {
    name: String,
    text: String,
    kids: Vec<El>,
}

impl El {
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a El> {
        self.kids.iter().filter(move |k| k.name == name)
    }

    fn kid(&self, name: &str) -> Option<&El> {
        self.kids.iter().find(|k| k.name == name)
    }

    fn get(&self, name: &str) -> &str {
        self.kid(name).map_or("", |k| k.text.trim())
    }

    fn text(&self, name: &str) -> String {
        self.kid(name).map_or_else(String::new, |k| k.text.clone())
    }

    fn int(&self, name: &str) -> Option<i32> {
        let s = self.get(name);
        s.parse()
            .ok()
            .or_else(|| s.parse::<f64>().ok().map(|v| v as i32))
    }

    fn number(&self, name: &str) -> f64 {
        number(self.get(name))
    }

    fn yes(&self, name: &str) -> Option<bool> {
        match self.get(name) {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        }
    }

    fn time(&self, name: &str) -> Option<Time> {
        when(self.get(name))
    }
}

fn number(s: &str) -> f64 {
    s.parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
        .unwrap_or(0.0)
}

/// `2026-09-14T08:00:00`.
fn when(s: &str) -> Option<Time> {
    let (date, clock) = s.split_once('T').unwrap_or((s, ""));
    let mut parts = date.splitn(3, '-').map(|p| p.parse::<i32>().ok());
    let mut part = || parts.next().flatten();
    let (y, m, d) = (part()?, part()?, part()?);
    let day = time::day(y, m.try_into().ok()?, d.try_into().ok()?)?;
    let mut clock = clock
        .split([':', '.', 'Z', '+', '-'])
        .map(|p| p.parse::<i32>().unwrap_or(0));
    let mut next = |most: i32| clock.next().unwrap_or(0).clamp(0, most);
    let tenths = next(24) * 600 + next(59) * 10 + next(59) / 6;
    Some(Time(day.checked_mul(14_400)?.checked_add(tenths)?))
}

/// `PT8H0M0S` in tenths of a minute.
fn tenths(s: &str) -> Option<f64> {
    let (sign, s) = match s.strip_prefix('-') {
        Some(s) => (-1.0, s),
        None => (1.0, s),
    };
    let mut rest = s.strip_prefix('P')?;
    let mut clock = false;
    let mut all = 0.0;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('T') {
            (rest, clock) = (r, true);
            continue;
        }
        let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
        let n: f64 = rest[..end].parse().ok()?;
        all += n * match (rest[end..].chars().next()?, clock) {
            ('Y', _) => 365.0 * 14_400.0,
            ('M', false) => 30.0 * 14_400.0,
            ('D', _) => 14_400.0,
            ('H', _) => 600.0,
            ('M', true) => 10.0,
            ('S', _) => 1.0 / 6.0,
            _ => return None,
        };
        rest = &rest[end + 1..];
    }
    Some(all * sign)
}

/// Hours of work.
fn hours(s: &str) -> f64 {
    tenths(s).unwrap_or(0.0) / 600.0
}

struct Reader {
    plan: Project,
    lengths: Lengths,
    calendar: i32,
    /// Its own days, over those of the calendar it is based on.
    calendars: Vec<(i32, i32, El)>,
}

/// Reads the plan in `text`. One that was cut off is read as far as it goes.
pub fn read(text: &str) -> Result<Project> {
    if !sniff(text) {
        return Err(Error::NotProject);
    }
    let mut r = Reader {
        plan: Project {
            version: Version::V12,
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
        },
        lengths: Lengths::default(),
        calendar: 0,
        calendars: Vec::new(),
    };
    r.plan.missing.end = !r.walk(text);
    r.finish();
    Ok(r.plan)
}

/// What is not kept: figures by the day, and other plans inside this one.
fn passed_over(name: &str, depth: usize) -> bool {
    matches!(name, "TimephasedData" | "OutlineCodes" | "WBSMasks")
        || (name == "Project" && depth > 0)
}

impl Reader {
    /// Whether the document has its end.
    fn walk(&mut self, text: &str) -> bool {
        let mut xml = quick_xml::Reader::from_str(text);
        xml.config_mut().expand_empty_elements = true;
        xml.config_mut().check_end_names = false;
        let mut stack: Vec<El> = Vec::new();
        // How deep in something passed over.
        let mut over = 0usize;
        loop {
            let event = match xml.read_event() {
                Ok(e) => e,
                Err(_) => return false,
            };
            match event {
                Event::Start(e) => {
                    let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                    if over > 0 || stack.len() >= DEEPEST || passed_over(&name, stack.len()) {
                        over += 1;
                        continue;
                    }
                    stack.push(El {
                        name,
                        ..El::default()
                    });
                }
                Event::End(_) => {
                    if over > 0 {
                        over -= 1;
                        continue;
                    }
                    let Some(el) = stack.pop() else { return false };
                    match (stack.len(), stack.last_mut()) {
                        // The root is closed.
                        (0, _) => return true,
                        (1, _) => self.property(el),
                        (2, Some(list)) if is_list(&list.name) => self.record(el),
                        (_, Some(parent)) => parent.kids.push(el),
                        _ => {}
                    }
                }
                Event::Text(t) if over == 0 => {
                    if let (Some(el), Ok(s)) = (stack.last_mut(), t.decode()) {
                        el.text.push_str(&s);
                    }
                }
                Event::CData(t) if over == 0 => {
                    if let Some(el) = stack.last_mut() {
                        el.text.push_str(&String::from_utf8_lossy(&t));
                    }
                }
                Event::GeneralRef(g) if over == 0 => {
                    if let (Some(el), Ok(name)) = (stack.last_mut(), g.decode()) {
                        el.text
                            .push_str(&unescape(&format!("&{name};")).unwrap_or_default());
                    }
                }
                Event::Eof => return false,
                _ => {}
            }
        }
    }

    /// Of the plan itself; the schema puts them before the records.
    fn property(&mut self, el: El) {
        let p = &mut self.plan;
        let s = el.text.trim();
        let minutes = || Some(number(s) * 10.0).filter(|&n| n > 0.0);
        match el.name.as_str() {
            "Title" => p.title = el.text,
            "Name" if p.title.is_empty() => {
                p.title = s.strip_suffix(".xml").unwrap_or(s).to_owned();
            }
            "Author" => p.author = el.text,
            "Company" => p.company = el.text,
            "StartDate" => p.start = when(s),
            "FinishDate" => p.finish = when(s),
            "SaveVersion" => {
                p.version = match number(s) as i32 {
                    ..=11 => Version::V9,
                    12 | 13 => Version::V12,
                    14 => Version::V14,
                    _ => Version::V15,
                };
            }
            "CurrencySymbol" => p.currency.symbol = el.text,
            "CurrencyDigits" => p.currency.digits = number(s).clamp(0.0, 4.0) as u8,
            "CurrencySymbolPosition" => {
                let place = number(s) as u8;
                (p.currency.after, p.currency.space) = (place & 1 != 0, place & 2 != 0);
            }
            "CalendarUID" => self.calendar = number(s) as i32,
            "MinutesPerDay" => {
                if let Some(n) = minutes() {
                    // In days until the end.
                    let days = self.lengths.month / self.lengths.day;
                    (self.lengths.day, self.lengths.month) = (n, n * days);
                }
            }
            "MinutesPerWeek" => self.lengths.week = minutes().unwrap_or(self.lengths.week),
            "DaysPerMonth" => {
                let days = Some(number(s)).filter(|&n| n > 0.0).unwrap_or(20.0);
                self.lengths.month = self.lengths.day * days;
            }
            "DurationFormat" => self.lengths.usual = number(s) as i16,
            _ => {}
        }
    }

    fn record(&mut self, el: El) {
        match el.name.as_str() {
            "Task" => self.task(&el),
            "Resource" => self.resource(&el),
            "Assignment" => {
                let (task, resource) = (el.int("TaskUID"), el.int("ResourceUID"));
                if let (Some(task), Some(resource)) = (task, resource) {
                    self.plan.assignments.push(Assignment {
                        task,
                        resource,
                        units: el.number("Units"),
                        work: hours(el.get("Work")),
                    });
                }
            }
            "Calendar" => {
                let uid = el.int("UID").unwrap_or(0);
                let base = el.int("BaseCalendarUID").unwrap_or(-1);
                // Those of single resources are not needed.
                if el.yes("IsBaseCalendar") != Some(false) || uid == self.calendar {
                    self.calendars.push((uid, base, el));
                }
            }
            "ExtendedAttribute" => {
                let alias = el.text("Alias");
                if let Some((kind, index)) = field(&el)
                    && !alias.trim().is_empty()
                {
                    self.plan.names.push((kind, index, alias));
                }
            }
            _ => {}
        }
    }

    fn duration(&self, el: &El, name: &str, format: &str) -> Option<Duration> {
        let raw = tenths(el.get(name))?;
        let code = el.int(format).unwrap_or(21) as i16;
        let mut d = self
            .lengths
            .duration(raw.round().clamp(0.0, f64::from(i32::MAX)) as i32, code);
        // 53 is the unit of the plan, and says nothing else.
        d.estimated = d.estimated && code != 53;
        Some(d)
    }

    fn task(&mut self, el: &El) {
        let Some(uid) = el.int("UID") else {
            self.plan.missing.tasks += 1;
            return;
        };
        let id = el.int("ID").unwrap_or(self.plan.tasks.len() as i32 + 1);
        let level = el.int("OutlineLevel").unwrap_or_else(|| {
            let number = el.get("OutlineNumber");
            1 + number.matches('.').count() as i32
        });
        if el.yes("IsNull") == Some(true) {
            self.plan.tasks.push(Task {
                uid,
                id,
                blank: true,
                ..Task::default()
            });
            return;
        }
        // The plan itself.
        if level <= 0 || (uid == 0 && id == 0) {
            return;
        }
        let manual = el.yes("Manual") == Some(true);
        let own = |name: &str| el.time(name).filter(|_| manual);
        let text = |name: &str| if manual { el.text(name) } else { String::new() };
        let mut duration = self
            .duration(el, "ManualDuration", "DurationFormat")
            .filter(|_| manual)
            .or_else(|| self.duration(el, "Duration", "DurationFormat"));
        if let (Some(d), Some(guess)) = (&mut duration, el.yes("Estimated")) {
            d.estimated = guess;
        }
        let mut baseline = el.all("Baseline");
        let baseline = baseline.find(|b| b.int("Number").unwrap_or(0) == 0);
        let custom = el.all("ExtendedAttribute").filter_map(|a| self.custom(a));
        self.plan.tasks.push(Task {
            code: String::new(),
            uid,
            id,
            level: level.clamp(1, i32::from(u16::MAX)) as u16,
            blank: false,
            name: el.text("Name"),
            wbs: el.text("WBS"),
            summary: false,
            milestone: el.yes("Milestone") == Some(true),
            manual,
            inactive: el.yes("Active") == Some(false),
            start: own("ManualStart").or_else(|| el.time("Start")),
            finish: own("ManualFinish").or_else(|| el.time("Finish")),
            duration,
            start_text: text("StartText"),
            finish_text: text("FinishText"),
            duration_text: text("DurationText"),
            percent: el.number("PercentComplete").clamp(0.0, 100.0) as u8,
            actual_start: el.time("ActualStart"),
            actual_finish: el.time("ActualFinish"),
            baseline_start: baseline.and_then(|b| b.time("Start")),
            baseline_finish: baseline.and_then(|b| b.time("Finish")),
            deadline: el.time("Deadline"),
            constraint: el
                .int("ConstraintType")
                .and_then(|c| constraint(c as i16))
                .map(|c| (c, el.time("ConstraintDate"))),
            priority: el.int("Priority").unwrap_or(500).clamp(0, 1000) as i16,
            work: hours(el.get("Work")),
            cost: el.number("Cost") / 100.0,
            notes: el.text("Notes").into_bytes(),
            subproject: if el.yes("IsSubproject") == Some(true) {
                el.text("SubprojectName")
            } else {
                String::new()
            },
            custom: custom.collect(),
        });
        for l in el.all("PredecessorLink") {
            // Of a task in another plan.
            if l.yes("CrossProject") == Some(true) {
                continue;
            }
            let Some(from) = l.int("PredecessorUID") else {
                self.plan.missing.links += 1;
                continue;
            };
            let kind = l
                .int("Type")
                .map_or(Some(LinkKind::FinishToStart), |t| link_kind(t as i16));
            let Some(kind) = kind else {
                self.plan.missing.links += 1;
                continue;
            };
            self.plan.links.push(Link {
                from,
                to: uid,
                kind,
                lag: self.lengths.duration(
                    l.int("LinkLag").unwrap_or(0),
                    l.int("LagFormat").unwrap_or(7) as i16,
                ),
            });
        }
    }

    fn custom(&self, a: &El) -> Option<Custom> {
        let (kind, index) = field(a)?;
        let s = a.get("Value");
        if s.is_empty() {
            return None;
        }
        let value = match kind {
            Kind::Text => Value::Text(a.text("Value")),
            Kind::Number => Value::Number(Some(number(s)).filter(|&n| n != 0.0)?),
            Kind::Date | Kind::Start | Kind::Finish => Value::Date(when(s)?),
            Kind::Cost => Value::Cost(Some(number(s) / 100.0).filter(|&n| n != 0.0)?),
            Kind::Duration => Value::Duration(self.duration(a, "Value", "DurationFormat")?),
        };
        Some(Custom { kind, index, value })
    }

    fn resource(&mut self, el: &El) {
        let Some(uid) = el.int("UID") else {
            self.plan.missing.resources += 1;
            return;
        };
        // An empty row, and the one for tasks nobody was given.
        if el.yes("IsNull") == Some(true) || uid <= 0 && el.get("Name").is_empty() {
            return;
        }
        let kind = match (el.int("Type"), el.yes("IsCostResource")) {
            (_, Some(true)) | (Some(2), _) => ResourceKind::Cost,
            (Some(0), _) => ResourceKind::Material,
            _ => ResourceKind::Work,
        };
        let unit = match kind {
            ResourceKind::Work => rate_unit(el.int("StandardRateFormat").unwrap_or(2) as i16),
            _ => None,
        };
        self.plan.resources.push(Resource {
            uid,
            id: el.int("ID").unwrap_or(uid),
            kind,
            name: el.text("Name"),
            initials: el.text("Initials"),
            group: el.text("Group"),
            code: el.text("Code"),
            email: el.text("EmailAddress"),
            label: el.text("MaterialLabel"),
            max_units: el.number("MaxUnits"),
            rate: self.lengths.rate(el.number("StandardRate"), unit),
            rate_unit: unit,
            work: hours(el.get("Work")),
            cost: el.number("Cost") / 100.0,
            notes: el.text("Notes").into_bytes(),
        });
    }

    fn finish(&mut self) {
        let p = &mut self.plan;
        p.tasks.sort_by_key(|t| t.id);
        p.resources.sort_by_key(|r| r.id);
        let calendars = std::mem::take(&mut self.calendars);
        // The one it is based on first.
        let mut chain: Vec<&El> = Vec::new();
        let mut wanted = self.calendar;
        while let Some(c) = calendars.iter().find(|c| c.0 == wanted) {
            if chain.len() > calendars.len() {
                break;
            }
            chain.push(&c.2);
            wanted = c.1;
        }
        for c in chain.into_iter().rev() {
            read_calendar(c, &mut p.calendar, &mut p.missing);
        }
        crate::settle(p);
    }
}

fn is_list(name: &str) -> bool {
    matches!(
        name,
        "Tasks" | "Resources" | "Assignments" | "Calendars" | "ExtendedAttributes"
    )
}

/// The field a record of an attribute is about: `188743731` is Text1.
fn field(a: &El) -> Option<(Kind, u8)> {
    let id = a.get("FieldID").parse::<u32>().ok()?;
    (id >> 16 == 0x0B40).then(|| names_of(id as u16)).flatten()
}

/// The days of the week that are set, Sunday first.
fn week(el: &El) -> [Option<bool>; 7] {
    let mut all = [None; 7];
    for d in el
        .kid("WeekDays")
        .into_iter()
        .flat_map(|w| w.all("WeekDay"))
    {
        if let Some(i @ 1..=7) = d.int("DayType") {
            all[i as usize - 1] = d.yes("DayWorking");
        }
    }
    all
}

/// The first and the last day of a time.
fn span(el: &El) -> Option<(i32, i32)> {
    let t = el.kid("TimePeriod")?;
    let from = t.time("FromDate")?.day();
    // Midnight is the end of the day before.
    let to = t.time("ToDate").map_or(from, |t| Time(t.0 - 1).day());
    Some((from, to.max(from)))
}

fn read_calendar(el: &El, all: &mut Calendar, missing: &mut Missing) {
    for (day, set) in all.week.iter_mut().zip(week(el)) {
        *day = set.unwrap_or(*day);
    }
    // Weeks that differ for some time. Exceptions are over them.
    for w in el
        .kid("WorkWeeks")
        .into_iter()
        .flat_map(|w| w.all("WorkWeek"))
    {
        let days = week(w);
        let Some((from, to)) = span(w).filter(|_| days.iter().any(Option::is_some)) else {
            continue;
        };
        for (n, set) in days.into_iter().enumerate() {
            let Some(works) = set else { continue };
            let again = Repeat {
                kind: 6,
                week: 1 << n,
                every: 1,
                ..Repeat::default()
            };
            let _ = again.add((from, to, works), &mut all.exceptions);
        }
    }
    let list = el.kid("Exceptions");
    // Before 2007 they were among the days of the week.
    let old = el
        .kid("WeekDays")
        .into_iter()
        .flat_map(|w| w.all("WeekDay"))
        .filter(|d| list.is_none() && d.int("DayType") == Some(0));
    for e in list.into_iter().flat_map(|l| l.all("Exception")).chain(old) {
        let Some((from, to)) = span(e) else {
            missing.values += 1;
            continue;
        };
        let int = |name| e.int(name).unwrap_or(0);
        let again = Repeat {
            kind: int("Type"),
            month: (int("Month").clamp(-1, 12) + 1).cast_unsigned(),
            day: int("MonthDay").max(0).cast_unsigned(),
            nth: int("MonthPosition"),
            weekday: int("MonthItem"),
            week: int("DaysOfWeek") as u8,
            every: int("Period"),
        };
        let works = e.yes("DayWorking") == Some(true);
        match again.add((from, to, works), &mut all.exceptions) {
            Ok(()) => {}
            Err(Lost::One) => missing.values += 1,
            Err(Lost::Rest) => {
                missing.values += 1;
                break;
            }
        }
    }
}
