//! 汽车和台架上的测量记录：ASAM MDF 4（`.mf4`）。
//!
//! 文件由一个个带链接的块连成：数据组里有通道组，通道组里有通道，记录按行存，也可以压缩。
//! 每个数值通道是一页，横轴是同一组的主通道（一般是时间）；翻到哪一页才读哪一页。

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use ariadne_lang::{t, tf};
use specular_core::Source;
use specular_decode::specular_spectra::{Axis, Error, Facts, Plot, SpectraFile, Trace};
use specular_decode::{Format, Result, Session};

/// 一共最多这么多个通道。
const CHANNELS: usize = 50_000;
/// 一组数据解开以后最多这么大。
const MOST: usize = 2 << 30;
/// 一条线最多画这么多个点，再多就每一小段只留最低和最高的。
const POINTS: usize = 1 << 20;
/// 一个链表最多走这么远。
const CHAIN: usize = 1 << 20;

pub fn is(b: &[u8]) -> bool {
    (b.starts_with(b"MDF     ") || b.starts_with(b"UnFinMF ")) && b.get(8) == Some(&b'4')
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let own = read(source).ok_or_else(crate::broken)?;
    if own.lines.is_empty() {
        return Err(crate::told(t!("文件不包含可显示的数值通道")));
    }
    specular_decode::spectra_session(Arc::clone(source), Arc::new(own), Format::Spc)
}

/// 一个块：名字、链接和后面的内容。
#[derive(Clone, Copy)]
struct Block<'a> {
    id: [u8; 2],
    links: &'a [[u8; 8]],
    data: &'a [u8],
}

fn block(b: &[u8], at: u64) -> Option<Block<'_>> {
    let at = usize::try_from(at).ok().filter(|&a| a >= 64)?;
    let head = b.get(at..at.checked_add(24)?)?;
    if !head.starts_with(b"##") {
        return None;
    }
    let long = usize::try_from(whole(head, 8)?).ok()?;
    let count = usize::try_from(whole(head, 16)?).ok()?;
    let from = at + 24;
    let mid = from.checked_add(count.checked_mul(8)?)?;
    // 断在半路的，有多少算多少。
    let end = at.checked_add(long)?.min(b.len());
    Some(Block {
        id: [head[2], head[3]],
        links: b.get(from..mid)?.as_chunks::<8>().0,
        data: b.get(mid..end)?,
    })
}

impl Block<'_> {
    fn link(&self, i: usize) -> u64 {
        self.links.get(i).map_or(0, |l| u64::from_le_bytes(*l))
    }
}

