//! EDF、EDF+ 和 BDF：开头写着每个导联叫什么、什么单位、一秒几个数；后面一段一段，
//! 每段里各个导联的数挨着放。EDF+ 还有一个专门写事件的导联。

use std::sync::Arc;

use ariadne_lang::{grouped, t, tf};
use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, Format, Result, Session};

use super::{INK, RULE, SOFT, Side, curve, write};
use crate::facts::{self, Facts};
use crate::page::{Pages, Rgba, Sheet, line, session};
use crate::remarks;
use crate::typeset::Look;

const WIDE: f32 = 1100.0;
/// 左边写名字的地方、右边留的空。
const LEFT: f32 = 128.0;
const RIGHT: f32 = 20.0;
const TOP: f32 = 46.0;
const BOTTOM: f32 = 34.0;
/// 一页这么多秒，最多这么多页。
const SPAN: f64 = 10.0;
const PAGES: f64 = 1e6;
/// 目录里最多列出这么多件事。
const NOTED: usize = 5000;

const EVENT: Rgba = [196, 60, 40, 255];

pub fn sniff(b: &[u8]) -> bool {
    let known = b.starts_with(b"0       ") || b.starts_with(b"\xFFBIOSEMI");
    known && read(b).is_some()
}

/// 一个导联。
struct Lead {
    name: String,
    unit: String,
    /// 存的数乘 `scale` 加 `base` 是真的值。
    scale: f64,
    base: f64,
    /// 每段里从第几个字节起、有几个数。
    at: usize,
    count: usize,
    /// 画的时候，中间在哪、上下各多少。
    middle: f64,
    reach: f64,
}

struct Head {
    leads: Vec<Lead>,
    /// 写事件的导联：从第几个字节起、多长。
    notes: Vec<(usize, usize)>,
    /// 一个数几个字节：EDF 两个，BDF 三个。
    wide: usize,
    /// 数据从哪儿起、一段多少字节、几段、一段几秒。
    from: usize,
    size: usize,
    records: usize,
    seconds: f64,
    torn: bool,
    patient: String,
    about: String,
    /// `年-月-日 时:分:秒`，和当天的第几秒。
    start: String,
    clock: f64,
    /// 中间断开过的（EDF+D）。
    broken: bool,
}

fn words(b: &[u8]) -> String {
    let s: String = b.iter().map(|c| char::from(*c)).collect();
    s.trim_matches(['\0', ' ']).to_owned()
}

fn read(b: &[u8]) -> Option<Head> {
    let part = |at: usize, n: usize| b.get(at..at + n).map(words);
    let wide = if b[0] == 0xFF { 3 } else { 2 };
    let from: usize = part(184, 8)?.parse().ok()?;
    let kind = part(192, 44)?;
    let records: i64 = part(236, 8)?.parse().ok()?;
    let seconds: f64 = part(244, 8)?.replace(',', ".").parse().ok()?;
    let n: usize = part(252, 4)?.parse().ok()?;
    if n == 0 || n > 4096 || from != 256 + n * 256 || !(0.0..1e6).contains(&seconds) {
        return None;
    }
    let mut at = 256;
    let mut column = |size: usize| -> Option<Vec<String>> {
        let own = (0..n).map(|i| part(at + i * size, size)).collect();
        at += n * size;
        own
    };
    let names = column(16)?;
    let _sensors = column(80)?;
    let units = column(8)?;
    let [low, high, first, last] = [column(8)?, column(8)?, column(8)?, column(8)?];
    let _filters = column(80)?;
    let counts = column(8)?;
    let number = |s: &str| s.replace(',', ".").parse::<f64>().ok();
    let (mut leads, mut notes, mut size) = (Vec::new(), Vec::new(), 0);
    for i in 0..n {
        let count: usize = counts[i].parse().ok()?;
        if matches!(&*names[i], "EDF Annotations" | "BDF Annotations") {
            notes.push((size, count * wide));
        } else {
            let (low, high) = (number(&low[i])?, number(&high[i])?);
            let (first, last) = (number(&first[i])?, number(&last[i])?);
            let scale = match last == first {
                true => 1.0,
                false => (high - low) / (last - first),
            };
            leads.push(Lead {
                name: names[i].clone(),
                unit: units[i].clone(),
                scale,
                base: low - first * scale,
                at: size,
                count,
                middle: 0.0,
                reach: 1.0,
            });
        }
        size += count.checked_mul(wide)?;
    }
    if size == 0 {
        return None;
    }
    let held = (b.len() - from.min(b.len())) / size;
    let said = usize::try_from(records).unwrap_or(held);
    let two = |r: std::ops::Range<usize>| part(168 + r.start, r.len())?.parse::<u32>().ok();
    let when = || {
        let (d, m, y) = (two(0..2)?, two(3..5)?, two(6..8)?);
        let (h, min, s) = (two(8..10)?, two(11..13)?, two(14..16)?);
        let y = if y < 85 { 2000 + y } else { 1900 + y };
        let clock = f64::from(h * 3600 + min * 60 + s);
        Some((
            format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}"),
            clock,
        ))
    };
    let (start, clock) = when().unwrap_or_default();
    Some(Head {
        leads,
        notes,
        wide,
        from,
        size,
        records: said.min(held),
        seconds: if seconds > 0.0 { seconds } else { 1.0 },
        torn: held < said,
        patient: part(8, 80)?,
        about: part(88, 80)?,
        start,
        clock,
        broken: kind.starts_with("EDF+D") || kind.starts_with("BDF+D"),
    })
}

