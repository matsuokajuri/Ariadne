//! 走纸一样的显示：每个通道一行，从左往右是时间，一页这么多秒。脑电、心电、地震都用它。

use std::ops::Range;
use std::sync::Arc;

use ariadne_lang::{t, tf};
use rayon::prelude::*;
use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, Format, Result, Session};

use super::{INK, RULE, SOFT, Side, curve, write};
use crate::office::{civil, days};
use crate::page::{Pages, Rgba, Sheet, line, session};
use crate::typeset::Look;

const WIDE: f32 = 1100.0;
/// 左边写名字的地方、右边留的空。
const LEFT: f32 = 128.0;
const RIGHT: f32 = 20.0;
const TOP: f32 = 46.0;
const BOTTOM: f32 = 34.0;
/// 最多这么多页。
const PAGES: f64 = 1e6;
/// 目录里最多列出这么多件事。
const NOTED: usize = 5000;
/// 一行分这么多小格，每格只留最高和最低。
const CELLS: usize = 1900;
/// 一次最多解这么多个数。
const CHUNK: usize = 1 << 16;

const EVENT: Rgba = [196, 60, 40, 255];
const TRACE: Rgba = [28, 74, 138, 255];
const DAY: f64 = 86_400.0;

/// 一段连着的数：第一个在第几秒、隔多久一个、几个。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Run {
    pub at: f64,
    pub gap: f64,
    pub count: usize,
}

impl Run {
    fn end(&self) -> f64 {
        self.at + self.gap * self.count as f64
    }
}

/// 每个通道的数从哪儿来。
pub(super) trait Signals: Send + Sync {
    /// 按时间排好的几段。
    fn runs(&self, lead: usize) -> &[Run];
    /// 其中一段里的这几个；没有记下来的是 NaN。
    fn values(&self, lead: usize, run: usize, part: Range<usize>) -> Vec<f64>;
}

#[derive(Clone, Debug, Default)]
pub(super) struct Lead {
    pub name: String,
    pub unit: String,
}

pub(super) struct Event {
    pub at: f64,
    pub says: String,
    /// 一次正常的心跳：写上字，不画竖线，也不列进目录。
    pub beat: bool,
}

pub(super) struct Record {
    pub leads: Vec<Lead>,
    pub data: Box<dyn Signals>,
    /// 一共几秒。
    pub whole: f64,
    /// 从什么时候开始（1970 年起的秒数）。
    pub start: Option<f64>,
    /// 按时间排好的。
    pub events: Vec<Event>,
    /// 一页几秒。
    pub span: f64,
    /// 每页按自己的高低画（地震）；不然整份记录用同一个刻度（心电、脑电）。
    pub fit: bool,
    pub format: Format,
}

struct Strip {
    own: Record,
    /// 整份用一个刻度的：每个通道的中间在哪、上下各多少。
    scale: Vec<(f64, f64)>,
    row: f32,
    /// 第一页是从头到尾的样子。
    whole: bool,
}

/// `年-月-日 时:分:秒`。
pub(super) fn date(s: f64) -> String {
    let (day, rest) = (s.div_euclid(DAY), s.rem_euclid(DAY));
    let (y, m, d) = civil(day as i64);
    let hour = clock(rest);
    let hour = if rest < 36_000.0 {
        format!("0{hour}")
    } else {
        hour
    };
    format!("{y:04}-{m:02}-{d:02} {hour}")
}

/// 哪一天的几点，换成 1970 年起的秒数。
pub(super) fn moment(day: (i64, u32, u32), [h, m, s]: [u32; 3]) -> f64 {
    let day = days(day.0, day.1, day.2) as f64;
    day * DAY + f64::from(h) * 3600.0 + f64::from(m) * 60.0 + f64::from(s)
}