fn whole(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn half(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn short(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn real(b: &[u8], at: usize) -> Option<f64> {
    whole(b, at).map(f64::from_bits)
}

/// 一段文字；是 XML 的只要里面的说明。
fn words(b: &[u8], at: u64) -> String {
    let Some(k) = block(b, at) else {
        return String::new();
    };
    let end = k.data.iter().position(|c| *c == 0).unwrap_or(k.data.len());
    let text = String::from_utf8_lossy(&k.data[..end]);
    if k.id == *b"MD" {
        let doc = roxmltree::Document::parse(&text);
        return doc
            .ok()
            .and_then(|d| {
                let n = d.descendants().find(|n| n.has_tag_name("TX"))?;
                Some(n.text()?.trim().to_owned())
            })
            .unwrap_or_default();
    }
    text.trim().to_owned()
}

/// 沿着第一个链接一直走下去。
fn chain(b: &[u8], first: u64) -> impl Iterator<Item = (u64, Block<'_>)> {
    let mut at = first;
    let mut seen = HashSet::new();
    std::iter::from_fn(move || {
        if at == 0 || seen.len() >= CHAIN || !seen.insert(at) {
            return None;
        }
        let k = block(b, at)?;
        let own = at;
        at = k.link(0);
        Some((own, k))
    })
}

/// 数值怎样存在一行里。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    kind: Kind,
    byte: usize,
    bit: u32,
    bits: u32,
    /// 这一位是 1 的行没有值。
    void: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Whole {
        signed: bool,
        big: bool,
    },
    Real {
        big: bool,
    },
    /// 就是行号。
    Row,
}

/// 存的数换成真正的量。
#[derive(Clone, Debug, PartialEq)]
enum Change {
    None,
    Linear(f64, f64),
    Ratio([f64; 6]),
    /// 一对对的数；`true` 是中间的也按比例算。
    Table(Vec<(f64, f64)>, bool),
    /// 从、到、换成；最后是都不在里面时的值。
    Ranges(Vec<(f64, f64, f64)>, f64),
}

impl Change {
    fn read(b: &[u8], at: u64) -> (Change, bool) {
        let Some(k) = block(b, at) else {
            return (Change::None, at == 0);
        };
        let d = k.data;
        let n = usize::from(short(d, 6).unwrap_or(0));
        let v: Vec<f64> = (0..n).map_while(|i| real(d, 24 + i * 8)).collect();
        let own = match (d.first(), v.as_slice()) {
            (Some(0), _) => Change::None,
            (Some(1), [a, k, ..]) => Change::Linear(*a, *k),
            (Some(2), [a, b, c, d, e, f, ..]) => Change::Ratio([*a, *b, *c, *d, *e, *f]),
            (Some(4 | 5), v) if v.len() > 1 => {
                let pairs = v.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect();
                Change::Table(pairs, d[0] == 4)
            }
            (Some(6), v) if v.len() > 3 => {
                let all = v.as_chunks::<3>().0.iter().map(|p| (p[0], p[1], p[2]));
                Change::Ranges(all.collect(), v[v.len() - 1])
            }
            // 换成文字的，数还是原来的数。
            (Some(7 | 8), _) => Change::None,
            _ => return (Change::None, false),
        };
        (own, true)
    }

    fn of(&self, x: f64) -> f64 {
        match self {
            Change::None => x,
            Change::Linear(a, k) => a + k * x,
            Change::Ratio([a, b, c, d, e, f]) => (a * x * x + b * x + c) / (d * x * x + e * x + f),
            Change::Table(all, between) => {
                let i = all.partition_point(|p| p.0 < x);
                match (i.checked_sub(1).map(|i| all[i]), all.get(i)) {
                    (Some(a), Some(b)) if *between => a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0),
                    // 取近的那个，一样近取小的。
                    (Some(a), Some(b)) => {
                        if b.0 - x < x - a.0 {
                            b.1
                        } else {
                            a.1
                        }
                    }
                    (Some(a), None) => a.1,
                    (None, Some(b)) => b.1,
                    (None, None) => x,
                }
            }
            Change::Ranges(all, other) => all
                .iter()
                .find(|r| x >= r.0 && x <= r.1)
                .map_or(*other, |r| r.2),
        }
    }
}

/// 一组通道的行在哪里。
#[derive(Clone, Debug)]
struct Rows {
    /// 数据块从哪里开始。
    data: u64,
    /// 几种行混在一起时，行首的编号占几个字节、这一组是几号。
    mark: usize,
    id: u64,
    /// 别的编号的行有多长；没有长度的是变长的。
    others: Vec<(u64, Option<usize>)>,
    long: usize,
    /// 每行前面这么多字节是值，后面是“没有值”的标记。
    values: usize,
    count: u64,
}

/// 一个能画出来的通道。
struct Line {
    rows: Arc<Rows>,
    name: String,
    unit: String,
    cell: Cell,
    change: Change,
    /// 横轴：名字、单位、怎么存。
    base: Option<Arc<(String, String, Cell, Change)>>,
}

struct Record {
    source: Arc<Source>,
    lines: Vec<Line>,
    facts: Facts,
    /// 刚解开的一组，翻到同一组的下一个通道时不用再解。
    last: Mutex<Option<Undone>>,
}

/// 哪一组数据里的哪一种行，和解开的内容。
type Undone = (u64, u64, Arc<Vec<u8>>);

fn cell(k: &Block) -> Option<Cell> {
    let d = k.data;
    let kind = match (d.first()?, d.get(2)?) {
        (3 | 6, _) => Kind::Row,
        (1, _) => return None,
        (_, 0) => Kind::Whole {
            signed: false,
            big: false,
        },
        (_, 1) => Kind::Whole {
            signed: false,
            big: true,
        },
        (_, 2) => Kind::Whole {
            signed: true,
            big: false,
        },
        (_, 3) => Kind::Whole {
            signed: true,
            big: true,
        },
        (_, 4) => Kind::Real { big: false },
        (_, 5) => Kind::Real { big: true },
        _ => return None,
    };
    let own = Cell {
        kind,
        bit: u32::from(*d.get(3)?),
        byte: half(d, 4)? as usize,
        bits: half(d, 8)?,
        void: (half(d, 12)? & 2 != 0).then(|| half(d, 16)).flatten(),
    };
    let fits = match kind {
        Kind::Row => true,
        Kind::Whole { .. } => (1..=64).contains(&own.bits) && own.bit < 8,
        Kind::Real { .. } => matches!(own.bits, 16 | 32 | 64),
    };
    fits.then_some(own)
}

impl Cell {
    fn end(&self) -> usize {
        match self.kind {
            Kind::Row => 0,
            _ => self.byte + ((self.bit + self.bits).div_ceil(8)) as usize,
        }
    }

    fn get(&self, row: &[u8], n: usize, values: usize) -> f64 {
        if let Some(v) = self.void {
            let at = values + (v / 8) as usize;
            if row.get(at).is_some_and(|b| b >> (v % 8) & 1 == 1) {
                return f64::NAN;
            }
        }
        let big = match self.kind {
            Kind::Row => return n as f64,
            Kind::Whole { big, .. } | Kind::Real { big } => big,
        };
        let Some(b) = row.get(self.byte..self.end()) else {
            return f64::NAN;
        };
        let mut all = [0u8; 16];
        all[..b.len()].copy_from_slice(b);
        if big {
            all[..b.len()].reverse();
        }
        let v = u128::from_le_bytes(all) >> self.bit;
        let v = if self.bits == 64 {
            v as u64
        } else {
            v as u64 & ((1 << self.bits) - 1)
        };
        match self.kind {
            Kind::Whole { signed: true, .. } => {
                let up = 64 - self.bits;
                ((v << up) as i64 >> up) as f64
            }
            Kind::Whole { .. } | Kind::Row => v as f64,
            Kind::Real { .. } => match self.bits {
                16 => half_real(v as u16),
                32 => f64::from(f32::from_bits(v as u32)),
                _ => f64::from_bits(v),
            },
        }
    }
}

fn half_real(v: u16) -> f64 {
    let (e, m) = (i32::from(v >> 10 & 31), f64::from(v & 1023));
    let own = match e {
        0 => m * 2f64.powi(-24),
        31 if m == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (1.0 + m / 1024.0) * 2f64.powi(e - 15),
    };
    if v >> 15 == 1 { -own } else { own }
}

fn read(source: &Arc<Source>) -> Option<Record> {
    let b = source.bytes();
    let head = block(b, 64).filter(|h| h.id == *b"HD")?;
    let version = String::from_utf8_lossy(&b[8..16]);
    let mut facts = Facts {
        format: "ASAM MDF".into(),
        version: version.trim_end_matches(['\0', ' ']).to_owned(),
        title: Some(words(b, head.link(5))).filter(|t| !t.is_empty()),
        ..Facts::default()
    };
    if let Some(ns) = whole(head.data, 0).filter(|v| *v > 0) {
        let zone = |at| short(head.data, at).map_or(0, |v| i64::from(v as i16));
        // 标明了是当地时间的，不用再加时差。
        let shift = if head.data.get(12).is_some_and(|f| f & 1 == 0 && f & 2 != 0) {
            (zone(8) + zone(10)) * 60
        } else {
            0
        };
        facts.date = Some(date((ns / 1_000_000_000) as i64 + shift));
    }
    let mut lines = Vec::new();
    let (mut words_only, mut odd) = (0usize, 0usize);
    for (_, dg) in chain(b, head.link(0)) {
        let mark = usize::from(*dg.data.first().unwrap_or(&0));
        let groups: Vec<Block> = chain(b, dg.link(1)).map(|g| g.1).collect();
        let long = |g: &Block| {
            let (v, i) = (half(g.data, 24)? as usize, half(g.data, 28)? as usize);
            // 变长的一组：行首另写着长度。
            (short(g.data, 16)? & 1 == 0).then_some((v, i))
        };
        let others: Vec<(u64, Option<usize>)> = groups
            .iter()
            .map(|g| (whole(g.data, 0).unwrap_or(0), long(g).map(|(v, i)| v + i)))
            .collect();
        for g in &groups {
            let Some((values, void)) = long(g) else {
                continue;
            };
            let rows = Arc::new(Rows {
                data: dg.link(2),
                mark: if groups.len() > 1 || mark > 0 {
                    mark
                } else {
                    0
                },
                id: whole(g.data, 0).unwrap_or(0),
                others: others.clone(),
                long: values + void,
                values,
                count: whole(g.data, 8).unwrap_or(0),
            });
            let all: Vec<Block> = chain(b, g.link(1)).map(|c| c.1).collect();
            let unit = |c: &Block| {
                let own = words(b, c.link(6));
                if own.is_empty() {
                    block(b, c.link(4)).map_or(own, |k| words(b, k.link(1)))
                } else {
                    own
                }
            };
            let base = all
                .iter()
                .find(|c| matches!(c.data.first(), Some(2 | 3)))
                .and_then(|c| {
                    let own = Change::read(b, c.link(4)).0;
                    Some(Arc::new((words(b, c.link(2)), unit(c), cell(c)?, own)))
                });
            let group = words(b, g.link(2));
            for c in &all {
                if lines.len() >= CHANNELS {
                    break;
                }
                if matches!(c.data.first(), Some(2 | 3)) || rows.count == 0 {
                    continue;
                }
                let Some(cell) = cell(c) else {
                    words_only += 1;
                    continue;
                };
                let (change, known) = Change::read(b, c.link(4));
                odd += usize::from(!known);
                let own = words(b, c.link(2));
                lines.push(Line {
                    rows: Arc::clone(&rows),
                    name: if group.is_empty() || group == own {
                        own
                    } else {
                        format!("{group} · {own}")
                    },
                    unit: unit(c),
                    cell,
                    change,
                    base: base.clone(),
                });
            }
        }
    }
    let mut say = |s: String| facts.warnings.push(crate::partial::own(&s));
    if words_only > 0 {
        say(tf!("{n} 个文字或二进制通道未显示", n = words_only));
    }
    if odd > 0 {
        say(tf!("{n} 个通道的换算方式不受支持，显示原始值", n = odd));
    }
    facts.spectra = lines.len() as u64;
    facts.points = lines.first().map_or(0, |l| l.rows.count);
    Some(Record {
        source: Arc::clone(source),
        lines,
        facts,
        last: Mutex::default(),
    })
}

fn date(s: i64) -> String {
    let (y, m, d) = crate::office::civil(s.div_euclid(86400));
    let t = s.rem_euclid(86400);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
}

/// 一组的数据块接起来。
fn gather(b: &[u8], at: u64, out: &mut Vec<u8>, depth: usize) -> Option<()> {
    if at == 0 {
        return Some(());
    }
    let k = block(b, at)?;
    match &k.id {
        b"DT" | b"DV" => {
            if out.len() + k.data.len() > MOST {
                return None;
            }
            out.extend(k.data);
        }
        b"DZ" => out.extend(&*unpack(&k, MOST - out.len())?),
        b"HL" if depth < 4 => gather(b, k.link(0), out, depth + 1)?,
        b"DL" if depth < 4 => {
            for (_, l) in chain(b, at) {
                for i in 1..l.links.len() {
                    // 后面的断了，前面的照样能看。
                    if gather(b, l.link(i), out, 8).is_none() {
                        return (!out.is_empty()).then_some(());
                    }
                }
            }
        }
        _ => return None,
    }
    Some(())
}

fn unpack<'a>(k: &Block<'a>, most: usize) -> Option<Cow<'a, [u8]>> {
    let d = k.data;
    let long = usize::try_from(whole(d, 8)?).ok().filter(|n| *n <= most)?;
    let own = specular_gis::codec::inflate(d.get(24..)?, long).ok()?;
    let wide = half(d, 4)? as usize;
    if *d.get(2)? == 0 || wide < 2 {
        return Some(own.into());
    }
    // 一列一列存的，换回一行一行；凑不满一行的尾巴原样在最后。
    let rows = own.len() / wide;
    let mut out = vec![0; own.len()];
    for (c, column) in own[..rows * wide].chunks_exact(rows.max(1)).enumerate() {
        for (r, v) in column.iter().enumerate() {
            out[r * wide + c] = *v;
        }
    }
    out[rows * wide..].copy_from_slice(&own[rows * wide..]);
    Some(out.into())
}