impl Head {
    fn value(&self, b: &[u8], record: usize, lead: &Lead, i: usize) -> f64 {
        let at = self.from + record * self.size + lead.at + i * self.wide;
        let v = match b.get(at..at + self.wide) {
            Some(&[a, b]) => i32::from(i16::from_le_bytes([a, b])),
            Some(&[a, b, c]) => i32::from_le_bytes([0, a, b, c]) >> 8,
            _ => 0,
        };
        f64::from(v) * lead.scale + lead.base
    }

    fn whole(&self) -> f64 {
        self.records as f64 * self.seconds
    }

    /// 每个导联看几段，大多数的数落在什么范围里。
    fn measure(&mut self, b: &[u8]) {
        const LOOKS: usize = 24;
        let mut own = Vec::new();
        for lead in &self.leads {
            let mut all = Vec::new();
            let step = (self.records / LOOKS).max(1);
            let skip = (lead.count / 400).max(1);
            for r in (0..self.records).step_by(step) {
                all.extend(
                    (0..lead.count)
                        .step_by(skip)
                        .map(|i| self.value(b, r, lead, i)),
                );
            }
            all.sort_by(f64::total_cmp);
            let at = |k: f64| {
                let i = (all.len().saturating_sub(1)) as f64 * k;
                all.get(i as usize).copied().unwrap_or(0.0)
            };
            let middle = at(0.5);
            let reach = (at(0.99) - middle).max(middle - at(0.01));
            own.push((middle, round(reach * 1.25)));
        }
        for (lead, (middle, reach)) in self.leads.iter_mut().zip(own) {
            (lead.middle, lead.reach) = (middle, reach);
        }
    }

    /// 写下来的事件：第几秒、说了什么。
    fn events(&self, b: &[u8]) -> Vec<(f64, String)> {
        let mut out = Vec::new();
        for r in 0..self.records {
            for (at, long) in &self.notes {
                let from = self.from + r * self.size + at;
                let Some(b) = b.get(from..from + long) else {
                    continue;
                };
                for one in b.split(|c| *c == 0).filter(|o| !o.is_empty()) {
                    let mut parts = one.split(|c| *c == 0x14);
                    let when = parts.next().unwrap_or_default();
                    let when = when.split(|c| *c == 0x15).next().unwrap_or_default();
                    let when = std::str::from_utf8(when).ok().and_then(|s| s.parse().ok());
                    let Some(when) = when else { continue };
                    for says in parts.filter(|p| !p.is_empty()) {
                        out.push((when, String::from_utf8_lossy(says).into_owned()));
                    }
                }
            }
        }
        out.sort_by(|a: &(f64, String), b| a.0.total_cmp(&b.0));
        out
    }
}

