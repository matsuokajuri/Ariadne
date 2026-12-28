//! Project 2000 and later.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};

use specular_cfb::Cfb;

use crate::tables::{Fields, Lengths, Map, Place, Props, Room, Rows, Values};
use crate::tables::{i16_at, i32_at, stream, u16_at, u32_at, utf16};
use crate::time::{self, Time};
use crate::{Assignment, Calendar, Constraint, Currency, Custom, Error, Kind, Link};
use crate::{
    LinkKind, Missing, Project, Resource, ResourceKind, Result, Task, Unit, Value, Version,
};

/// The streams of one table.
struct Table<'a> {
    meta: Cow<'a, [u8]>,
    data: Cow<'a, [u8]>,
    meta2: Cow<'a, [u8]>,
    data2: Cow<'a, [u8]>,
    var_meta: Cow<'a, [u8]>,
    var_data: Cow<'a, [u8]>,
}

impl<'a> Table<'a> {
    fn read(file: &Cfb<'a>, folder: &str, lost: &Cell<u32>) -> Table<'a> {
        let get = |name| stream(file, &format!("{folder}/{name}"), lost);
        Table {
            meta: get("FixedMeta"),
            data: get("FixedData"),
            meta2: get("Fixed2Meta"),
            data2: get("Fixed2Data"),
            var_meta: get("VarMeta"),
            var_data: get("Var2Data"),
        }
    }

    /// The records; `None` when there are none, which counts in `lost` if there should be.
    fn rows(&self, width: usize, lost: &mut u32) -> Option<Rows<'_>> {
        let rows = Rows::new(&self.meta, &self.data, width);
        *lost += u32::from(rows.is_none() && !self.meta.is_empty());
        rows
    }

    fn values(&self, version: Version, missing: &mut Missing) -> Values<'_> {
        let values = Values::new(&self.var_meta, &self.var_data, version);
        missing.values += u32::from(values.is_none() && !self.var_meta.is_empty());
        values.unwrap_or_default()
    }

    fn room(&self) -> Room {
        Room::new(self.data.len() + self.data2.len() + self.var_data.len())
    }
}

mod key {
    pub const TASKS: [u32; 2] = [131_092, 50_331_668];
    pub const RESOURCES: [u32; 2] = [131_093, 50_331_669];
    pub const ASSIGNMENTS: [u32; 2] = [131_095, 50_331_671];
    pub const START: u32 = 37_748_738;
    pub const FINISH: u32 = 37_748_739;
    pub const TITLE: u32 = 37_748_744;
    pub const AUTHOR: u32 = 37_748_748;
    pub const COMPANY: u32 = 37_748_736;
    pub const SYMBOL: u32 = 37_748_752;
    pub const PLACEMENT: u32 = 37_748_753;
    pub const DIGITS: u32 = 37_748_754;
    pub const CALENDAR: u32 = 37_748_750;
    pub const WEEK: u32 = 37_753_736;
    pub const ALIASES: u32 = 1_048_577;
    pub const PROTECTION: u32 = 893_386_752;
    pub const SCRAMBLED: u32 = 893_386_759;
}

/// The numbers of the fields of tasks.
mod task {
    pub const WORK: u16 = 0x00;
    pub const COST: u16 = 0x05;
    pub const NAME: u16 = 0x0E;
    pub const NOTES: u16 = 0x0F;
    pub const WBS: u16 = 0x10;
    pub const CONSTRAINT: u16 = 0x11;
    pub const CONSTRAINT_DATE: u16 = 0x12;
    pub const ID: u16 = 0x17;
    pub const PRIORITY: u16 = 0x19;
    pub const SUBPROJECT: u16 = 0x1A;
    pub const DURATION: u16 = 0x1D;
    pub const PERCENT: u16 = 0x20;
    pub const START: u16 = 0x23;
    pub const FINISH: u16 = 0x24;
    pub const ACTUAL_START: u16 = 0x29;
    pub const ACTUAL_FINISH: u16 = 0x2A;
    pub const BASELINE_START: u16 = 0x2B;
    pub const BASELINE_FINISH: u16 = 0x2C;
    pub const UID: u16 = 0x56;
    pub const DURATION_UNIT: u16 = 0xB5;
    pub const LEVEL: u16 = 0xF9;
    pub const DEADLINE: u16 = 0x1B5;
    // Set by hand, since 2010.
    pub const HAND_START: u16 = 0x503;
    pub const HAND_FINISH: u16 = 0x504;
    pub const START_TEXT: u16 = 0x505;
    pub const FINISH_TEXT: u16 = 0x506;
    pub const DURATION_TEXT: u16 = 0x507;
    pub const HAND_DURATION: u16 = 0x508;
    pub const HAND_UNIT: u16 = 0x509;
    pub const BASELINE_START_14: u16 = 0x513;
    pub const BASELINE_FINISH_14: u16 = 0x514;