/// `1:02:03`；不到一秒的写出小数。
pub(super) fn clock(s: f64) -> String {
    let ms = (s * 1000.0).round().max(0.0) as i64;
    let (n, rest) = (ms / 1000, ms % 1000);
    let mut out = format!("{}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60);
    if rest > 0 {
        out.push_str(format!(".{rest:03}").trim_end_matches('0'));
    }
    out
}

/// 不小于它的整数刻度：1、2、5、10……
pub(super) fn round(v: f64) -> f64 {
    if !(v.is_finite() && v > 0.0) {
        return 1.0;
    }
    let ten = 10f64.powf(v.log10().floor());
    let k = v / ten;
    let k = [1.0, 2.0, 5.0, 10.0].into_iter().find(|t| k <= t + 1e-9);
    k.unwrap_or(10.0) * ten
}

/// 不小于它的整齐的一段时间：秒按 1、2、5、10、20、30 走，分、时、天也一样。
pub(super) fn tidy(v: f64) -> f64 {
    const ALL: [f64; 15] = [
        10.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1200.0, 1800.0, 3600.0, 7200.0, 10_800.0,
        21_600.0, 43_200.0, 86_400.0,
    ];
    if v <= 5.0 {
        return round(v);
    }
    let own = ALL.into_iter().find(|t| v <= t + 1e-9);
    own.unwrap_or_else(|| round(v / DAY) * DAY)
}

pub(super) fn open(source: &Arc<Source>, mut own: Record) -> Result<Arc<dyn Session>> {
    if own.leads.is_empty() || own.whole.is_nan() || own.whole <= 0.0 {
        return Err(crate::told(t!("文件中没有波形数据")));
    }
    own.span = own.span.min(own.whole).max(own.whole / PAGES);
    let row = (680.0 / own.leads.len() as f32).clamp(24.0, 150.0);
    let scale = match own.fit {
        true => Vec::new(),
        false => (0..own.leads.len()).map(|i| own.measure(i)).collect(),
    };
    let whole = own.fit && own.whole > own.span * 1.5;
    let format = own.format;
    let strip = Strip {
        own,
        scale,
        row,
        whole,
    };
    session(Arc::new(strip), Arc::clone(source), format)
}

/// 一格里最低和最高的，各在什么时候。
type Cell = Option<[(f64, f64); 2]>;

fn widen(cell: &mut Cell, at: (f64, f64)) {
    match cell {
        None => *cell = Some([at, at]),
        Some([low, high]) => {
            if at.1 < low.1 {
                *low = at;
            }
            if at.1 > high.1 {
                *high = at;
            }
        }
    }
}

impl Record {
    /// 看几段，大多数的数落在什么范围里。
    fn measure(&self, lead: usize) -> (f64, f64) {
        const LOOKS: usize = 24;
        const EACH: usize = 400;
        let runs = self.data.runs(lead);
        let count: usize = runs.iter().map(|r| r.count).sum();
        let mut all = Vec::new();
        for k in 0..LOOKS {
            // 第几个数起的一小段。
            let mut from = count * k / LOOKS;
            for (i, r) in runs.iter().enumerate() {
                if from < r.count {
                    let end = r.count.min(from + count / LOOKS + 1).min(from + CHUNK);
                    let step = ((end - from) / EACH).max(1);
                    let own = self.data.values(lead, i, from..end);
                    all.extend(own.into_iter().step_by(step).filter(|v| v.is_finite()));
                    break;
                }
                from -= r.count;
            }
        }
        all.sort_by(f64::total_cmp);
        let at = |k: f64| {
            let i = (all.len().saturating_sub(1)) as f64 * k;
            all.get(i as usize).copied().unwrap_or(0.0)
        };
        let middle = at(0.5);
        let reach = (at(0.99) - middle).max(middle - at(0.01));
        (middle, round(reach * 1.25))
    }

    /// 这一页里一个通道的几条线；数太密的，每一小格只留最高和最低，断开的地方不连。
    fn points(
        &self,
        lead: usize,
        from: f64,
        span: f64,
        stop: &CancelToken,
    ) -> Vec<Vec<(f64, f64)>> {
        let runs = self.data.runs(lead);
        let end = from + span;
        // 要用的几段，各要其中的哪几个（两头多要一个，线才画到边上）。
        let first = runs.partition_point(|r| r.end() < from);
        let mut parts: Vec<(usize, Range<usize>)> = Vec::new();
        let mut count = 0;
        for (i, r) in runs.iter().enumerate().skip(first) {
            if r.at > end {
                break;
            }
            let a = ((from - r.at) / r.gap).floor().max(0.0) as usize;
            let z = ((end - r.at) / r.gap).ceil().max(0.0) as usize;
            let z = z.saturating_add(1).min(r.count);
            let mut a = a.min(z);
            count += z - a;
            while a < z {
                let to = z.min(a + CHUNK);
                parts.push((i, a..to));
                a = to;
            }
        }
        let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
        if count <= CELLS * 2 {
            let mut last: Option<f64> = None;
            for (i, part) in parts {
                let (r, base) = (runs[i], part.start);
                for (k, v) in self.data.values(lead, i, part).into_iter().enumerate() {
                    if !v.is_finite() {
                        last = None;
                        continue;
                    }
                    let t = r.at + (base + k) as f64 * r.gap;
                    if last.is_none_or(|l| t - l > r.gap * 1.6) {
                        out.push(Vec::new());
                    }
                    last = Some(t);
                    out.last_mut().expect("just made").push((t, v));
                }
            }
            return out;
        }
        let cell = |t: f64| (((t - from) / span * CELLS as f64) as usize).min(CELLS - 1);
        let own: Vec<(usize, Vec<Cell>)> = parts
            .into_par_iter()
            .map(|(i, part)| {
                if stop.is_cancelled() || part.is_empty() {
                    return (0, Vec::new());
                }
                let (r, base) = (runs[i], part.start);
                let time = |k: usize| r.at + (base + k) as f64 * r.gap;
                let head = cell(time(0));
                let mut own = vec![None; cell(time(part.len())) - head + 1];
                for (k, v) in self.data.values(lead, i, part).into_iter().enumerate() {
                    if v.is_finite() {
                        widen(&mut own[cell(time(k)) - head], (time(k), v));
                    }
                }
                (head, own)
            })
            .collect();
        let mut cells: Vec<Cell> = vec![None; CELLS];
        for (head, own) in own {
            for (all, one) in cells[head..].iter_mut().zip(own) {
                for p in one.into_iter().flatten() {
                    widen(all, p);
                }
            }
        }
        let mut open = false;
        for c in cells {
            let Some(mut pair) = c else {
                open = false;
                continue;
            };
            if !open {
                out.push(Vec::new());
            }
            open = true;
            pair.sort_by(|a, b| a.0.total_cmp(&b.0));
            out.last_mut().expect("just made").extend(pair);
        }
        out
    }
}

impl Strip {
    /// 这一页从第几秒起、几秒。
    fn window(&self, n: u32) -> (f64, f64) {
        match (self.whole, n) {
            (true, 0) => (0.0, self.own.whole),
            _ => (
                f64::from(n - u32::from(self.whole)) * self.own.span,
                self.own.span,
            ),
        }
    }

    fn page(&self, at: f64) -> u32 {
        let n = (at.max(0.0) / self.own.span) as u32 + u32::from(self.whole);
        n.min(self.count() - 1)
    }
}

/// 写在左边的刻度：太大太小的用科学计数。
fn amount(v: f64) -> String {
    if v != 0.0 && !(1e-3..1e7).contains(&v.abs()) {
        return format!("{v:.2e}");
    }
    let digits = (2 - v.abs().max(1e-9).log10().floor() as i32).clamp(0, 6) as usize;
    let s = format!("{v:.digits$}");
    match s.contains('.') {
        true => s.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => s,
    }
}

impl Pages for Strip {
    fn count(&self) -> u32 {
        let own = (self.own.whole / self.own.span - 1e-9).ceil().max(1.0);
        own as u32 + u32::from(self.whole)
    }

    fn size(&self, _: u32) -> (f32, f32) {
        let rows = self.own.leads.len() as f32;
        (WIDE, TOP + BOTTOM + self.row * rows)
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        let all = self.own.events.iter().filter(|e| !e.beat).take(NOTED);
        all.map(|e| ContentsEntry {
            title: format!("{}  {}", clock(e.at.max(0.0)), e.says).into(),
            depth: 0,
            page: Some(self.page(e.at)),
        })
        .collect()
    }

    fn has_text(&self) -> bool {
        true
    }

    fn name(&self, n: u32) -> Option<String> {
        if self.whole && n == 0 {
            return Some(t!("全程").to_owned());
        }
        Some(clock(self.window(n).0))
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let size = self.size(n);
        let mut s = Sheet::new(size);
        let (small, name) = (Look::new(9.0).color(SOFT), Look::new(11.0).color(INK));
        let (from, span) = self.window(n);
        let inside = WIDE - LEFT - RIGHT;
        let x = |t: f64| LEFT + ((t - from) / span) as f32 * inside;
        let end = size.1 - BOTTOM;
        // 竖线：一页十格，写着走了多久；有开始时间的，下面写钟点，跨天的写上日期。
        let step = tidy(span / 11.0);
        let mut t = (from / step).ceil() * step;
        // 坏了的文件里时间会短得加上去也不变，画够了就停。
        let mut lines = 40;
        while t <= from + span + 1e-9 && lines > 0 {
            lines -= 1;
            let at = x(t);
            s.marks.push(line((at, TOP), (at, end), 0.7, &[], RULE));
            let put = |s: &mut Sheet, text: &str, y| {
                write(s, text, &small, (at, y), Side::Middle, 110.0);
            };
            put(&mut s, &clock(t), TOP - 8.0);
            if let Some(start) = self.own.start {
                let now = date(start + t);
                let short = span < DAY;
                let (day, hour) = now.split_once(' ').unwrap_or(("", &now));
                put(&mut s, hour, end + 13.0);
                if !short {
                    put(&mut s, day, end + 25.0);
                }
            }
            t += step;
        }
        if let Some(start) = self.own.start.filter(|_| span < DAY) {
            let day = date(start + from);
            let day = day.split(' ').next().unwrap_or_default();
            write(
                &mut s,
                day,
                &small,
                (8.0, end + 13.0),
                Side::Left,
                LEFT - 60.0,
            );
        }
        for (i, lead) in self.own.leads.iter().enumerate() {
            if cancel.is_cancelled() {
                break;
            }
            let middle = TOP + self.row * (i as f32 + 0.5);
            s.marks
                .push(line((LEFT, middle), (WIDE - RIGHT, middle), 0.5, &[], RULE));
            let lines = self.own.points(i, from, span, cancel);
            let (center, reach) = match self.scale.get(i) {
                Some(own) => *own,
                None => {
                    let mut all: Vec<f64> = lines.iter().flatten().map(|p| p.1).collect();
                    let half = all.len() / 2;
                    let center = match all.is_empty() {
                        true => 0.0,
                        false => *all.select_nth_unstable_by(half, f64::total_cmp).1,
                    };
                    let far = all.iter().fold(0.0, |m: f64, v| m.max((v - center).abs()));
                    (center, if far > 0.0 { far } else { 1.0 })
                }
            };
            let wide = LEFT - 16.0;
            let at = (8.0, middle + 1.0);
            write(&mut s, &lead.name, &name, at, Side::Left, wide);
            if self.row >= 30.0 {
                let reach = format!("±{} {}", amount(reach), lead.unit);
                let at = (8.0, middle + 12.0);
                write(&mut s, reach.trim_end(), &small, at, Side::Left, wide);
            }
            let up = self.row * 0.48;
            let y = |v: f64| {
                let k = ((v - center) / reach) as f32;
                // 冲出去的可以盖住上下两行，再远就截住。
                middle - k.clamp(-3.0, 3.0) * up
            };
            for l in lines {
                let path = l.into_iter().map(|(t, v)| (x(t), y(v)));
                s.marks.extend(curve(path, 0.8, TRACE));
            }
        }
        let red = Look::new(10.0).color(EVENT);
        let first = self.own.events.partition_point(|e| e.at < from);
        let mut free = f32::MIN;
        for e in &self.own.events[first..] {
            if e.at >= from + span {
                break;
            }
            let at = x(e.at);
            if !e.beat {
                s.marks
                    .push(line((at, TOP - 4.0), (at, end), 0.8, &[4.0, 3.0], EVENT));
            }
            if at > free {
                let wide = (WIDE - at - 8.0).clamp(20.0, 260.0);
                write(&mut s, &e.says, &red, (at + 2.0, 18.0), Side::Left, wide);
                free = at + (e.says.chars().count() as f32 * 6.0 + 4.0).min(wide);
            }
        }
        Ok(s)
    }

    fn raw(&self, n: u32) -> Option<String> {
        let (from, span) = self.window(n);
        let own = self.own.events.iter();
        let own = own.filter(|e| !e.beat && e.at >= from && e.at < from + span);
        let own = own
            .map(|e| &*e.says)
            .chain(self.own.leads.iter().map(|l| &*l.name));
        Some(own.collect::<Vec<_>>().join("\n"))
    }

    fn describe(&self) -> String {
        tf!("波形记录，{n} 个导联", n = self.own.leads.len())
    }
}
