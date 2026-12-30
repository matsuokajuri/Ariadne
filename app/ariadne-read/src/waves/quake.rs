//! 地震台的记录：MiniSEED 第二、三版和整卷的 SEED，一小块一小块地存，每块写着哪个台站的哪个通道、
//! 从什么时候起；SAC 一个文件一条线。每个通道一行，第一页是从头到尾的样子，断开的地方空着。

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use ariadne_lang::{grouped, t, tf};
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::strip::{Event, Lead, Record, Run, Signals, clock, date, moment, tidy};
use crate::facts::{self, Facts};
use crate::remarks;

/// 一页大约放这么多个数。
const ACROSS: f64 = 5000.0;

pub fn is(b: &[u8]) -> bool {
    third(b).is_some() || volume(b) || second(b).is_some() || sac(b).is_some_and(|s| !s.torn)
}

/// 整卷的 SEED：前面是台站的说明，后面才是数据。
fn volume(b: &[u8]) -> bool {
    b.len() > 48 && &b[..11] == b"000001V 010" || b.starts_with(b"000001V*010")
}

/// 数的写法一样，字节的先后不同。
#[derive(Clone, Copy)]
struct Words<'a> {
    b: &'a [u8],
    big: bool,
}

impl Words<'_> {
    fn u16(self, at: usize) -> Option<u16> {
        let b = *self.b.get(at..)?.first_chunk()?;
        Some(match self.big {
            true => u16::from_be_bytes(b),
            false => u16::from_le_bytes(b),
        })
    }

    fn i16(self, at: usize) -> Option<i16> {
        self.u16(at).map(u16::cast_signed)
    }

    fn u32(self, at: usize) -> Option<u32> {
        let b = *self.b.get(at..)?.first_chunk()?;
        Some(match self.big {
            true => u32::from_be_bytes(b),
            false => u32::from_le_bytes(b),
        })
    }

    fn i32(self, at: usize) -> Option<i32> {
        self.u32(at).map(u32::cast_signed)
    }

    fn f32(self, at: usize) -> Option<f64> {
        self.u32(at).map(|v| f64::from(f32::from_bits(v)))
    }

    fn f64(self, at: usize) -> Option<f64> {
        let b = *self.b.get(at..)?.first_chunk()?;
        Some(match self.big {
            true => f64::from_be_bytes(b),
            false => f64::from_le_bytes(b),
        })
    }
}

/// 一小块。
#[derive(Clone, Debug)]
struct Block {
    name: String,
    /// 1970 年起的秒数。
    at: f64,
    rate: f64,
    count: usize,
    /// 数据怎么存的、在哪几个字节、是不是高位在前。
    kind: u8,
    data: Range<usize>,
    big: bool,
    /// 这一块一共多长；没有写的是零。
    size: usize,
}

fn letters(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    s.trim_matches(['\0', ' ']).to_owned()
}

fn day(year: u16, day: u16, h: u8, m: u8, s: u8) -> Option<f64> {
    let good = (1900..2200).contains(&year) && (1..367).contains(&day);
    if !good || h > 23 || m > 59 || s > 60 {
        return None;
    }
    let first = moment((i64::from(year), 1, 1), [h, m, s].map(u32::from));
    Some(first + f64::from(day - 1) * 86_400.0)
}