    pub const TEXT: [u16; 30] = [
        0x33, 0x36, 0x39, 0x3C, 0x3F, 0x42, 0x43, 0x44, 0x45, 0x46, 0x13D, 0x13E, 0x13F, 0x140,
        0x141, 0x142, 0x143, 0x144, 0x145, 0x146, 0x147, 0x148, 0x149, 0x14A, 0x14B, 0x14C, 0x14D,
        0x14E, 0x14F, 0x150,
    ];
    pub const STARTS: [u16; 10] = [
        0x34, 0x37, 0x3A, 0x3D, 0x40, 0x11A, 0x11C, 0x11E, 0x120, 0x122,
    ];
    pub const FINISHES: [u16; 10] = [
        0x35, 0x38, 0x3B, 0x3E, 0x41, 0x11B, 0x11D, 0x11F, 0x121, 0x123,
    ];
    pub const NUMBERS: [u16; 20] = [
        0x57, 0x58, 0x59, 0x5A, 0x5B, 0x12E, 0x12F, 0x130, 0x131, 0x132, 0x133, 0x134, 0x135,
        0x136, 0x137, 0x138, 0x139, 0x13A, 0x13B, 0x13C,
    ];
    pub const DURATIONS: [u16; 10] = [
        0x67, 0x68, 0x69, 0x113, 0x114, 0x115, 0x116, 0x117, 0x118, 0x119,
    ];
    pub const DURATION_UNITS: [u16; 10] = [
        0xB7, 0xB8, 0xB9, 0x151, 0x152, 0x153, 0x154, 0x155, 0x156, 0x157,
    ];
    pub const DATES: [u16; 10] = [
        0x109, 0x10A, 0x10B, 0x10C, 0x10D, 0x10E, 0x10F, 0x110, 0x111, 0x112,
    ];
    pub const COSTS: [u16; 10] = [
        0x6A, 0x6B, 0x6C, 0x102, 0x103, 0x104, 0x105, 0x106, 0x107, 0x108,
    ];
}

/// The places of the fields in a file without a map.
fn usual_task(version: Version) -> Vec<(u16, Place)> {
    use Place::{First, Second, Value};
    use task::*;
    let same = [(UID, First(0)), (ID, First(4)), (LEVEL, First(40))];
    let rest: &[(u16, Place)] = if version >= Version::V14 {
        &[
            (DURATION, First(42)),
            (DURATION_UNIT, First(46)),
            (CONSTRAINT, First(56)),
            (START, First(64)),
            (FINISH, First(68)),
            (ACTUAL_START, First(72)),
            (ACTUAL_FINISH, First(76)),
            (CONSTRAINT_DATE, First(80)),
            (PRIORITY, First(88)),
            (PERCENT, First(90)),
            (DEADLINE, First(122)),
            (WORK, First(126)),
            (COST, First(150)),
            (NAME, Value(NAME)),
            (WBS, Value(WBS)),
            (NOTES, Value(NOTES)),
            (SUBPROJECT, Value(SUBPROJECT)),
            (HAND_START, Second(50)),
            (HAND_FINISH, Second(54)),
            (HAND_DURATION, Second(58)),
            (HAND_UNIT, Second(62)),
            (START_TEXT, Value(START_TEXT)),
            (FINISH_TEXT, Value(FINISH_TEXT)),
            (DURATION_TEXT, Value(DURATION_TEXT)),
            (BASELINE_START_14, Value(BASELINE_START_14)),
            (BASELINE_FINISH_14, Value(BASELINE_FINISH_14)),
        ]
    } else {
        &[
            (DURATION, First(60)),
            (DURATION_UNIT, First(64)),
            (CONSTRAINT, First(80)),
            (START, First(88)),
            (FINISH, First(92)),
            (ACTUAL_START, First(96)),
            (ACTUAL_FINISH, First(100)),
            (BASELINE_START, First(104)),
            (BASELINE_FINISH, First(108)),
            (CONSTRAINT_DATE, First(112)),
            (PRIORITY, First(120)),
            (PERCENT, First(122)),
            (DEADLINE, First(164)),
            (WORK, First(168)),
            (COST, First(200)),
            (WBS, Value(10)),
            (NAME, Value(11)),
            (NOTES, Value(144)),
            (SUBPROJECT, Value(160)),
        ]
    };
    same.into_iter().chain(rest.iter().copied()).collect()
}

/// The numbers of the fields of resources.
mod resource {
    pub const ID: u16 = 0x00;
    pub const NAME: u16 = 0x01;
    pub const INITIALS: u16 = 0x02;
    pub const GROUP: u16 = 0x03;
    pub const MAX_UNITS: u16 = 0x04;
    pub const RATE: u16 = 0x06;
    pub const CODE: u16 = 0x0A;
    pub const COST: u16 = 0x0C;
    pub const WORK: u16 = 0x0D;
    pub const NOTES: u16 = 0x14;
    pub const UID: u16 = 0x1B;
    pub const EMAIL: u16 = 0x23;
    pub const RATE_UNIT: u16 = 0x46;
    pub const LABEL: u16 = 0x12B;
}

