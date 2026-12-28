//! The tables of Project 2000 and later: where records lie, and where fields lie in them.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;

use specular_cfb::Cfb;

use crate::{Duration, Time, Unit, Version};

pub fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub fn i16_at(b: &[u8], at: usize) -> Option<i16> {
    u16_at(b, at).map(u16::cast_signed)
}

pub fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    u32_at(b, at).map(u32::cast_signed)
}

/// A number that can be counted with.
pub fn f64_at(b: &[u8], at: usize) -> Option<f64> {
    let v = f64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?);
    v.is_finite().then_some(v)
}

/// Text up to its zero.
pub fn utf16(b: &[u8]) -> String {
    let (pairs, _) = b.as_chunks::<2>();
    let units = pairs.iter().map(|p| u16::from_le_bytes(*p));
    let units: Vec<u16> = units.take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units)
}

/// A stream; empty when there is none. One that is there but can't be read counts as lost.
pub fn stream<'a>(file: &Cfb<'a>, path: &str, lost: &Cell<u32>) -> Cow<'a, [u8]> {
    file.read(path).unwrap_or_else(|e| {
        let there = e != specular_cfb::Error::NotFound;
        lost.set(lost.get() + u32::from(there));
        Cow::default()
    })
}

/// How many bytes may still be copied. In a sound file every text belongs to one thing, so that
/// they take about as much as the file; damaged ones can all lead to the same long text.
pub struct Room(Cell<usize>);

impl Room {
    pub fn new(data: usize) -> Room {
        Room(Cell::new(data.saturating_mul(8).saturating_add(16 << 20)))
    }

    /// Whether there was room for `bytes` more.
    pub fn take(&self, bytes: usize) -> bool {
        let left = self.0.get().checked_sub(bytes);
        self.0.set(left.unwrap_or(0));
        left.is_some()
    }
}

const MAGIC: u32 = 0xFADF_ADBA;

/// Where the records of a fixed size begin.
pub struct Rows<'a> {
    pub rows: Vec<&'a [u8]>,
    data: &'a [u8],
}

impl<'a> Rows<'a> {
    pub fn new(meta: &'a [u8], data: &'a [u8], width: usize) -> Option<Rows<'a>> {
        (u32_at(meta, 0)? == MAGIC && meta.len() >= 16).then(|| Rows {
            rows: meta[16..].chunks_exact(width).collect(),
            data,
        })
    }

    /// The width differs between versions: the one that comes nearest to `count` rows.
    pub fn like(
        meta: &'a [u8],
        data: &'a [u8],
        widths: std::ops::RangeInclusive<usize>,
        count: usize,
    ) -> Option<Rows<'a>> {
        let long = meta.len().checked_sub(16)?;
        let exact = |w: &usize| long.checked_rem(*w) == Some(0) && long / w == count;
        let near = |w: &usize| (long / w).abs_diff(count);
        let width = widths
            .clone()
            .find(exact)
            .or_else(|| widths.min_by_key(near))?;
        Rows::new(meta, data, width)
    }

    fn start(&self, i: usize) -> Option<usize> {
        Some(u32_at(self.rows.get(i)?, 4)? as usize)
    }

    /// A record of at most `most` bytes.
    pub fn record(&self, i: usize, most: usize) -> Option<&'a [u8]> {
        let start = self.start(i)?;
        let next = self.start(i + 1).unwrap_or(self.data.len());
        let long = if next > start { next - start } else { most };
        let end = start.saturating_add(long.min(most)).min(self.data.len());
        self.data.get(start..end)
    }
}

/// Values of any length: the thing they belong to, and which field.
#[derive(Default)]
pub struct Values<'a> {
    at: HashMap<(i32, u16), usize>,
    data: &'a [u8],
}