/// 第二版的一块。
fn second(b: &[u8]) -> Option<Block> {
    let h: &[u8; 48] = b.first_chunk()?;
    let known = h[..6].iter().all(|c| matches!(c, b'0'..=b'9' | b' ' | 0))
        && matches!(h[6], b'D' | b'R' | b'Q' | b'M')
        && matches!(h[7], b' ' | 0);
    if !known {
        return None;
    }
    let when = |w: Words<'_>| day(w.u16(20)?, w.u16(22)?, h[24], h[25], h[26]);
    let mut w = Words { b, big: true };
    let at = when(w).or_else(|| {
        w.big = false;
        when(w)
    })?;
    let (factor, more) = (f64::from(w.i16(32)?), f64::from(w.i16(34)?));
    let mut rate = match (factor > 0.0, more > 0.0) {
        _ if factor == 0.0 || more == 0.0 => 0.0,
        (true, true) => factor * more,
        (true, false) => -factor / more,
        (false, true) => -more / factor,
        (false, false) => 1.0 / (factor * more),
    };
    let mut at = at + f64::from(w.u16(28)?) * 1e-4;
    // 还没有改过钟差的，加上它。
    if h[36] & 2 == 0 {
        at += f64::from(w.i32(40)?) * 1e-4;
    }
    let (mut kind, mut big, mut size) = (10, w.big, 0);
    let mut next = usize::from(w.u16(46)?);
    for _ in 0..h[39] {
        if next < 48 {
            break;
        }
        match w.u16(next)? {
            100 => rate = w.f32(next + 4)?,
            1000 => {
                kind = *b.get(next + 4)?;
                big = *b.get(next + 5)? == 1;
                size = 1 << (*b.get(next + 6)?).min(30);
            }
            1001 => at += f64::from((*b.get(next + 5)?).cast_signed()) * 1e-6,
            _ => {}
        }
        next = match usize::from(w.u16(next + 2)?) {
            n if n > next => n,
            _ => break,
        };
    }
    let name = [&h[18..20], &h[8..13], &h[13..15], &h[15..18]].map(letters);
    let data = usize::from(w.u16(44)?);
    Some(Block {
        name: name.join("."),
        at,
        rate,
        count: usize::from(w.u16(30)?),
        kind,
        data: data..size,
        big,
        size,
    })
}

/// 第三版的一块。
fn third(b: &[u8]) -> Option<Block> {
    if !b.starts_with(b"MS\x03") {
        return None;
    }
    let w = Words { b, big: false };
    let at = day(w.u16(8)?, w.u16(10)?, *b.get(12)?, *b.get(13)?, *b.get(14)?)?;
    let rate = w.f64(16)?;
    let name = letters(b.get(40..40 + usize::from(*b.get(33)?))?);
    let from = 40 + usize::from(*b.get(33)?) + usize::from(w.u16(34)?);
    let size = from.checked_add(w.u32(36)? as usize)?;
    // `FDSN:网_台_位置_频带_仪器_方向`
    let name = match name.strip_prefix("FDSN:") {
        Some(own) => {
            let p: Vec<&str> = own.split('_').collect();
            match p[..] {
                [net, station, place, a, b, c] => format!("{net}.{station}.{place}.{a}{b}{c}"),
                _ => own.to_owned(),
            }
        }
        None => name,
    };
    let kind = *b.get(15)?;
    Some(Block {
        name,
        at: at + f64::from(w.u32(4)?) * 1e-9,
        rate: if rate < 0.0 { -1.0 / rate } else { rate },
        count: w.u32(24)? as usize,
        kind,
        data: from..size,
        big: matches!(kind, 10 | 11),
        size,
    })
}

/// 能解的几种存法。
fn known(kind: u8) -> bool {
    matches!(kind, 1..=5 | 10..=14 | 16 | 30 | 32)
}

/// Steim 压缩：64 字节一帧，开头的一个数说后面十五个里各装了几个差。
fn steim(w: Words<'_>, two: bool, count: usize) -> Vec<f64> {
    // 四个字节最多装七个差。
    let mut all: Vec<i32> = Vec::with_capacity(count.min(w.b.len() * 2));
    let mut first = 0;
    let mut put = |v: u32, bits: u32, n: u32| {
        for i in (0..n).rev() {
            let own = v >> (i * bits) << (32 - bits);
            all.push(own.cast_signed() >> (32 - bits));
        }
        all.len() >= count
    };
    'whole: for frame in 0..w.b.len() / 64 {
        let at = |i: usize| w.u32(frame * 64 + i * 4).unwrap_or_default();
        let marks = at(0);
        for i in 1..16 {
            if frame == 0 && i < 3 {
                if i == 1 {
                    first = at(1).cast_signed();
                }
                continue;
            }
            let v = at(i);
            let full = match (marks >> (30 - 2 * i) & 3, two) {
                (0, _) => false,
                (1, _) => put(v, 8, 4),
                (2, false) => put(v, 16, 2),
                (_, false) => put(v, 32, 1),
                (2, true) => match v >> 30 {
                    1 => put(v, 30, 1),
                    2 => put(v, 15, 2),
                    3 => put(v, 10, 3),
                    _ => false,
                },
                (_, true) => match v >> 30 {
                    0 => put(v, 6, 5),
                    1 => put(v, 5, 6),
                    2 => put(v, 4, 7),
                    _ => false,
                },
            };
            if full {
                break 'whole;
            }
        }
    }
    all.truncate(count);
    // 第一个差是和上一块比的，不用。
    let mut now = first;
    let all = all.into_iter().enumerate().map(|(i, d)| {
        if i > 0 {
            now = now.wrapping_add(d);
        }
        f64::from(now)
    });
    all.collect()
}