fn usual_resource(version: Version) -> Vec<(u16, Place)> {
    use Place::{First, Value};
    use resource::*;
    let same = [
        (UID, First(0)),
        (ID, First(4)),
        (RATE_UNIT, First(8)),
        (RATE, First(28)),
        (MAX_UNITS, First(44)),
        (WORK, First(52)),
        (COST, First(140)),
        (NAME, Value(1)),
    ];
    let new = version >= Version::V14;
    let texts = [
        (INITIALS, if new { INITIALS } else { 3 }),
        (GROUP, if new { GROUP } else { 4 }),
        (CODE, if new { CODE } else { 5 }),
        (EMAIL, if new { EMAIL } else { 6 }),
        (LABEL, if new { LABEL } else { 8 }),
        (NOTES, if new { NOTES } else { 124 }),
    ];
    let texts = texts.map(|(id, key)| (id, Value(key)));
    same.into_iter().chain(texts).collect()
}

mod assignment {
    pub const UID: u16 = 0x00;
    pub const TASK: u16 = 0x01;
    pub const RESOURCE: u16 = 0x02;
    pub const UNITS: u16 = 0x07;
    pub const WORK: u16 = 0x08;
}

fn usual_assignment(version: Version) -> Vec<(u16, Place)> {
    use Place::First;
    use assignment::*;
    let units = if version >= Version::V14 { 46 } else { 54 };
    vec![
        (UID, First(0)),
        (TASK, First(4)),
        (RESOURCE, First(8)),
        (UNITS, First(units)),
        (WORK, First(units + 8)),
    ]
}

/// Work is counted in thousandths of a minute, money and units in hundredths.
const HOUR: f64 = 60_000.0;

pub fn read(file: &Cfb<'_>, version: Version) -> Result<Project> {
    let (root, folder) = match version {
        Version::V8 | Version::V9 => ("Props9", "   19"),
        Version::V12 => ("Props12", "   112"),
        Version::V14 | Version::V15 => ("Props14", "   114"),
    };
    let lost = Cell::new(0);
    let own = stream(file, root, &lost);
    let own = Props::new(&own);
    let flags = own.short(key::PROTECTION).unwrap_or(0);
    let scrambled = own
        .get(key::SCRAMBLED)
        .is_some_and(|b| b.first() != Some(&0));
    if flags & 1 != 0 || scrambled {
        return Err(Error::Protected);
    }
    let props = file
        .read(&format!("{folder}/Props"))
        .map_err(|_| Error::Damaged("the properties are missing"))?;
    let props = Props::new(&props);
    let lengths = Lengths::new(&props);
    let table = |name: &str| Table::read(file, &format!("{folder}/TBknd{name}"), &lost);
    let map = |keys: [u32; 2], class, usual: &[_]| {
        let own = keys.iter().find_map(|&k| props.get(k));
        Map::new(own, class, version, usual)
    };

    let mut missing = Missing::default();
    let tasks = {
        let map = map(key::TASKS, 0x0B40, &usual_task(version));
        read_tasks(&table("Task"), &map, version, &lengths, &mut missing)?
    };
    let known: HashSet<i32> = tasks.iter().filter(|t| !t.blank).map(|t| t.uid).collect();
    let links = read_links(&table("Cons"), version, &lengths, &known, &mut missing);
    let resources = {
        let map = map(key::RESOURCES, 0x0C40, &usual_resource(version));
        read_resources(&table("Rsc"), &map, version, &mut missing)
    };
    let staff: HashSet<i32> = resources.iter().map(|r| r.uid).collect();
    let assignments = {
        let map = map(key::ASSIGNMENTS, 0x0F40, &usual_assignment(version));
        let mut all = read_assignments(&table("Assn"), &map, version, &mut missing);
        all.retain(|a| known.contains(&a.task) && staff.contains(&a.resource));
        all
    };
    let calendar = calendar(&table("Cal"), &props, version, &mut missing);
    let names = names(
        props.get(key::ALIASES).unwrap_or_default(),
        version,
        &mut missing,
    );
    missing.values += lost.get();
    let placement = props.short(key::PLACEMENT).unwrap_or(0);
    Ok(Project {
        version,
        title: props.text(key::TITLE),
        author: props.text(key::AUTHOR),
        company: props.text(key::COMPANY),
        start: props.time(key::START),
        finish: props.time(key::FINISH),
        currency: Currency {
            symbol: props.text(key::SYMBOL),
            digits: props.short(key::DIGITS).unwrap_or(2).clamp(0, 4) as u8,
            after: placement & 1 != 0,
            space: placement & 2 != 0,
        },
        calendar,
        names,
        tasks,
        links,
        resources,
        assignments,
        missing,
    })
}