impl Record {
    /// 这一组的行，去掉编号，一行挨着一行。
    fn rows(&self, own: &Rows) -> Option<Arc<Vec<u8>>> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((d, i, v)) = &*last
            && (*d, *i) == (own.data, own.id)
        {
            return Some(Arc::clone(v));
        }
        *last = None;
        let mut all = Vec::new();
        gather(self.source.bytes(), own.data, &mut all, 0)?;
        if own.mark > 0 {
            all = own.sorted(&all);
        }
        let all = Arc::new(all);
        *last = Some((own.data, own.id, Arc::clone(&all)));
        Some(all)
    }
}

impl Rows {
    /// 从混在一起的行里挑出这一组的。
    fn sorted(&self, all: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut rest = all;
        while rest.len() > self.mark {
            let (id, tail) = rest.split_at(self.mark);
            let mut n = [0; 8];
            let k = id.len().min(8);
            n[..k].copy_from_slice(&id[..k]);
            let id = u64::from_le_bytes(n);
            let Some((_, long)) = self.others.iter().find(|o| o.0 == id) else {
                break;
            };
            let (from, long) = match long {
                Some(n) => (0, *n),
                None => match half(tail, 0) {
                    Some(n) => (4, n as usize),
                    None => break,
                },
            };
            let Some(row) = tail.get(from..).and_then(|t| t.get(..long)) else {
                break;
            };
            if id == self.id {
                out.extend(row);
            }
            rest = &tail[from + long..];
        }
        out
    }
}