/// 不小于它的整数刻度：1、2、5、10……
fn round(v: f64) -> f64 {
    if !(v.is_finite() && v > 0.0) {
        return 1.0;
    }
    let ten = 10f64.powf(v.log10().floor());
    let k = v / ten;
    let k = [1.0, 2.0, 5.0, 10.0].into_iter().find(|t| k <= t + 1e-9);
    k.unwrap_or(10.0) * ten
}

struct Strip {
    head: Head,
    source: Arc<Source>,
    events: Vec<(f64, String)>,
    /// 一页几秒。
    span: f64,
    row: f32,
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let b = source.bytes();
    let mut head = read(b).ok_or_else(crate::broken)?;
    if head.leads.is_empty() || head.records == 0 {
        return Err(crate::told(t!("文件中没有波形数据")));
    }
    head.measure(b);
    let events = head.events(b);
    // 变化慢的（比如每分钟记一次体温），一页多放一些。
    let fast = head.leads.iter().map(|l| l.count as f64 / head.seconds);
    let fast = fast.fold(0.0, f64::max);
    let span = if fast >= 40.0 {
        SPAN
    } else {
        round(500.0 / fast.max(1e-6))
    };
    let whole = head.whole();
    let span = span.min(whole).max(whole / PAGES);
    let mut told = Vec::new();
    if head.torn {
        told.push(crate::torn().to_owned());
    }
    if head.broken {
        told.push(t!("记录不连续，各段首尾相接显示").to_owned());
    }
    let mut about = Facts {
        title: t!("波形记录").to_owned(),
        rows: Vec::new(),
    };
    let mut add = |label: &str, v: String| {
        if !v.is_empty() {
            about.rows.push((label.to_owned(), v));
        }
    };
    add(t!("受试者"), head.patient.clone());
    add(t!("记录信息"), head.about.clone());
    add(t!("开始时间"), head.start.clone());
    add(t!("时长"), clock(whole));
    add(t!("导联数量"), grouped(head.leads.len() as u64));
    let rate = format!("{} Hz", (fast * 1000.0).round() / 1000.0);
    add(t!("采样率"), rate);
    facts::put(source, about);
    remarks::put(source, told);
    let row = (680.0 / head.leads.len() as f32).clamp(24.0, 150.0);
    let strip = Strip {
        head,
        source: Arc::clone(source),
        events,
        span,
        row,
    };
    session(Arc::new(strip), Arc::clone(source), Format::Jcamp)
}