fn read_tasks(
    table: &Table<'_>,
    map: &Map,
    version: Version,
    lengths: &Lengths,
    missing: &mut Missing,
) -> Result<Vec<Task>> {
    let rows = Rows::new(&table.meta, &table.data, 47)
        .ok_or(Error::Damaged("the list of tasks is missing"))?;
    let more = Rows::like(&table.meta2, &table.data2, 84..=96, rows.rows.len());
    let room = table.room();
    let values = table.values(version, missing);
    let owners = values.owners();
    let blank = if version >= Version::V14 { 16 } else { 8 };
    let most = map.long.max(blank);
    // Rows of tasks that were deleted or changed stay in the file.
    let mut found: BTreeMap<i32, (bool, Task)> = BTreeMap::new();
    for (i, row) in rows.rows.iter().enumerate() {
        let (Some(first), Some(&flags)) = (rows.record(i, most), row.first()) else {
            missing.tasks += 1;
            continue;
        };
        let (Some(uid), Some(id)) = (i32_at(first, 0), i32_at(first, 4)) else {
            missing.tasks += 1;
            continue;
        };
        // The first three rows are something else; number 0 is the plan itself.
        if uid <= 0 || (flags & 2 != 0 && !owners.contains(&uid)) {
            continue;
        }
        let kept = flags & 4 != 0;
        if found.get(&uid).is_some_and(|old| old.0 && !kept) {
            continue;
        }
        let task = if first.len() <= blank {
            Task {
                uid,
                id,
                blank: true,
                ..Task::default()
            }
        } else if first.len() * 4 < map.long * 3 {
            missing.tasks += 1;
            continue;
        } else {
            let long = more
                .as_ref()
                .map(|m| m.record(i, 1 << 16))
                .unwrap_or_default();
            let fields = Fields {
                map,
                first,
                second: long.unwrap_or_default(),
                values: &values,
                owner: uid,
                lost: Cell::new(0),
                room: &room,
            };
            let flags2 = more.as_ref().and_then(|m| m.rows.get(i)?.get(8).copied());
            let task = one_task(&fields, row, flags2, version, lengths);
            missing.values += fields.lost.get();
            task
        };
        found.insert(uid, (kept, task));
    }
    let mut all: Vec<Task> = found.into_values().map(|t| t.1).collect();
    all.sort_by_key(|t| t.id);
    Ok(all)
}

fn one_task(
    f: &Fields<'_>,
    row: &[u8],
    flags2: Option<u8>,
    version: Version,
    lengths: &Lengths,
) -> Task {
    let bit = |byte: Option<u8>, old: u8, new: u8| {
        let mask = if version == Version::V15 { new } else { old };
        byte.is_some_and(|b| b & mask != 0)
    };
    let hand = version >= Version::V14;
    let manual = hand && bit(flags2, 0x08, 0x80);
    let duration = |id, unit| {
        let raw = f.int(id).filter(|&n| n >= 0)?;
        Some(lengths.duration(raw, f.short(unit).unwrap_or(lengths.usual)))
    };
    let pick = |own: Option<Time>, planned: Option<Time>| if manual { own } else { planned };
    let text = |id| if manual { f.text(id) } else { String::new() };
    let start = f.time(task::START);
    let finish = f.time(task::FINISH);
    let planned = duration(task::DURATION, task::DURATION_UNIT);
    let by_hand = duration(task::HAND_DURATION, task::HAND_UNIT);
    let milestone = match version {
        Version::V15 => (10, 0x02),
        _ => (8, 0x20),
    };
    Task {
        uid: f.owner,
        id: f.int(task::ID).unwrap_or(0),
        level: f.short(task::LEVEL).unwrap_or(1).max(1).cast_unsigned(),
        blank: false,
        name: f.text(task::NAME),
        wbs: f.text(task::WBS),
        summary: false,
        milestone: row.get(milestone.0).is_some_and(|b| b & milestone.1 != 0),
        manual,
        inactive: hand && flags2.is_some() && !bit(flags2, 0x04, 0x40),
        start: pick(f.time(task::HAND_START), start).or(start),
        finish: pick(f.time(task::HAND_FINISH), finish).or(finish),
        duration: if manual { by_hand.or(planned) } else { planned },
        start_text: text(task::START_TEXT),
        finish_text: text(task::FINISH_TEXT),
        duration_text: text(task::DURATION_TEXT),
        percent: f.short(task::PERCENT).unwrap_or(0).clamp(0, 100) as u8,
        actual_start: f.time(task::ACTUAL_START),
        actual_finish: f.time(task::ACTUAL_FINISH),
        baseline_start: f
            .time(task::BASELINE_START_14)
            .or_else(|| f.time(task::BASELINE_START)),
        baseline_finish: f
            .time(task::BASELINE_FINISH_14)
            .or_else(|| f.time(task::BASELINE_FINISH)),
        deadline: f.time(task::DEADLINE),
        constraint: f
            .short(task::CONSTRAINT)
            .and_then(constraint)
            .map(|c| (c, f.time(task::CONSTRAINT_DATE))),
        priority: f.short(task::PRIORITY).unwrap_or(500),
        work: f.number(task::WORK).unwrap_or(0.0) / HOUR,
        cost: f.number(task::COST).unwrap_or(0.0) / 100.0,
        notes: f.bytes(task::NOTES).to_vec(),
        subproject: f.text(task::SUBPROJECT),
        custom: custom(f, lengths),
    }
}

pub fn constraint(code: i16) -> Option<Constraint> {
    Some(match code {
        1 => Constraint::AsLateAsPossible,
        2 => Constraint::MustStartOn,
        3 => Constraint::MustFinishOn,
        4 => Constraint::StartNoEarlierThan,
        5 => Constraint::StartNoLaterThan,
        6 => Constraint::FinishNoEarlierThan,
        7 => Constraint::FinishNoLaterThan,
        _ => return None,
    })
}

