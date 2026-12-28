//! Project 98: records of a fixed layout, and texts in blocks that point to each other.
//!
//! Only tasks could be checked against a file; links, resources and assignments follow what is
//! publicly known of the format, and are kept when what they refer to exists.

use std::cell::Cell;
use std::collections::HashSet;

use specular_cfb::Cfb;

use crate::modern::{constraint, link_kind};
use crate::tables::{Lengths, Props, Room, i16_at, i32_at, stream, u32_at, utf16};
use crate::time::Time;
use crate::{
    Assignment, Calendar, Currency, Error, Link, Missing, Project, Resource, Result, Task,
};
use crate::{ResourceKind, Version};

const TASK: usize = 316;
const LINK: usize = 36;
const RESOURCE: usize = 196;
const ASSIGNMENT: usize = 204;

/// Six bytes of money or time.
fn long6(b: &[u8], at: usize) -> f64 {
    let low = u32_at(b, at).unwrap_or(0);
    let high = i16_at(b, at + 4).unwrap_or(0);
    f64::from(high) * 4_294_967_296.0 + f64::from(low)
}

/// The texts of a table.
struct Texts {
    data: Vec<u8>,
    room: Room,
}

impl Texts {
    fn new(data: Vec<u8>) -> Texts {
        let room = Room::new(data.len());
        Texts { data, room }
    }

    /// A record names a text by the complement of where it begins.
    fn get(&self, record: &[u8], at: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut read = || {
            let mut at = usize::try_from(-1 - i64::from(i32_at(record, at)?)).ok()?;
            if at == 0 {
                return None;
            }
            let long = u32_at(&self.data, at + 4)? as usize;
            if long > self.data.len() || !self.room.take(long) {
                return None;
            }
            let mut next = i32_at(&self.data, at)?;
            at += 8;
            let mut room = 28;
            loop {
                let part = room.min(long - out.len());
                out.extend_from_slice(self.data.get(at..at + part)?);
                if out.len() >= long || next < 0 {
                    return Some(());
                }
                at = usize::try_from(next).ok()?;
                next = i32_at(&self.data, at)?;
                at += 4;
                room = 32;
            }
        };
        if read().is_none() {
            out.clear();
        }
        out
    }

    fn text(&self, record: &[u8], at: usize) -> String {
        utf16(&self.get(record, at))
    }
}