/// 点太多时每一小段只留最低和最高的。
fn thin(x: Vec<f64>, y: Vec<f64>, most: usize) -> (Vec<f64>, Vec<f64>) {
    if y.len() <= most {
        return (x, y);
    }
    let step = y.len().div_ceil(most / 2);
    let mut keep = Vec::with_capacity(most);
    for from in (0..y.len()).step_by(step) {
        let to = (from + step).min(y.len());
        let pick = |low: bool| {
            (from..to).reduce(|a, b| {
                let better = if low { y[b] < y[a] } else { y[b] > y[a] };
                if better || y[a].is_nan() { b } else { a }
            })
        };
        if let Some((a, b)) = pick(true).zip(pick(false)) {
            keep.push(a.min(b));
            if a != b {
                keep.push(a.max(b));
            }
        }
    }
    (
        keep.iter().map(|&i| x[i]).collect(),
        keep.iter().map(|&i| y[i]).collect(),
    )
}

impl SpectraFile for Record {
    fn facts(&self) -> &Facts {
        &self.facts
    }

    fn page_count(&self) -> usize {
        self.lines.len()
    }

    fn page_name(&self, page: usize) -> String {
        self.lines
            .get(page)
            .map_or_else(String::new, |l| l.name.clone())
    }

    fn page(&self, page: usize) -> std::result::Result<Plot, Error> {
        let bad = || Error::Malformed(format!("channel {page}"));
        let l = self.lines.get(page).ok_or_else(bad)?;
        let all = self.rows(&l.rows).ok_or_else(bad)?;
        let long = l.rows.long;
        let count = usize::try_from(l.rows.count).unwrap_or(usize::MAX);
        let count = match long {
            0 => count.min(POINTS),
            n => count.min(all.len() / n),
        };
        let column = |c: &Cell, k: &Change| -> Vec<f64> {
            (0..count)
                .map(|i| {
                    let row = &all[i * long..(i + 1) * long];
                    k.of(c.get(row, i, l.rows.values))
                })
                .collect()
        };
        let y = column(&l.cell, &l.change);
        let (x, axis) = match l.base.as_deref() {
            Some((name, unit, cell, change)) => (
                column(cell, change),
                Axis::new(name.clone(), unit.clone(), false),
            ),
            None => (
                (0..count).map(|i| i as f64).collect(),
                Axis::new("Sample", "", false),
            ),
        };
        let (x, y) = thin(x, y, POINTS);
        Ok(Plot {
            title: l.name.clone(),
            x: axis,
            y: Axis::new(l.name.clone(), l.unit.clone(), false),
            traces: vec![Trace {
                name: String::new(),
                x,
                y,
                sticks: false,
            }],
            ..Plot::default()
        })
    }
}

#[cfg(test)]
mod tests;