fn custom(f: &Fields<'_>, lengths: &Lengths) -> Vec<Custom> {
    let mut all = Vec::new();
    let mut add = |kind, ids: &[u16], read: &dyn Fn(usize, u16) -> Option<Value>| {
        for (i, &id) in ids.iter().enumerate() {
            if let Some(value) = read(i, id)
                && f.keep(size_of::<Custom>())
            {
                let index = i as u8 + 1;
                all.push(Custom { kind, index, value });
            }
        }
    };
    let date = |_, id| f.time(id).map(Value::Date);
    let number = |id, of| f.number(id).filter(|&n| n != 0.0).map(|n| n / of);
    add(Kind::Text, &task::TEXT, &|_, id| {
        Some(f.text(id)).filter(|t| !t.is_empty()).map(Value::Text)
    });
    add(Kind::Number, &task::NUMBERS, &|_, id| {
        number(id, 1.0).map(Value::Number)
    });
    add(Kind::Date, &task::DATES, &date);
    add(Kind::Start, &task::STARTS, &date);
    add(Kind::Finish, &task::FINISHES, &date);
    add(Kind::Cost, &task::COSTS, &|_, id| {
        number(id, 100.0).map(Value::Cost)
    });
    add(Kind::Duration, &task::DURATIONS, &|i, id| {
        let raw = f.int(id).filter(|&n| n > 0)?;
        let unit = f.short(task::DURATION_UNITS[i]).unwrap_or(lengths.usual);
        Some(Value::Duration(lengths.duration(raw, unit)))
    });
    all
}

/// The names given to custom fields: the number of a field and where its name lies.
fn names(b: &[u8], version: Version, missing: &mut Missing) -> Vec<(Kind, u8, String)> {
    // Project 2000 to 2003 kept them in another way, of which there is no sample.
    if version == Version::V9 {
        return Vec::new();
    }
    let count = u32_at(b, 4).unwrap_or(0) as usize;
    let list = b.get(8..).unwrap_or_default().chunks_exact(8);
    let room = Room::new(b.len());
    let one = |e: &[u8]| {
        let (field, at) = (u32_at(e, 0)?, u32_at(e, 4)? as usize);
        let id = (field >> 16 == 0x0B40).then_some(field as u16)?;
        let of = |ids: &[u16]| ids.iter().position(|&n| n == id).map(|i| i as u8 + 1);
        let kinds: [(Kind, &[u16]); 7] = [
            (Kind::Text, &task::TEXT),
            (Kind::Number, &task::NUMBERS),
            (Kind::Date, &task::DATES),
            (Kind::Start, &task::STARTS),
            (Kind::Finish, &task::FINISHES),
            (Kind::Cost, &task::COSTS),
            (Kind::Duration, &task::DURATIONS),
        ];
        let (kind, index) = kinds.iter().find_map(|k| Some((k.0, of(k.1)?)))?;
        let name = b.get(at.checked_add(4)?..)?;
        let long = name.as_chunks::<2>().0.iter().position(|u| *u == [0, 0]);
        if !room.take(long.map_or(name.len(), |n| n * 2)) {
            missing.values += 1;
            return None;
        }
        let name = utf16(name);
        (!name.trim().is_empty()).then_some((kind, index, name))
    };
    list.take(count).filter_map(one).collect()
}

fn read_links(
    table: &Table<'_>,
    version: Version,
    lengths: &Lengths,
    known: &HashSet<i32>,
    missing: &mut Missing,
) -> Vec<Link> {
    // No table: nothing depends on anything.
    let Some(rows) = table.rows(10, &mut missing.links) else {
        return Vec::new();
    };
    let mut found = BTreeMap::new();
    for (i, row) in rows.rows.iter().enumerate() {
        if u16_at(row, 0) != Some(0) {
            continue;
        }
        let Some(r) = rows.record(i, 20).filter(|r| r.len() == 20) else {
            missing.links += 1;
            continue;
        };
        let int = |at| i32_at(r, at).unwrap_or(0);
        let short = |at| i16_at(r, at).unwrap_or(0);
        let (from, to) = (int(4), int(8));
        if from == to || !known.contains(&from) || !known.contains(&to) {
            continue;
        }
        let Some(kind) = link_kind(short(12)) else {
            missing.links += 1;
            continue;
        };
        let lag = if version == Version::V15 {
            lengths.duration(int(14), short(18))
        } else {
            lengths.duration(int(16), short(14))
        };
        // A later record is the one that counts.
        found.insert(
            int(0),
            Link {
                from,
                to,
                kind,
                lag,
            },
        );
    }
    found.into_values().collect()
}

pub fn link_kind(code: i16) -> Option<LinkKind> {
    Some(match code {
        0 => LinkKind::FinishToFinish,
        1 => LinkKind::FinishToStart,
        2 => LinkKind::StartToFinish,
        3 => LinkKind::StartToStart,
        _ => return None,
    })
}