pub fn read(file: &Cfb<'_>) -> Result<Project> {
    let lost = Cell::new(0);
    let own = stream(file, "Props", &lost);
    let own = Props::new(&own);
    if own.short(893_386_752).unwrap_or(0) & 1 != 0 {
        return Err(Error::Protected);
    }
    let props = stream(file, "   1/Props", &lost);
    let props = Props::new(&props);
    let lengths = Lengths::new(&props);
    let records = |name: &str| stream(file, &format!("   1/{name}/FixFix   0"), &lost);
    let texts = |name: &str| {
        let b = stream(file, &format!("   1/{name}/FixDeferFix   0"), &lost);
        Texts::new(b.into_owned())
    };
    let mut missing = Missing::default();

    let words = texts("TBkndTask");
    let data = records("TBkndTask");
    if data.is_empty() {
        return Err(Error::Damaged("the list of tasks is missing"));
    }
    let mut tasks: Vec<Task> = Vec::new();
    for r in data.chunks_exact(TASK) {
        let int = |at| i32_at(r, at).unwrap_or(0);
        let short = |at| i16_at(r, at).unwrap_or(0);
        let time = |at| Time::read(&r[at..]);
        let uid = int(0);
        // The first rows are left from another program; the others are deleted ones.
        if uid < 1 || short(272) != 0 || uid & 0xFFFF_0000u32.cast_signed() != 0 {
            continue;
        }
        let duration = lengths.duration(int(68), short(72));
        let done = f64::from(int(74)) / f64::from(int(68).max(1));
        let name = words.text(r, 264);
        missing.values += u32::from(name.is_empty() && int(264) < -1);
        tasks.push(Task {
            uid,
            id: int(4),
            level: short(48).max(1).cast_unsigned(),
            name,
            milestone: int(68) == 0,
            start: time(96),
            finish: time(100),
            duration: Some(duration),
            percent: (done * 100.0).round().clamp(0.0, 100.0) as u8,
            actual_start: time(104),
            actual_finish: time(108),
            baseline_start: time(112),
            baseline_finish: time(116),
            constraint: constraint(short(88)).map(|c| (c, time(120))),
            priority: i16::from(r[124].min(9)) * 100 + 100,
            work: long6(r, 168) / 60_000.0,
            cost: long6(r, 222) / 100.0,
            ..Task::default()
        });
    }
    tasks.sort_by_key(|t| t.id);
    let known: HashSet<i32> = tasks.iter().map(|t| t.uid).collect();

    let links = records("TBkndCons");
    let links = links.chunks_exact(LINK).filter_map(|r| {
        let (from, to) = (i32_at(r, 12)?, i32_at(r, 16)?);
        let live = i32_at(r, 28)? == 0 && from != to;
        let link = Link {
            from,
            to,
            kind: link_kind(i16_at(r, 20)?)?,
            lag: lengths.duration(i32_at(r, 24)?, i16_at(r, 22)?),
        };
        (live && known.contains(&from) && known.contains(&to)).then_some(link)
    });
    let links = links.collect();

    let words = texts("TBkndRsc");
    let resources = records("TBkndRsc");
    let mut resources: Vec<Resource> = resources
        .chunks_exact(RESOURCE)
        .filter_map(|r| {
            let uid = i32_at(r, 0)?;
            if uid <= 0 || uid >= 0xFFFF || i16_at(r, 164)? != 0 {
                return None;
            }
            let name = words.text(r, 160);
            if name.is_empty() {
                missing.resources += u32::from(i32_at(r, 160)? < -1);
                return None;
            }
            Some(Resource {
                uid,
                id: i32_at(r, 4).unwrap_or(0),
                kind: ResourceKind::Work,
                name,
                ..Resource::default()
            })
        })
        .collect();
    resources.sort_by_key(|r| r.id);
    let staff: HashSet<i32> = resources.iter().map(|r| r.uid).collect();

    let mut seen = HashSet::new();
    let assignments = records("TBkndAssn");
    let assignments = assignments.chunks_exact(ASSIGNMENT).filter_map(|r| {
        let (task, resource) = (i32_at(r, 16)?, i32_at(r, 20)?);
        let live = i16_at(r, 168)? == 0 && known.contains(&task) && staff.contains(&resource);
        (live && seen.insert((task, resource))).then_some(Assignment {
            task,
            resource,
            units: 0.0,
            work: 0.0,
        })
    });
    let assignments = assignments.collect();
    missing.values += lost.get();
    Ok(Project {
        version: Version::V8,
        title: String::new(),
        author: String::new(),
        company: String::new(),
        start: tasks.iter().filter_map(|t| t.start).min(),
        finish: tasks.iter().filter_map(|t| t.finish).max(),
        currency: Currency {
            symbol: String::new(),
            digits: 2,
            after: false,
            space: false,
        },
        tasks,
        links,
        resources,
        assignments,
        calendar: Calendar::default(),
        names: Vec::new(),
        missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_in_a_circle_is_not_read_without_end() {
        // Its second part is followed by itself.
        const LONG: usize = 1 << 20;
        let mut d = vec![0; LONG];
        d[8..12].copy_from_slice(&40i32.to_le_bytes());
        d[12..16].copy_from_slice(&(LONG as u32).to_le_bytes());
        d[16..44].copy_from_slice(&b"x\0".repeat(14));
        d[40..44].copy_from_slice(&40i32.to_le_bytes());
        d[44..76].copy_from_slice(&b"y\0".repeat(16));
        let texts = Texts::new(d);
        let record = (-9i32).to_le_bytes();
        assert_eq!(texts.get(&record, 0).len(), LONG);
        let whole = (1..1000).filter(|_| !texts.get(&record, 0).is_empty());
        // Eight times the file and 16 MB, without the one above.
        assert_eq!(whole.count(), 8 + 16 - 1);
    }
}