/// 一块里的数。
fn values(b: &[u8], own: &Block) -> Vec<f64> {
    let b = b.get(own.data.clone()).unwrap_or_default();
    let (w, n) = (Words { b, big: own.big }, own.count);
    let each = |f: &dyn Fn(usize) -> Option<f64>| (0..n).map_while(f).collect();
    match own.kind {
        1 | 32 => each(&|i| w.i16(i * 2).map(f64::from)),
        2 | 12 => each(&|i| {
            let &[x, y, z] = b.get(i * 3..)?.first_chunk()?;
            let v = match own.big {
                true => i32::from_be_bytes([x, y, z, 0]),
                false => i32::from_le_bytes([0, x, y, z]),
            };
            Some(f64::from(v >> 8))
        }),
        3 => each(&|i| w.i32(i * 4).map(f64::from)),
        4 => each(&|i| w.f32(i * 4)),
        5 => each(&|i| w.f64(i * 8)),
        10 | 11 => steim(w, own.kind == 11, n),
        // 下面几种是老仪器：十几位里分出几位写放大了多少。
        13 | 14 => each(&|i| {
            let v = w.u16(i * 2)?;
            let up = v >> 12 & if own.kind == 13 { 7 } else { 15 };
            Some((f64::from(v & 0xFFF) - 2048.0) / f64::from(1u32 << up))
        }),
        16 => each(&|i| {
            let v = w.u16(i * 2)?;
            let up = [0, 2, 4, 7][usize::from(v >> 14)];
            Some(f64::from((i32::from(v & 0x3FFF) - 0x1FFF) << up))
        }),
        30 => each(&|i| {
            let v = w.u16(i * 2)?;
            let own = i32::from(v & 0xFFF);
            let own = if own > 0x7FF { own - 0x1000 } else { own };
            Some(f64::from(own) * 2f64.powi(10 - i32::from(v >> 12)))
        }),
        _ => Vec::new(),
    }
}

struct Blocks {
    source: Arc<Source>,
    /// 每个通道的几块，和它们在时间上的位置。
    all: Vec<(Vec<Block>, Vec<Run>)>,
}

impl Signals for Blocks {
    fn runs(&self, lead: usize) -> &[Run] {
        &self.all[lead].1
    }