impl<'a> Values<'a> {
    pub fn new(meta: &[u8], data: &'a [u8], version: Version) -> Option<Values<'a>> {
        let magic = u32_at(meta, 0)?;
        if magic != 0 && magic != MAGIC {
            return None;
        }
        let count = u32_at(meta, 8)? as usize;
        let list = meta.get(24..)?;
        let mut at = HashMap::new();
        if version == Version::V9 {
            for e in list.chunks_exact(8).take(count) {
                let owner = u32_at(e, 0)?;
                let key = ((owner & 0x00FF_FFFF).cast_signed(), (owner >> 24) as u16);
                at.insert(key, u32_at(e, 4)? as usize);
            }
        } else {
            for e in list.chunks_exact(12).take(count) {
                at.insert((i32_at(e, 0)?, u16_at(e, 8)?), u32_at(e, 4)? as usize);
            }
        }
        Some(Values { at, data })
    }

    /// `Err`: there is one, but it lies outside of the file.
    pub fn get(&self, owner: i32, key: u16) -> Result<Option<&'a [u8]>, ()> {
        let Some(&at) = self.at.get(&(owner, key)) else {
            return Ok(None);
        };
        let read = || {
            let long = u32_at(self.data, at)? as usize;
            self.data.get(at + 4..(at + 4).checked_add(long)?)
        };
        read().map(Some).ok_or(())
    }

    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    pub fn owners(&self) -> std::collections::HashSet<i32> {
        self.at.keys().map(|k| k.0).collect()
    }
}

/// The properties of the plan.
pub struct Props<'a>(HashMap<u32, &'a [u8]>);

impl<'a> Props<'a> {
    pub fn new(b: &'a [u8]) -> Props<'a> {
        let mut all = HashMap::new();
        let mut at = 16;
        while let (Some(long), Some(key)) = (u32_at(b, at), u32_at(b, at + 4)) {
            let long = long as usize;
            let Some(value) = (at + 12).checked_add(long).and_then(|e| b.get(at + 12..e)) else {
                break;
            };
            if long == 0 {
                break;
            }
            all.insert(key, value);
            at += 12 + long + (long & 1);
        }
        Props(all)
    }

    pub fn get(&self, key: u32) -> Option<&'a [u8]> {
        self.0.get(&key).copied()
    }

    pub fn short(&self, key: u32) -> Option<i16> {
        i16_at(self.get(key)?, 0)
    }

    pub fn text(&self, key: u32) -> String {
        self.get(key).map(utf16).unwrap_or_default()
    }

    pub fn time(&self, key: u32) -> Option<Time> {
        Time::read(self.get(key)?)
    }
}

/// Where a field is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In the first or the second record of a fixed size.
    First(usize),
    Second(usize),
    Value(u16),
}

/// The places of the fields of one kind of thing, by the lower half of their number.
pub struct Map {
    at: HashMap<u16, Place>,
    /// How long the first record has to be to hold all its fields.
    pub long: usize,
}

impl Map {
    /// `usual` is taken when the file has no map.
    pub fn new(map: Option<&[u8]>, class: u16, version: Version, usual: &[(u16, Place)]) -> Map {
        let mut at = HashMap::new();
        let mut long = 0;
        let mut second = false;
        let mut last = 0;
        for d in map.unwrap_or_default().chunks_exact(28) {
            let half = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
            let (offset, id, kind) = (half(4), half(12), half(20));
            // Switches are kept as bits elsewhere.
            if half(14) != class || matches!(kind, 0x0b | 0x64) {
                continue;
            }
            let place = if offset == u16::MAX {
                Place::Value(if version >= Version::V14 {
                    id
                } else {
                    d[6].into()
                })
            } else {
                let offset = usize::from(offset);
                // The fields of the first record come in order, then those of the second.
                second |= offset < last;
                last = offset;
                if second {
                    Place::Second(offset)
                } else {
                    long = long.max(offset + usize::from(half(22)));
                    Place::First(offset)
                }
            };
            at.entry(id).or_insert(place);
        }
        if at.is_empty() {
            at.extend(usual.iter().copied());
            // The longest fields there take eight bytes.
            let ends = usual.iter().filter_map(|(_, place)| match place {
                Place::First(offset) => Some(offset + 8),
                _ => None,
            });
            long = ends.max().unwrap_or(0);
        }
        Map { at, long }
    }
}

/// One thing with all its fields.
pub struct Fields<'a> {
    pub map: &'a Map,
    pub first: &'a [u8],
    pub second: &'a [u8],
    pub values: &'a Values<'a>,
    pub owner: i32,
    /// How many values lie outside of the file, or found no room.
    pub lost: Cell<u32>,
    pub room: &'a Room,
}