fn read_resources(
    table: &Table<'_>,
    map: &Map,
    version: Version,
    missing: &mut Missing,
) -> Vec<Resource> {
    let Some(rows) = table.rows(37, &mut missing.resources) else {
        return Vec::new();
    };
    let more = Rows::like(&table.meta2, &table.data2, 49..=51, rows.rows.len());
    let room = table.room();
    let values = table.values(version, missing);
    let owners = values.owners();
    let mut found = BTreeMap::new();
    for (i, row) in rows.rows.iter().enumerate() {
        let first = rows.record(i, map.long.max(16)).unwrap_or_default();
        let (Some(uid), Some(&flags)) = (i32_at(first, 0), row.first()) else {
            missing.resources += 1;
            continue;
        };
        if uid <= 0 || first.len() <= 16 || (flags & 2 != 0 && !owners.contains(&uid)) {
            continue;
        }
        let f = Fields {
            map,
            first,
            second: &[],
            values: &values,
            owner: uid,
            lost: Cell::new(0),
            room: &room,
        };
        let bit = |b: Option<&u8>, mask: u8| b.is_some_and(|b| b & mask != 0);
        let works = match version {
            Version::V15 => bit(row.get(12), 0x10),
            _ => bit(row.get(9), 0x02),
        };
        let costs = bit(more.as_ref().and_then(|m| m.rows.get(i)?.get(8)), 0x10);
        let kind = match (works, costs) {
            (true, _) => ResourceKind::Work,
            (_, true) => ResourceKind::Cost,
            _ => ResourceKind::Material,
        };
        let r = Resource {
            uid,
            id: f.int(resource::ID).unwrap_or(0),
            kind,
            name: f.text(resource::NAME),
            initials: f.text(resource::INITIALS),
            group: f.text(resource::GROUP),
            code: f.text(resource::CODE),
            email: f.text(resource::EMAIL),
            label: f.text(resource::LABEL),
            max_units: f.number(resource::MAX_UNITS).unwrap_or(0.0) / 10_000.0,
            rate: f.number(resource::RATE).unwrap_or(0.0),
            rate_unit: rate_unit(f.short(resource::RATE_UNIT).unwrap_or(-1)),
            work: f.number(resource::WORK).unwrap_or(0.0) / HOUR,
            cost: f.number(resource::COST).unwrap_or(0.0) / 100.0,
            notes: f.bytes(resource::NOTES).to_vec(),
        };
        missing.values += f.lost.get();
        found.insert(uid, r);
    }
    let mut all: Vec<Resource> = found.into_values().collect();
    all.sort_by_key(|r| r.id);
    all
}

fn rate_unit(code: i16) -> Option<Unit> {
    Some(match code {
        1 => Unit::Minutes,
        3 => Unit::Days,
        4 => Unit::Weeks,
        5 => Unit::Months,
        8 => return None,
        _ => Unit::Hours,
    })
}

fn read_assignments(
    table: &Table<'_>,
    map: &Map,
    version: Version,
    missing: &mut Missing,
) -> Vec<Assignment> {
    let Some(rows) = table.rows(34, &mut missing.assignments) else {
        return Vec::new();
    };
    let room = table.room();
    let values = table.values(version, missing);
    let owners = values.owners();
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for (i, row) in rows.rows.iter().enumerate() {
        if row.first() != Some(&0) {
            continue;
        }
        let first = rows.record(i, map.long.max(12)).unwrap_or_default();
        let f = Fields {
            map,
            first,
            second: &[],
            values: &values,
            owner: 0,
            lost: Cell::new(0),
            room: &room,
        };
        let uid = f.int(assignment::UID);
        let (Some(uid), Some(task), Some(resource)) =
            (uid, f.int(assignment::TASK), f.int(assignment::RESOURCE))
        else {
            missing.assignments += 1;
            continue;
        };
        // One without values is left over from before.
        if (!values.is_empty() && !owners.contains(&uid)) || !seen.insert((task, resource)) {
            continue;
        }
        all.push(Assignment {
            task,
            resource,
            units: f.number(assignment::UNITS).unwrap_or(0.0) / 10_000.0,
            work: f.number(assignment::WORK).unwrap_or(0.0) / HOUR,
        });
    }
    all
}

const DAY: usize = 60;
const EXCEPTION: usize = 92;
/// Single days that repeated exceptions stand for. Project makes at most 999 of each.
const MAX_DAYS: usize = 1 << 16;

/// Which days of the week are worked; `None` for those that are as usual.
fn week(b: &[u8]) -> [Option<bool>; 7] {
    std::array::from_fn(|i| {
        let d = b.get(i * DAY..(i + 1) * DAY)?;
        let (usual, periods) = (u16_at(d, 0)?, u16_at(d, 2)?);
        (usual == 0 && periods <= 5).then_some(periods > 0)
    })
}