    fn values(&self, lead: usize, run: usize, part: Range<usize>) -> Vec<f64> {
        let mut all = values(self.source.bytes(), &self.all[lead].0[run]);
        all.truncate(part.end);
        all.drain(..part.start.min(all.len()));
        all
    }
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    if let Some(own) = sac(source.bytes()) {
        return own.show(source);
    }
    let b = source.bytes();
    let mut all: BTreeMap<String, Vec<Block>> = BTreeMap::new();
    let (mut at, mut torn, mut strange) = (0, false, 0u64);
    let mut kinds = HashSet::new();
    while at + 48 <= b.len() {
        let rest = &b[at..];
        let Some(mut own) = third(rest).or_else(|| second(rest)) else {
            // 台站的说明和中间坏掉的：往后找下一块。
            at += if rest.starts_with(b"MS") { 1 } else { 64 };
            continue;
        };
        if own.size == 0 {
            // 没写多长的：到下一块开头为止。
            let next = (1..=1024).map(|k| k * 64);
            let next = next.take_while(|n| at + n + 48 <= b.len());
            own.size = next
                .into_iter()
                .find(|n| second(&b[at + n..]).is_some())
                .unwrap_or(rest.len());
            own.data.end = own.size;
        }
        if own.size > rest.len() {
            torn = true;
            own.size = rest.len();
            own.data.end = own.data.end.min(own.size);
        }
        let size = own.size.max(48);
        own.data = at + own.data.start..at + own.data.end;
        at += size;
        if own.count == 0 || own.rate <= 0.0 || !own.rate.is_finite() || own.kind == 0 {
            continue;
        }
        if !known(own.kind) {
            strange += 1;
            continue;
        }
        kinds.insert(own.kind);
        all.entry(own.name.clone()).or_default().push(own);
    }
    if all.is_empty() {
        return Err(crate::told(match strange {
            0 => t!("文件中没有波形数据"),
            _ => t!("暂不支持此文件的数据编码"),
        }));
    }
    let start = all.values().flatten().map(|b| b.at);
    let start = start.fold(f64::MAX, f64::min);
    let (mut whole, mut fast, mut gaps, mut samples) = (0.0f64, 0.0f64, 0u64, 0u64);
    let mut leads = Vec::new();
    let mut own = Vec::new();
    for (name, mut blocks) in all {
        blocks.sort_by(|a, b| a.at.total_cmp(&b.at));
        let runs = blocks.iter().map(|b| Run {
            at: b.at - start,
            gap: 1.0 / b.rate,
            count: b.count,
        });
        let runs: Vec<Run> = runs.collect();
        for (i, r) in runs.iter().enumerate() {
            whole = whole.max(r.at + r.gap * r.count as f64);
            fast = fast.max(1.0 / r.gap);
            samples += r.count as u64;
            let before = i.checked_sub(1).map(|i| runs[i]);
            let late = |p: Run| r.at - p.at - p.gap * p.count as f64 > r.gap * 0.6;
            gaps += u64::from(before.is_some_and(late));
        }
        leads.push(Lead {
            name,
            unit: t!("波形", "计数").to_owned(),
        });
        own.push((blocks, runs));
    }
    let mut about = Facts {
        title: t!("地震记录").to_owned(),
        rows: Vec::new(),
    };
    let mut add = |label: &str, v: String| about.rows.push((label.to_owned(), v));
    add(t!("开始时间"), format!("{} UTC", date(start)));
    add(t!("时长"), clock(whole));
    add(t!("通道数量"), grouped(leads.len() as u64));
    add(t!("采样率"), rate(fast));
    add(t!("采样点数"), grouped(samples));
    if gaps > 0 {
        add(t!("数据中断次数"), grouped(gaps));
    }
    facts::put(source, about);
    let mut told = Vec::new();
    if torn {
        told.push(crate::ended().to_owned());
    }
    if strange > 0 {
        told.push(tf!("{n} 个数据块的编码暂不支持，未显示", n = strange));
    }
    remarks::put(source, told);
    let own = Record {
        leads,
        data: Box::new(Blocks {
            source: Arc::clone(source),
            all: own,
        }),
        whole,
        start: Some(start),
        events: Vec::new(),
        span: tidy(ACROSS / fast * 0.6),
        fit: true,
        format: Format::Jcamp,
    };
    super::strip::open(source, own)
}

pub(super) fn rate(v: f64) -> String {
    format!("{} Hz", (v * 1000.0).round() / 1000.0)
}