impl<'a> Fields<'a> {
    pub fn raw(&self, id: u16) -> Option<&'a [u8]> {
        match *self.map.at.get(&id)? {
            Place::First(at) => self.first.get(at..),
            Place::Second(at) => self.second.get(at..),
            Place::Value(key) => self.values.get(self.owner, key).unwrap_or_else(|()| {
                self.lost.set(self.lost.get() + 1);
                None
            }),
        }
    }

    pub fn int(&self, id: u16) -> Option<i32> {
        i32_at(self.raw(id)?, 0)
    }

    pub fn short(&self, id: u16) -> Option<i16> {
        i16_at(self.raw(id)?, 0)
    }

    pub fn number(&self, id: u16) -> Option<f64> {
        f64_at(self.raw(id)?, 0)
    }

    /// Whether `bytes` more may be kept.
    pub fn keep(&self, bytes: usize) -> bool {
        let fits = self.room.take(bytes);
        self.lost.set(self.lost.get() + u32::from(!fits));
        fits
    }

    /// What is copied as it is.
    pub fn bytes(&self, id: u16) -> &'a [u8] {
        let all = self.raw(id).unwrap_or_default();
        if self.keep(all.len()) { all } else { &[] }
    }

    pub fn text(&self, id: u16) -> String {
        utf16(self.bytes(id))
    }

    pub fn time(&self, id: u16) -> Option<Time> {
        Time::read(self.raw(id)?)
    }
}

/// How many tenths of a minute the units have.
#[derive(Clone, Copy, Debug)]
pub struct Lengths {
    pub day: f64,
    pub week: f64,
    pub month: f64,
    /// What a duration is written in when nothing is said.
    pub usual: i16,
}

impl Default for Lengths {
    fn default() -> Lengths {
        Lengths {
            day: 4800.0,
            week: 24_000.0,
            month: 96_000.0,
            usual: 7,
        }
    }
}

impl Lengths {
    pub fn new(p: &Props<'_>) -> Lengths {
        let usual = Lengths::default();
        let minutes = |key, or| {
            let n = p.get(key).and_then(|b| i32_at(b, 0));
            n.filter(|&n| n > 0).map_or(or, |n| f64::from(n) * 10.0)
        };
        let day = minutes(37_748_765, usual.day);
        let days = p.short(37_753_743).filter(|&n| n > 0).unwrap_or(20);
        Lengths {
            day,
            week: minutes(37_748_766, usual.week),
            month: day * f64::from(days),
            usual: p.short(37_748_757).unwrap_or(7),
        }
    }

    /// What a rate per hour is in another unit. Rates are stored per hour, whatever unit they
    /// are shown in.
    pub fn rate(&self, hourly: f64, unit: Option<Unit>) -> f64 {
        let tenths = match unit {
            Some(Unit::Minutes) => 10.0,
            Some(Unit::Days) => self.day,
            Some(Unit::Weeks) => self.week,
            Some(Unit::Months) => self.month,
            Some(Unit::Years) => self.week * 52.0,
            Some(Unit::Hours | Unit::Percent) | None => 600.0,
        };
        hourly * tenths / 600.0
    }

    /// `raw` in tenths of a minute, `code` its unit; -1 is no duration.
    pub fn duration(&self, raw: i32, code: i16) -> Duration {
        let mut low = code & 0x1f;
        if low == 21 || !(3..=20).contains(&low) {
            low = self.usual & 0x1f;
        }
        let elapsed = matches!(low, 4 | 6 | 8 | 10 | 12 | 20);
        let (unit, size) = match low {
            3 => (Unit::Minutes, 10.0),
            4 => (Unit::Minutes, 10.0),
            5 | 6 => (Unit::Hours, 600.0),
            9 => (Unit::Weeks, self.week),
            10 => (Unit::Weeks, 7.0 * 14_400.0),
            11 => (Unit::Months, self.month),
            12 => (Unit::Months, 30.0 * 14_400.0),
            19 | 20 => (Unit::Percent, 1.0),
            8 => (Unit::Days, 14_400.0),
            _ => (Unit::Days, self.day),
        };
        Duration {
            value: f64::from(raw) / size,
            unit,
            elapsed,
            estimated: code & 0x20 != 0,
        }
    }
}