/// `1:02:03`；不到一秒的写出小数。
fn clock(s: f64) -> String {
    let whole = s.floor();
    let rest = s - whole;
    let n = whole as i64;
    let mut out = format!("{}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60);
    if rest > 1e-3 {
        out.push_str(format!("{rest:.3}")[1..].trim_end_matches('0'));
    }
    out
}

impl Pages for Strip {
    fn count(&self) -> u32 {
        (self.head.whole() / self.span - 1e-9).ceil().max(1.0) as u32
    }

    fn size(&self, _: u32) -> (f32, f32) {
        (WIDE, TOP + BOTTOM + self.row * self.head.leads.len() as f32)
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        let all = self.events.iter().take(NOTED);
        all.map(|(at, says)| ContentsEntry {
            title: format!("{}  {says}", clock(at.max(0.0))).into(),
            depth: 0,
            page: Some(((at.max(0.0) / self.span) as u32).min(self.count() - 1)),
        })
        .collect()
    }

    fn has_text(&self) -> bool {
        true
    }

    fn name(&self, n: u32) -> Option<String> {
        Some(clock(f64::from(n) * self.span))
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let size = self.size(n);
        let mut s = Sheet::new(size);
        let (small, name) = (Look::new(9.0).color(SOFT), Look::new(11.0).color(INK));
        let from = f64::from(n) * self.span;
        let inside = WIDE - LEFT - RIGHT;
        let x = |t: f64| LEFT + ((t - from) / self.span) as f32 * inside;
        let end = size.1 - BOTTOM;
        // 竖线：一页十格，写着走了多久；有开始时间的，下面写钟点。
        let step = round(self.span / 11.0);
        let mut t = (from / step).ceil() * step;
        while t <= from + self.span + 1e-9 {
            let at = x(t);
            s.marks.push(line((at, TOP), (at, end), 0.7, &[], RULE));
            write(
                &mut s,
                &clock(t),
                &small,
                (at, TOP - 8.0),
                Side::Middle,
                90.0,
            );
            if !self.head.start.is_empty() {
                let now = clock((self.head.clock + t).rem_euclid(86_400.0));
                write(&mut s, &now, &small, (at, end + 16.0), Side::Middle, 90.0);
            }
            t += step;
        }
        for (i, lead) in self.head.leads.iter().enumerate() {
            if cancel.is_cancelled() {
                break;
            }
            let middle = TOP + self.row * (i as f32 + 0.5);
            s.marks
                .push(line((LEFT, middle), (WIDE - RIGHT, middle), 0.5, &[], RULE));
            let wide = LEFT - 16.0;
            write(
                &mut s,
                &lead.name,
                &name,
                (8.0, middle + 1.0),
                Side::Left,
                wide,
            );
            if self.row >= 30.0 {
                let reach = format!("±{} {}", lead.reach, lead.unit);
                write(
                    &mut s,
                    &reach,
                    &small,
                    (8.0, middle + 12.0),
                    Side::Left,
                    wide,
                );
            }
            let points = self.points(lead, from);
            let up = self.row * 0.48;
            let y = |v: f64| {
                let k = ((v - lead.middle) / lead.reach) as f32;
                // 冲出去的可以盖住上下两行，再远就截住。
                middle - k.clamp(-3.0, 3.0) * up
            };
            let path = points.into_iter().map(|(t, v)| (x(t), y(v)));
            s.marks.extend(curve(path, 0.8, [28, 74, 138, 255]));
        }
        let red = Look::new(10.0).color(EVENT);
        let first = self.events.partition_point(|e| e.0 < from);
        let mut free = f32::MIN;
        for (at, says) in &self.events[first..] {
            if *at >= from + self.span {
                break;
            }
            let at = x(*at);
            s.marks
                .push(line((at, TOP - 4.0), (at, end), 0.8, &[4.0, 3.0], EVENT));
            if at > free {
                let wide = (WIDE - at - 8.0).clamp(20.0, 260.0);
                write(&mut s, says, &red, (at + 2.0, 18.0), Side::Left, wide);
                free = at + (says.chars().count() as f32 * 6.0).min(wide);
            }
        }
        Ok(s)
    }

    fn raw(&self, n: u32) -> Option<String> {
        let from = f64::from(n) * self.span;
        let own = self.events.iter();
        let own = own.filter(|e| e.0 >= from && e.0 < from + self.span);
        let own = own
            .map(|e| &*e.1)
            .chain(self.head.leads.iter().map(|l| &*l.name));
        Some(own.collect::<Vec<_>>().join("\n"))
    }

    fn describe(&self) -> String {
        tf!("波形记录，{n} 个导联", n = self.head.leads.len())
    }
}

impl Strip {
    /// 这一页里一个导联的点；数太密的，每一小格只留最高和最低。
    fn points(&self, lead: &Lead, from: f64) -> Vec<(f64, f64)> {
        const CELLS: usize = 1900;
        let h = &self.head;
        let b = self.source.bytes();
        let all = h.records * lead.count;
        if lead.count == 0 {
            return Vec::new();
        }
        let gap = h.seconds / lead.count as f64;
        let first = (from / gap).floor().max(0.0) as usize;
        let last = (((from + self.span) / gap).ceil() as usize + 1).min(all);
        let one = |i: usize| h.value(b, i / lead.count, lead, i % lead.count);
        let n = last.saturating_sub(first);
        if n <= CELLS * 2 {
            return (first..last).map(|i| (i as f64 * gap, one(i))).collect();
        }
        let mut out = Vec::with_capacity(CELLS * 2);
        for c in 0..CELLS {
            let (a, z) = (first + n * c / CELLS, first + n * (c + 1) / CELLS);
            let (mut low, mut high) = ((a, f64::MAX), (a, f64::MIN));
            for i in a..z {
                let v = one(i);
                if v < low.1 {
                    low = (i, v);
                }
                if v > high.1 {
                    high = (i, v);
                }
            }
            let mut pair = [low, high];
            pair.sort_by_key(|p| p.0);
            out.extend(pair.map(|(i, v)| (i as f64 * gap, v)));
        }
        out
    }
}