/// SAC：开头 632 个字节是说明，后面全是单精度的数。
struct Sac {
    big: bool,
    count: usize,
    gap: f64,
    /// 第一个数在参考时刻之后几秒。
    first: f64,
    reference: Option<f64>,
    name: String,
    unit: &'static str,
    /// 标出来的到时：几秒、写了什么。
    marks: Vec<(f64, String)>,
    facts: Vec<(&'static str, String)>,
    torn: bool,
}

const HEAD: usize = 632;

fn sac(b: &[u8]) -> Option<Sac> {
    if b.len() < HEAD {
        return None;
    }
    let mut w = Words { b, big: false };
    // 第几版的写法：现在的都是六，新的双精度的是七。
    let version = |w: Words<'_>| w.i32(76 * 4).is_some_and(|v| matches!(v, 6 | 7));
    if !version(w) {
        w.big = true;
        if !version(w) {
            return None;
        }
    }
    let real = |i: usize| w.f32(i * 4).filter(|v| v.is_finite() && *v != -12345.0);
    let whole = |i: usize| w.i32(i * 4).filter(|v| *v != -12345);
    let word = |at: usize, n: usize| Some(letters(&b[at..at + n])).filter(|s| s != "-12345");
    let count = usize::try_from(whole(79)?).ok().filter(|n| *n > 0)?;
    // 只有等间隔的一条线（类型 1）才是波形。
    let gap = real(0).filter(|g| *g > 0.0)?;
    if whole(105) != Some(1) || whole(85).is_some_and(|k| k != 1) || count > 1 << 30 {
        return None;
    }
    let date = || {
        let (y, d) = (whole(70)?, whole(71)?);
        let t = [whole(72)?, whole(73)?, whole(74)?].map(|v| u8::try_from(v).unwrap_or(99));
        let own = day(y.try_into().ok()?, d.try_into().ok()?, t[0], t[1], t[2])?;
        Some(own + f64::from(whole(75).unwrap_or(0)) / 1000.0)
    };
    let name = [word(608, 8), word(440, 8), word(464, 8), word(600, 8)];
    let name = name.map(Option::unwrap_or_default).join(".");
    let mut marks = Vec::new();
    // P 波到时、十个自己定的、结束。
    let picks = [(8, 480, "P")].into_iter();
    let picks = picks.chain((0..10).map(|i| (10 + i, 488 + i * 8, "T")));
    for (at, label, or) in picks.chain([(20, 568, "F")]) {
        if let Some(t) = real(at) {
            let own = word(label, 8).filter(|s| !s.is_empty());
            marks.push((t, own.unwrap_or_else(|| or.to_owned())));
        }
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut facts = Vec::new();
    let place = |lat: Option<f64>, lon: Option<f64>| Some(facts::lonlat((lon?, lat?)));
    let depth = |v: Option<f64>| v.map(|v| format!("{} km", facts::trim(v, 2)));
    for (label, own) in [
        (t!("台站位置"), place(real(31), real(32))),
        (t!("地震名称"), word(448, 16).filter(|s| !s.is_empty())),
        (t!("震中位置"), place(real(35), real(36))),
        (t!("震源深度"), depth(real(38))),
        (t!("震级"), real(39).map(|v| facts::trim(v, 2))),
        (t!("震中距"), depth(real(50))),
    ] {
        facts.extend(own.map(|v| (label, v)));
    }
    let held = (b.len() - HEAD) / 4;
    Some(Sac {
        big: w.big,
        count,
        gap,
        first: real(5).unwrap_or(0.0),
        reference: date(),
        name: name.trim_matches('.').to_owned(),
        unit: match whole(86) {
            Some(6) => "nm",
            Some(7) => "nm/s",
            Some(8) => "nm/s²",
            Some(50) => "V",
            _ => "",
        },
        marks,
        facts,
        torn: held < count,
    })
}

struct Line {
    source: Arc<Source>,
    big: bool,
    run: Run,
}

impl Signals for Line {
    fn runs(&self, _: usize) -> &[Run] {
        std::slice::from_ref(&self.run)
    }

    fn values(&self, _: usize, _: usize, part: Range<usize>) -> Vec<f64> {
        let w = Words {
            b: self.source.bytes(),
            big: self.big,
        };
        let one = |i: usize| w.f32(HEAD + i * 4).unwrap_or(f64::NAN);
        part.map(one).collect()
    }
}

impl Sac {
    fn show(self, source: &Arc<Source>) -> Result<Arc<dyn Session>> {
        let held = (source.bytes().len() - HEAD) / 4;
        let run = Run {
            at: 0.0,
            gap: self.gap,
            count: self.count.min(held),
        };
        let whole = self.gap * run.count as f64;
        let start = self.reference.map(|r| r + self.first);
        let mut rows = Vec::new();
        let mut add = |label: &str, v: String| rows.push((label.to_owned(), v));
        if let Some(s) = start {
            add(t!("开始时间"), format!("{} UTC", date(s)));
        }
        add(t!("时长"), clock(whole));
        add(t!("采样率"), rate(1.0 / self.gap));
        add(t!("采样点数"), grouped(self.count as u64));
        for (label, v) in self.facts {
            add(label, v);
        }
        let title = t!("地震记录").to_owned();
        facts::put(source, Facts { title, rows });
        let torn = self.torn.then(|| crate::ended().to_owned());
        remarks::put(source, torn.into_iter().collect());
        let events = self.marks.into_iter().map(|(at, says)| Event {
            at: at - self.first,
            says,
            beat: false,
        });
        let own = Record {
            leads: vec![Lead {
                name: self.name,
                unit: self.unit.to_owned(),
            }],
            events: events.collect(),
            data: Box::new(Line {
                source: Arc::clone(source),
                big: self.big,
                run,
            }),
            whole,
            start,
            span: tidy(ACROSS * self.gap * 0.6),
            fit: true,
            format: Format::Jcamp,
        };
        super::strip::open(source, own)
    }
}
