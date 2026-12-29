//! Reads the plans of Microsoft Project (`.mpp`, `.mpt`, and what it exchanges with other
//! programs: XML and `.mpx`): the tasks, how they depend on each
//! other, who works on them, and the days off.
//!
//! A plan is a compound file. Since Project 2000 every kind of thing has a table of its own: one
//! stream says where each record begins, one holds the parts of a fixed size, and one the texts.
//! Where a field lies in a record is told by a map in the project's properties. Project 98 has
//! records of a fixed layout instead.
//!
//! The layout was learned from the `mpp-reader` crate (LGPL-3.0-or-later) and what is publicly
//! known about the format, and checked against files of Project 98, 2000, 2007 and 2010.

mod modern;
mod mpx;
mod old;
mod repeat;
mod tables;
mod time;
mod xml;

use std::collections::HashSet;

pub use mpx::read as read_mpx;
use specular_cfb::Cfb;
pub use time::{Time, date, weekday};
pub use xml::{read as read_xml, sniff as sniff_xml};

/// Which program wrote the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Version {
    /// Project 98 and older.
    V8,
    /// Project 2000, 2002 and 2003.
    V9,
    /// Project 2007.
    V12,
    /// Project 2010.
    V14,
    /// Project 2013 and later.
    V15,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a Project file")]
    NotProject,
    /// Opening it needs a password. The parts of the file are scrambled then.
    #[error("the file is protected by a password")]
    Protected,
    /// Older than Project 98, or not a plan.
    #[error("this kind of Project file is not supported")]
    Unsupported,
    #[error("the file is damaged: {0}")]
    Damaged(&'static str),
    #[error(transparent)]
    Container(#[from] specular_cfb::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The units a duration is written in. Elapsed ones run through nights and days off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    Minutes,
    Hours,
    #[default]
    Days,
    Weeks,
    Months,
    /// Of rates only.
    Years,
    Percent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Duration {
    /// In its own unit.
    pub value: f64,
    pub unit: Unit,
    pub elapsed: bool,
    /// Shown with a question mark.
    pub estimated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Text,
    Number,
    Date,
    Start,
    Finish,
    Cost,
    Duration,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(f64),
    Date(Time),
    Cost(f64),
    Duration(Duration),
}

/// A field that users give a meaning of their own, such as Text1.
#[derive(Clone, Debug, PartialEq)]
pub struct Custom {
    pub kind: Kind,
    /// From 1.
    pub index: u8,
    pub value: Value,
}

/// When a task may take place, as the user limited it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Constraint {
    AsLateAsPossible,
    MustStartOn,
    MustFinishOn,
    StartNoEarlierThan,
    StartNoLaterThan,
    FinishNoEarlierThan,
    FinishNoLaterThan,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub uid: i32,
    /// The number of its row, as shown.
    pub id: i32,
    /// 1 for the outermost.
    pub level: u16,
    /// An empty row; nothing else is set.
    pub blank: bool,
    pub name: String,
    /// What people call it by, where that is not the number of its row.
    pub code: String,
    pub wbs: String,
    /// Has tasks under it.
    pub summary: bool,
    pub milestone: bool,
    /// Its dates were set by hand.
    pub manual: bool,
    /// Taken out of the plan, but kept in the list.
    pub inactive: bool,
    pub start: Option<Time>,
    pub finish: Option<Time>,
    pub duration: Option<Duration>,
    /// What was typed instead of a date or a duration.
    pub start_text: String,
    pub finish_text: String,
    pub duration_text: String,
    /// 0 to 100.
    pub percent: u8,
    pub actual_start: Option<Time>,
    pub actual_finish: Option<Time>,
    pub baseline_start: Option<Time>,
    pub baseline_finish: Option<Time>,
    pub deadline: Option<Time>,
    pub constraint: Option<(Constraint, Option<Time>)>,
    /// 500 is the usual one.
    pub priority: i16,
    /// In hours.
    pub work: f64,
    pub cost: f64,
    /// An RTF document, or plain text.
    pub notes: Vec<u8>,
    /// Another plan put in here.
    pub subproject: String,
    pub custom: Vec<Custom>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    FinishToFinish,
    FinishToStart,
    StartToFinish,
    StartToStart,
}

/// `to` waits for `from`. Both are [`Task::uid`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub from: i32,
    pub to: i32,
    pub kind: LinkKind,
    pub lag: Duration,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResourceKind {
    #[default]
    Work,
    Material,
    Cost,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resource {
    pub uid: i32,
    pub id: i32,
    pub kind: ResourceKind,
    pub name: String,
    pub initials: String,
    pub group: String,
    pub code: String,
    pub email: String,
    /// What a material is measured in.
    pub label: String,
    /// 1 is one person all day.
    pub max_units: f64,
    pub rate: f64,
    /// What the rate is for; `None` is each piece.
    pub rate_unit: Option<Unit>,
    pub work: f64,
    pub cost: f64,
    pub notes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Assignment {
    pub task: i32,
    pub resource: i32,
    pub units: f64,
    pub work: f64,
}

/// The days nobody works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calendar {
    /// From Sunday.
    pub week: [bool; 7],
    /// First and last day, as [`Time::day`], and whether they are worked.
    pub exceptions: Vec<(i32, i32, bool)>,
}

impl Default for Calendar {
    fn default() -> Calendar {
        Calendar {
            week: [false, true, true, true, true, true, false],
            exceptions: Vec::new(),
        }
    }
}

impl Calendar {
    pub fn works(&self, day: i32) -> bool {
        let special = self.exceptions.iter().rev();
        special
            .into_iter()
            .find(|e| (e.0..=e.1).contains(&day))
            .map_or(self.week[time::weekday(day)], |e| e.2)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Currency {
    pub symbol: String,
    pub digits: u8,
    pub after: bool,
    pub space: bool,
}

/// What could not be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    /// Records that end too early or lie outside of the file.
    pub tasks: u32,
    pub links: u32,
    pub resources: u32,
    pub assignments: u32,
    /// Texts and other values.
    pub values: u32,
    /// The file ends too early.
    pub end: bool,
}

/// An exception that can't be told; with `Rest`, all that follow are left out, too.
enum Lost {
    One,
    Rest,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub version: Version,
    pub title: String,
    pub author: String,
    pub company: String,
    pub start: Option<Time>,
    pub finish: Option<Time>,
    pub currency: Currency,
    /// In the order they are shown.
    pub tasks: Vec<Task>,
    pub links: Vec<Link>,
    pub resources: Vec<Resource>,
    pub assignments: Vec<Assignment>,
    pub calendar: Calendar,
    /// The names users gave to [`Custom`] fields.
    pub names: Vec<(Kind, u8, String)>,
    pub missing: Missing,
}

/// What `\x01CompObj` says about the program and the format.
fn identity(file: &Cfb<'_>) -> Option<(String, String)> {
    let b = file.read("\u{1}CompObj").ok()?;
    let mut at = 28;
    let mut next = || {
        let n = u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4;
        let s = b.get(at..at.checked_add(n)?)?;
        at += n;
        Some(String::from_utf8_lossy(s.strip_suffix(&[0]).unwrap_or(s)).into_owned())
    };
    Some((next()?, next()?))
}

fn version(file: &Cfb<'_>) -> Option<Version> {
    let (program, format) = identity(file)?;
    let number = format.strip_prefix("MSProject.").map(|f| {
        let digits = f.trim_start_matches(|c: char| !c.is_ascii_digit());
        digits.parse::<u32>().unwrap_or(0)
    })?;
    Some(match number {
        8 => Version::V8,
        9 => Version::V9,
        12 => Version::V12,
        14 => {
            // Later ones write the same format with some things in other places.
            let major = program
                .strip_suffix(".0")
                .and_then(|p| p.rsplit(|c: char| !c.is_ascii_digit()).next())
                .and_then(|v| v.parse::<u32>().ok());
            if major.is_some_and(|v| v > 14) {
                Version::V15
            } else {
                Version::V14
            }
        }
        _ => return None,
    })
}

/// Tells a plan of Project from other files, also when it is one that can't be read.
pub fn sniff(data: &[u8]) -> bool {
    specular_cfb::sniff(data)
        && Cfb::open(data)
            .ok()
            .and_then(|f| identity(&f))
            .is_some_and(|(_, format)| format.starts_with("MSProject."))
}

pub fn open(data: &[u8]) -> Result<Project> {
    if !specular_cfb::sniff(data) {
        return Err(Error::NotProject);
    }
    let file = Cfb::open(data)?;
    let (_, format) = identity(&file).ok_or(Error::NotProject)?;
    if !format.starts_with("MSProject.") {
        return Err(Error::NotProject);
    }
    let mut plan = match version(&file).ok_or(Error::Unsupported)? {
        Version::V8 => old::read(&file)?,
        v => modern::read(&file, v)?,
    };
    outline(&mut plan.tasks);
    Ok(plan)
}

/// What the files that are read as text have in common: links and work of tasks that are not
/// there are left out.
fn settle(p: &mut Project) {
    let known: HashSet<i32> = p.tasks.iter().filter(|t| !t.blank).map(|t| t.uid).collect();
    let staff: HashSet<i32> = p.resources.iter().map(|r| r.uid).collect();
    p.links
        .retain(|l| l.from != l.to && known.contains(&l.from) && known.contains(&l.to));
    p.assignments
        .retain(|a| known.contains(&a.task) && staff.contains(&a.resource));
    outline(&mut p.tasks);
}

/// Rows in order, and which of them have others under them.
fn outline(tasks: &mut [Task]) {
    let mut below = 0;
    for t in tasks.iter_mut().rev().filter(|t| !t.blank) {
        t.summary = below > t.level;
        below = t.level;
    }
}