/// The calendar of the plan. Project 2000 to 2003 have four more bytes in front of the week.
fn calendar(
    table: &Table<'_>,
    props: &Props<'_>,
    version: Version,
    missing: &mut Missing,
) -> Calendar {
    let mut all = Calendar::default();
    let skip = if version == Version::V9 { 4 } else { 0 };
    let mut change = |days: [Option<bool>; 7]| {
        for (day, set) in all.week.iter_mut().zip(days) {
            *day = set.unwrap_or(*day);
        }
    };
    // All of them without work is a file that says nothing here.
    let usual = week(
        props
            .get(key::WEEK)
            .and_then(|b| b.get(skip..))
            .unwrap_or_default(),
    );
    if usual.contains(&Some(true)) {
        change(usual);
    }
    let Some(rows) = table.rows(10, &mut missing.values) else {
        return all;
    };
    let room = table.room();
    let values = table.values(version, missing);
    let wanted = props.text(key::CALENDAR);
    let content = if version >= Version::V14 { 8 } else { 3 };
    for i in 0..rows.rows.len() {
        let r = rows.record(i, 12).unwrap_or_default();
        let int = |at| i32_at(r, at).unwrap_or(0);
        let (uid, base) = match version {
            Version::V15 => (int(8), int(0)),
            _ => (int(0), int(4)),
        };
        // Those of single resources are based on another.
        if uid <= 0 || base > 0 {
            continue;
        }
        let name = values.get(uid, 1).ok().flatten().unwrap_or_default();
        if !room.take(name.len()) {
            missing.values += 1;
            break;
        }
        if utf16(name) != wanted {
            continue;
        }
        let own = values.get(uid, content).ok().flatten().unwrap_or_default();
        change(week(own.get(skip..).unwrap_or_default()));
        if version >= Version::V14 {
            all.exceptions = exceptions(own.get(DAY * 7..).unwrap_or_default(), missing);
        }
        break;
    }
    all
}

fn exceptions(b: &[u8], missing: &mut Missing) -> Vec<(i32, i32, bool)> {
    let mut all = Vec::new();
    let mut at = 4;
    let count = u32::from(u16_at(b, 0).unwrap_or(0));
    for i in 0..count {
        let Some(r) = b.get(at..at + EXCEPTION) else {
            missing.values += count - i;
            break;
        };
        let half = |i| i32::from(u16_at(r, i).unwrap_or(0));
        let (from, to, works) = (half(0), half(2), half(14) > 0);
        if from > 0 && to >= from && to < 0xFFFF {
            if !matches!(half(72), 2..=6) && (half(72) != 7 || half(76) < 2) {
                all.push((from, to, works));
            } else if let Some(days) = repeated(r, from, to) {
                if all.len() + days.len() > MAX_DAYS {
                    missing.values += count - i;
                    break;
                }
                all.extend(days.into_iter().map(|d| (d, d, works)));
            } else {
                missing.values += 1;
            }
        }
        let name = u32_at(r, 88).unwrap_or(0) as usize;
        at += EXCEPTION + name.min(b.len()).next_multiple_of(4);
    }
    all
}

/// The days that an exception repeats on; `None` when that can't be told.
fn repeated(r: &[u8], from: i32, to: i32) -> Option<Vec<i32>> {
    let half = |i| i32::from(u16_at(r, i).unwrap_or(0));
    let (first, last) = (time::date(from), time::date(to));
    let years = first.0..=last.0;
    let (month, day) = (u32::from(r[76]) + 1, u32::from(r[77]));
    let months = || {
        let number = |(y, m, _): (i32, u32, u32)| y * 12 + m.cast_signed() - 1;
        let all = number(first)..=number(last);
        let all = all.step_by(half(78).max(1) as usize);
        all.map(|n| (n.div_euclid(12), n.rem_euclid(12).cast_unsigned() + 1))
    };
    let mut days: Vec<i32> = match half(72) {
        // Every year on the same date.
        2 => {
            time::day(2000, month, day)?;
            years.filter_map(|y| time::day(y, month, day)).collect()
        }
        // Every year, such as on the fourth Thursday of November.
        3 => {
            let (nth, weekday) = place(r[77], r[78])?;
            time::day(2000, month, 1)?;
            let day = |y| nth_weekday(y, month, nth, weekday);
            years.filter_map(day).collect()
        }
        // On a date of some months; the last one of those that are too short.
        4 => {
            let day = Some(u32::from(r[76])).filter(|d| (1..=31).contains(d))?;
            let day = |(y, m)| (0..4).find_map(|less| time::day(y, m, day - less));
            months().filter_map(day).collect()
        }
        5 => {
            let (nth, weekday) = place(r[76], r[77])?;
            let day = |(y, m)| nth_weekday(y, m, nth, weekday);
            months().filter_map(day).collect()
        }
        6 if r[76] & 0x7F == 0 => Vec::new(),
        6 => {
            let on = |d: &i32| r[76] >> time::weekday(*d) & 1 != 0;
            let weeks = (from..=to).step_by(7 * half(78).max(1) as usize);
            weeks.flat_map(|d| d..d + 7).filter(on).collect()
        }
        // Every so many days.
        _ => (from..=to).step_by(half(76).max(1) as usize).collect(),
    };
    days.retain(|d| (from..=to).contains(d));
    Some(days)
}

/// Which one in the month, from 0, and which day of the week, as they are stored.
fn place(nth: u8, weekday: u8) -> Option<(u8, u8)> {
    (nth < 5 && (3..10).contains(&weekday)).then(|| (nth, weekday - 3))
}

/// A day of a month by its day of the week. The fifth is the last one.
fn nth_weekday(y: i32, m: u32, nth: u8, weekday: u8) -> Option<i32> {
    let first = time::day(y, m, 1)?;
    let ahead = (i32::from(weekday) - time::weekday(first) as i32).rem_euclid(7);
    let day = first + ahead + 7 * i32::from(nth);
    Some(if time::date(day).1 == m { day } else { day - 7 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An exception for these days, which repeats as the last three say: how, and the four bytes
    /// that tell more.
    fn exception(from: (i32, u32, u32), to: (i32, u32, u32), how: u8, more: [u8; 4]) -> Vec<u8> {
        let day = |(y, m, d)| (time::day(y, m, d).unwrap() as u16).to_le_bytes();
        let mut r = vec![0; EXCEPTION];
        r[..2].copy_from_slice(&day(from));
        r[2..4].copy_from_slice(&day(to));
        r[72] = how;
        r[76..80].copy_from_slice(&more);
        r
    }

    fn all(list: &[Vec<u8>]) -> (Vec<(i32, i32, bool)>, u32) {
        let mut missing = Missing::default();
        let head = [list.len() as u16, 0].map(u16::to_le_bytes).concat();
        let all = exceptions(&[head, list.concat()].concat(), &mut missing);
        (all, missing.values)
    }

    #[test]
    fn exceptions_that_repeat() {
        // Ranges and answers from a plan that Project saved.
        let dates = |r: Vec<u8>| {
            let (days, lost) = all(&[r]);
            assert_eq!(lost, 0);
            assert!(days.iter().all(|d| d.0 == d.1 && !d.2));
            days.iter().map(|d| time::date(d.0)).collect::<Vec<_>>()
        };
        // The first of every third month.
        let days = dates(exception((2030, 1, 1), (2030, 10, 1), 4, [1, 0, 3, 0]));
        assert_eq!(days, [1, 4, 7, 10].map(|m| (2030, m, 1)));
        // The tenth of every second month, from the 20th of the first one on.
        let days = dates(exception((2034, 1, 20), (2034, 7, 10), 4, [10, 0, 2, 0]));
        assert_eq!(days, [3, 5, 7].map(|m| (2034, m, 10)));
        // The last Friday of every second month.
        let days = dates(exception((2028, 1, 1), (2028, 11, 24), 5, [4, 8, 2, 0]));
        let last = [(1, 28), (3, 31), (5, 26), (7, 28), (9, 29), (11, 24)];
        assert_eq!(days, last.map(|(m, d)| (2028, m, d)));
        // The last Monday of May, the first Sunday of January.
        let days = dates(exception((2027, 1, 1), (2031, 5, 26), 3, [4, 4, 4, 0]));
        let may = [(2027, 31), (2028, 29), (2029, 28), (2030, 27), (2031, 26)];
        assert_eq!(days, may.map(|(y, d)| (y, 5, d)));
        let days = dates(exception((2027, 1, 1), (2031, 1, 5), 3, [0, 0, 3, 0]));
        assert_eq!(
            (days.len(), days[0], days[4]),
            (5, (2027, 1, 3), (2031, 1, 5))
        );
        // Monday, Wednesday and Friday of every second week.
        let days = dates(exception((2027, 3, 1), (2027, 4, 30), 6, [0x2A, 0, 2, 0]));
        assert_eq!(
            (days.len(), days[3], days[14]),
            (15, (2027, 3, 15), (2027, 4, 30))
        );
        let days = dates(exception((2027, 2, 1), (2027, 2, 10), 7, [3, 0, 0, 0]));
        assert_eq!(days, [1, 4, 7, 10].map(|d| (2027, 2, d)));
        // The 31st, in months that have it or not.
        let days = dates(exception((2027, 1, 1), (2027, 4, 30), 4, [31, 0, 1, 0]));
        assert_eq!(
            days,
            [(1, 31), (2, 28), (3, 31), (4, 30)].map(|(m, d)| (2027, m, d))
        );
    }

    #[test]
    fn exceptions_that_make_no_sense_or_too_many_days() {
        let long = |how, more| exception((1984, 1, 2), (2163, 6, 4), how, more);
        // There is no such day of the week, day or month.
        let odd = [
            long(3, [0, 0, 2, 0]),
            long(3, [12, 0, 3, 0]),
            long(4, [32, 0, 1, 0]),
            long(5, [5, 3, 1, 0]),
            long(2, [1, 30, 0, 0]),
        ];
        assert_eq!(all(&odd), (vec![], 5));
        let one = exception((2027, 2, 1), (2027, 2, 10), 1, [0; 4]);
        let mut many = vec![one.clone(); 2];
        many.extend(vec![long(6, [0x7F, 0, 1, 0]); 60_000]);
        let (days, lost) = all(&many);
        assert_eq!((days.len(), lost), (2 + 65_533, 59_999));
        // Days that never come.
        assert_eq!(all(&vec![long(6, [0x80, 0, 1, 0]); 60_000]), (vec![], 0));
        // The second one ends too early.
        let mut cut = one.clone();
        cut.truncate(50);
        assert_eq!(all(&[one, cut]).1, 1);
    }
}
