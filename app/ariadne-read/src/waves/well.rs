//! 测井记录（LAS 1.2、2.0、3.0）：深度从上往下，每条曲线一栏，栏头写着名称、单位和左右两端是多少。
//! 电阻率、渗透率这样相差几十倍的，横向用对数。和激光点云（也叫 `.las`）没有关系。

use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, Format, Result, Session};

use super::strip::round;
use super::{INK, RULE, SOFT, Side, curve, write};
use crate::facts::{self, Facts};
use crate::page::{Mark, Pages, Rgba, Sheet, session};
use crate::typeset::Look;

/// 写深度的那一栏、每条曲线一栏有多宽。
const SCALE: f32 = 58.0;
const TRACK: f32 = 124.0;
const HEAD: f32 = 92.0;
const TALL: f32 = 940.0;
const EDGE: f32 = 18.0;
/// 一页最多并排几条。
const BESIDE: usize = 6;
/// 一页上下分这么多格，每格只留最左和最右。
const CELLS: usize = 1800;

const COLORS: [Rgba; 6] = [
    [28, 120, 66, 255],
    [28, 74, 138, 255],
    [196, 60, 40, 255],
    [126, 64, 160, 255],
    [178, 108, 16, 255],
    [20, 128, 140, 255],
];

pub fn is(b: &[u8]) -> bool {
    let head = &b[..b.len().min(4096)];
    let head = String::from_utf8_lossy(head).to_uppercase();
    let first = head
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim());
    let mut first = first.filter(|l| !l.is_empty() && !l.starts_with('#'));
    first.next().is_some_and(|l| l.starts_with("~V"))
}

/// `名称.单位  值 : 说明` 这样的一行。
#[derive(Debug, Default, Clone, PartialEq)]
struct Entry {
    name: String,
    unit: String,
    value: String,
    note: String,
}

fn entry(l: &str) -> Option<Entry> {
    let (name, rest) = l.split_once('.')?;
    let cut = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let cut = cut.min(rest.find(':').unwrap_or(rest.len()));
    let (unit, rest) = rest.split_at(cut);
    // 值里可能有冒号（时间），说明里很少有。
    let (value, note) = rest.rsplit_once(':').unwrap_or((rest, ""));
    Some(Entry {
        name: name.trim().to_owned(),
        unit: unit.trim().to_owned(),
        value: value.trim().to_owned(),
        note: note.trim().to_owned(),
    })
}

#[derive(Debug, Default)]
struct Well {
    facts: Vec<Entry>,
    /// 第一条是深度。
    curves: Vec<Entry>,
    /// 每条曲线一串数，没有测到的是 NaN。
    data: Vec<Vec<f32>>,
    depth: Vec<f64>,
    short: bool,
}

fn read(text: &str) -> Option<Well> {
    let mut w = Well::default();
    let (mut wrap, mut none, mut old, mut mark) = (false, -999.25, false, ' ');
    let mut part = ' ';
    let mut left: Vec<f64> = Vec::new();
    for l in text.lines() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(n) = l.strip_prefix('~') {
            let n = n.to_uppercase();
            let n = n.split('|').next().unwrap_or("").trim();
            part = match n.chars().next().unwrap_or(' ') {
                // 3.0 的数据可以有好几组，只看测井的那一组。
                'L' if n.starts_with("LOG_DATA") && w.depth.is_empty() => 'A',
                'L' if n.starts_with("LOG_DEF") => 'C',
                'L' if n.starts_with("LOG_PAR") => 'P',
                c @ ('V' | 'W' | 'C' | 'P') if !n.contains("_DATA") => c,
                'A' if w.depth.is_empty() => 'A',
                _ => ' ',
            };
            continue;
        }
        match part {
            'V' => {
                let Some(e) = entry(l) else { continue };
                match &*e.name.to_uppercase() {
                    "WRAP" => wrap = e.value.to_uppercase().starts_with('Y'),
                    "VERS" => old = e.value.starts_with("1."),
                    "DLM" => {
                        mark = match &*e.value.to_uppercase() {
                            "COMMA" => ',',
                            "TAB" => '\t',
                            _ => ' ',
                        }
                    }
                    _ => {}
                }
            }
            'W' | 'P' => {
                let Some(mut e) = entry(l) else { continue };
                let name = e.name.to_uppercase();
                let range = matches!(&*name, "STRT" | "STOP" | "STEP" | "NULL");
                // 1.2 版里值和说明是反过来写的。
                if old && part == 'W' && !range {
                    std::mem::swap(&mut e.value, &mut e.note);
                }
                if name == "NULL" {
                    none = e.value.parse().unwrap_or(none);
                } else if !e.value.is_empty() {
                    w.facts.push(e);
                }
            }
            'C' => w.curves.extend(entry(l)),
            'A' => {
                let n = w.curves.len();
                if n < 2 {
                    return None;
                }
                w.data.resize(n - 1, Vec::new());
                let value = |s: &str| -> f64 {
                    let v = s.trim().parse::<f64>().unwrap_or(f64::NAN);
                    if (v - none).abs() < 1e-6 { f64::NAN } else { v }
                };
                if mark == ' ' {
                    left.extend(l.split_whitespace().map(value));
                } else {
                    left.extend(l.split(mark).map(value));
                }
                // 一行写不下、折了行的，凑够一组才算；不折行的，少了的当作没有测。
                if !wrap {
                    left.resize(n, f64::NAN);
                }
                while left.len() >= n {
                    let row: Vec<f64> = left.drain(..n).collect();
                    if row[0].is_finite() {
                        w.depth.push(row[0]);
                        for (c, v) in w.data.iter_mut().zip(&row[1..]) {
                            c.push(*v as f32);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    w.short = !left.is_empty();
    if w.curves.len() < 2 || w.depth.is_empty() {
        return None;
    }
    if w.depth.first() > w.depth.last() {
        w.depth.reverse();
        w.data.iter_mut().for_each(|c| c.reverse());
    }
    // 深浅交错的画不成一条线，照深度排好。
    if w.depth.windows(2).any(|d| d[0] > d[1]) {
        let mut order: Vec<usize> = (0..w.depth.len()).collect();
        order.sort_by(|a, b| w.depth[*a].total_cmp(&w.depth[*b]));
        w.depth = order.iter().map(|i| w.depth[*i]).collect();
        for c in &mut w.data {
            *c = order.iter().map(|i| c[*i]).collect();
        }
    }
    Some(w)
}

/// 从一头到另一头的直线。
fn line(x: f32, y: f32, to: f32, down: f32, width: f32, color: Rgba) -> Mark {
    crate::page::line((x, y), (to, down), width, &[], color)
}

/// 一条曲线左右两端是多少。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    low: f64,
    high: f64,
    log: bool,
}

impl Range {
    fn of(c: &Entry, data: &[f32]) -> Option<Range> {
        let mut own: Vec<f32> = data.iter().copied().filter(|v| v.is_finite()).collect();
        if own.is_empty() {
            return None;
        }
        own.sort_by(f32::total_cmp);
        // 头尾各去掉一点：几个坏的数不该把整条曲线压扁。
        let skip = own.len() / 200;
        let (a, b) = (own[skip], own[own.len() - 1 - skip]);
        let (a, b) = (f64::from(a), f64::from(b));
        let unit = c.unit.to_uppercase().replace(['.', '-', '/'], "");
        let wide = matches!(&*unit, "OHMM" | "OHM" | "OHMS" | "MD" | "MDARCY" | "MSM");
        if wide && a > 0.0 && b / a > 20.0 {
            return Some(Range {
                low: 10f64.powf(a.log10().floor()),
                high: 10f64.powf(b.log10().ceil()),
                log: true,
            });
        }
        let step = round((b - a).max(b.abs() * 1e-3).max(1e-9) / 5.0);
        Some(Range {
            low: (a / step).floor() * step,
            high: ((b / step).ceil() * step).max((a / step).floor() * step + step),
            log: false,
        })
    }

    /// 在这一栏的哪儿，0 到 1；超出去的停在边上。
    fn place(&self, v: f64) -> f64 {
        let at = match self.log {
            true => (v.max(self.low) / self.low).log10() / (self.high / self.low).log10(),
            false => (v - self.low) / (self.high - self.low),
        };
        at.clamp(0.0, 1.0)
    }

    fn rules(&self) -> Vec<f64> {
        if self.log {
            let n = (self.high / self.low).log10().round() as i32;
            return (1..n).map(|k| self.low * 10f64.powi(k)).collect();
        }
        (1..4)
            .map(|k| self.low + (self.high - self.low) * f64::from(k) / 4.0)
            .collect()
    }
}

struct Log {
    well: Well,
    name: String,
    /// 画得出来的曲线：第几条、多宽的刻度。
    tracks: Vec<(usize, Range)>,
    /// 一页多深；从哪儿起，分几段。
    span: f64,
    from: f64,
    parts: u32,
}

impl Log {
    fn new(well: Well) -> Option<Log> {
        let all = well.curves[1..].iter().zip(&well.data).enumerate();
        let tracks: Vec<_> = all
            .filter_map(|(i, (c, d))| Some((i, Range::of(c, d)?)))
            .collect();
        if tracks.is_empty() {
            return None;
        }
        let (a, b) = (*well.depth.first()?, *well.depth.last()?);
        // 差不多 1:500；英尺也一样，数字大三倍。
        let feet = well.curves[0].unit.to_uppercase().starts_with('F');
        let mut span = if feet { 500.0 } else { 150.0 };
        let long = b - a;
        if long / span > 400.0 {
            span = round(long / 400.0);
        }
        if long <= span * 1.5 {
            span = long.max(1e-6);
        }
        let from = if span == long {
            a
        } else {
            (a / span).floor() * span
        };
        let parts = (((b - from) / span) - 1e-9).ceil().max(1.0) as u32;
        let own = |k: &str| {
            let e = well.facts.iter().find(|e| e.name.eq_ignore_ascii_case(k));
            e.map(|e| e.value.clone()).filter(|v| !v.is_empty())
        };
        let name = own("WELL").or_else(|| own("UWI")).unwrap_or_default();
        Some(Log {
            well,
            name,
            tracks,
            span,
            from,
            parts,
        })
    }

    /// 每组曲线的页数：分了段的，前面有一页从头到尾的。
    fn each(&self) -> u32 {
        self.parts + u32::from(self.parts > 1)
    }

    /// 第几组，从多深到多深。
    fn part(&self, n: u32) -> (usize, f64, f64) {
        let (group, k) = (n / self.each(), n % self.each());
        let all = self.from + f64::from(self.parts) * self.span;
        let whole = self.parts > 1 && k == 0;
        let k = f64::from(k.saturating_sub(u32::from(self.parts > 1)));
        let (a, b) = match whole {
            true => (self.from, all),
            false => (self.from + k * self.span, self.from + (k + 1.0) * self.span),
        };
        (group as usize, a, b)
    }

    fn group(&self, g: usize) -> &[(usize, Range)] {
        let from = (g * BESIDE).min(self.tracks.len());
        &self.tracks[from..(from + BESIDE).min(self.tracks.len())]
    }

    fn unit(&self) -> &str {
        &self.well.curves[0].unit
    }

    fn reach(&self, a: f64, b: f64) -> String {
        format!("{}–{} {}", number(a), number(b), self.unit().to_lowercase())
    }
}

/// 不带多余的零。
fn number(v: f64) -> String {
    let digits = match v.abs() {
        v if v >= 100.0 || v == 0.0 => 1,
        v if v >= 1.0 => 2,
        _ => 4,
    };
    let s = format!("{v:.digits$}");
    match s.contains('.') {
        true => s.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => s,
    }
}

impl Pages for Log {
    fn count(&self) -> u32 {
        self.each() * self.tracks.len().div_ceil(BESIDE) as u32
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let k = self.group(self.part(n).0).len();
        // 只有一两条的，也留出写得下标题的宽度。
        let wide = (SCALE + TRACK * k as f32).max(SCALE + TRACK * 3.0);
        (wide + EDGE * 2.0, HEAD + TALL + EDGE * 2.0)
    }

    fn draw(&self, n: u32, _: &CancelToken) -> Result<Sheet> {
        let (group, a, b) = self.part(n);
        let own = self.group(group);
        let mut s = Sheet {
            size: self.size(n),
            back: [255, 255, 255, 255],
            marks: Vec::new(),
        };
        let top = EDGE + HEAD;
        let y = |d: f64| top + ((d - a) / (b - a)) as f32 * TALL;
        let title = Look::new(11.0).color(INK);
        let title = Look {
            weight: 600.0,
            ..title
        };
        let small = Look::new(8.0).color(SOFT);
        let room = s.size.0 - EDGE * 2.0;
        let left = EDGE + SCALE;
        let right = left + TRACK * own.len() as f32;
        let words = [&*self.name, &self.reach(a, b)].map(str::to_owned);
        let words: Vec<String> = words.into_iter().filter(|w| !w.is_empty()).collect();
        write(
            &mut s,
            &words.join("  "),
            &title,
            (EDGE, EDGE + 12.0),
            Side::Left,
            room,
        );
        // 横线：每一大格写上深度。
        let step = round((b - a) / 10.0);
        let mut d = (a / step - 1e-9).ceil() * step;
        while d <= b + step * 1e-6 {
            s.marks.push(line(left, y(d), right, y(d), 0.7, RULE));
            write(
                &mut s,
                &number(d),
                &small,
                (EDGE, y(d) + 3.0),
                Side::Left,
                SCALE - 6.0,
            );
            d += step;
        }
        let first = self
            .well
            .depth
            .partition_point(|d| *d < a)
            .saturating_sub(1);
        let last = self.well.depth.partition_point(|d| *d <= b) + 1;
        let rows = first..last.min(self.well.depth.len());
        for (k, (i, range)) in own.iter().enumerate() {
            let x = left + TRACK * k as f32;
            let color = COLORS[(group * BESIDE + k) % COLORS.len()];
            let c = &self.well.curves[i + 1];
            for r in range.rules() {
                let x = x + range.place(r) as f32 * TRACK;
                s.marks.push(line(x, top, x, top + TALL, 0.5, RULE));
            }
            for x in [x, x + TRACK] {
                s.marks.push(line(x, top - 40.0, x, top + TALL, 0.8, SOFT));
            }
            let name = Look {
                weight: 600.0,
                ..Look::new(9.0).color(color)
            };
            let mid = x + TRACK / 2.0;
            write(
                &mut s,
                &c.name,
                &name,
                (mid, top - 30.0),
                Side::Middle,
                TRACK - 8.0,
            );
            let unit = if range.log {
                [&*c.unit, t!("对数")].join("  ")
            } else {
                c.unit.clone()
            };
            write(
                &mut s,
                unit.trim(),
                &small,
                (mid, top - 18.0),
                Side::Middle,
                TRACK - 8.0,
            );
            s.marks.push(line(
                x + 4.0,
                top - 14.0,
                x + TRACK - 4.0,
                top - 14.0,
                1.2,
                color,
            ));
            write(
                &mut s,
                &number(range.low),
                &small,
                (x + 4.0, top - 4.0),
                Side::Left,
                56.0,
            );
            let end = number(range.high);
            let wide = crate::typeset::setter().plain(&end, &small).width;
            write(
                &mut s,
                &end,
                &small,
                (x + TRACK - 4.0 - wide, top - 4.0),
                Side::Left,
                56.0,
            );
            let mut run: Vec<(f32, f32)> = Vec::new();
            let mut lines = Vec::new();
            // 一格里很多个数的，只画最左和最右。
            let many = rows.len().div_ceil(CELLS).max(1);
            let data = &self.well.data[*i];
            for from in rows.clone().step_by(many) {
                let to = (from + many).min(rows.end);
                let part = data[from..to].iter().copied().filter(|v| v.is_finite());
                let ends = part.fold(None, |m: Option<(f32, f32)>, v| {
                    Some(m.map_or((v, v), |(l, h)| (l.min(v), h.max(v))))
                });
                let Some((low, high)) = ends else {
                    lines.push(std::mem::take(&mut run));
                    continue;
                };
                let at = y(self.well.depth[(from + to - 1) / 2]).clamp(top, top + TALL);
                let place = |v: f32| x + range.place(f64::from(v)) as f32 * TRACK;
                run.push((place(low), at));
                if high > low {
                    run.push((place(high), at));
                }
            }
            lines.push(run);
            for l in lines {
                match l[..] {
                    [(px, py)] => s.marks.push(line(px - 0.6, py, px + 0.6, py, 1.2, color)),
                    _ => s.marks.extend(curve(l.into_iter(), 1.0, color)),
                }
            }
        }
        for y in [top, top + TALL] {
            s.marks.push(line(left, y, right, y, 0.8, SOFT));
        }
        Ok(s)
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        if self.count() < 2 {
            return Vec::new();
        }
        let several = self.tracks.len() > BESIDE;
        (0..self.count())
            .map(|n| {
                let (group, a, b) = self.part(n);
                let names = self.group(group).iter();
                let names: Vec<&str> = names.map(|t| &*self.well.curves[t.0 + 1].name).collect();
                let first = n % self.each() == 0;
                let title = match several && first {
                    true => names.join(" "),
                    false => self.reach(a, b),
                };
                ContentsEntry {
                    title: title.into(),
                    depth: u32::from(several && !first),
                    page: Some(n),
                }
            })
            .collect()
    }

    fn name(&self, n: u32) -> Option<String> {
        let (_, a, b) = self.part(n);
        Some(self.reach(a, b))
    }

    fn describe(&self) -> String {
        tf!("测井记录，{n} 条曲线", n = self.tracks.len())
    }

    fn torn(&self) -> Vec<String> {
        let short = self.well.short;
        short
            .then(|| crate::torn().to_owned())
            .into_iter()
            .collect()
    }
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let text = crate::mail::plain_text(source.bytes());
    let Some(log) = read(&text).and_then(Log::new) else {
        return Some(Err(crate::told(t!("文件中没有测井数据"))));
    };
    let rows = log.well.facts.iter().map(|e| {
        let name = if e.note.is_empty() { &e.name } else { &e.note };
        (
            name.clone(),
            format!("{} {}", e.value, e.unit).trim().to_owned(),
        )
    });
    let rows = rows.collect();
    facts::put(
        source,
        Facts {
            title: t!("井").to_owned(),
            rows,
        },
    );
    Some(session(Arc::new(log), Arc::clone(source), Format::Jcamp))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAS: &str = "~VERSION INFORMATION\n VERS.   2.0 : CWLS LOG ASCII STANDARD\n WRAP.   NO : ONE LINE\n\
~WELL INFORMATION\n#MNEM.UNIT DATA : DESCRIPTION\n STRT.M  1670.0000 : START\n STOP.M 1669.0 :\n STEP.M -0.25:\n NULL. -999.25 :\n\
 COMP. 某某石油公司 : COMPANY\n WELL. 甲 12-3 : WELL\n DATE. 13:20:05 : TIME\n\
~CURVE INFORMATION\n DEPT.M : 1 DEPTH\n DT.US/M 60 520 32 00 : 2 SONIC\n ILD.OHMM : 3 RESISTIVITY\n VOID.V/V : 4 NOTHING\n\
~PARAMETER INFORMATION\n MUD.  GEL CHEM : MUD TYPE\n~Other\n free text\n\
~A  DEPTH  DT  ILD\n1670.000 123.450 0.2 -999.25\n1669.750 125.45 110.2 -999.25\n1669.5 -999.25 20 -999.25\n1669.25 120 5\n1669.0 121 7 -999.25\n";

    #[test]
    fn version_two() {
        assert!(is(LAS.as_bytes()));
        assert!(!is(b"LASF\x01\x02"));
        let w = read(LAS).unwrap();
        assert_eq!(w.depth, [1669.0, 1669.25, 1669.5, 1669.75, 1670.0]);
        assert_eq!(w.data[0][..2], [121.0, 120.0]);
        assert!(w.data[0][2].is_nan());
        assert_eq!(w.data[1], [7.0, 5.0, 20.0, 110.2, 0.2]);
        let at = |k: &str| w.facts.iter().find(|e| e.name == k).unwrap().value.clone();
        assert_eq!(
            (&*at("WELL"), &*at("DATE"), &*at("MUD")),
            ("甲 12-3", "13:20:05", "GEL CHEM")
        );
        assert_eq!(w.curves[1].unit, "US/M");
        let log = Log::new(w).unwrap();
        // 什么也没测到的一条不画。
        assert_eq!(log.tracks.len(), 2);
        assert_eq!(log.count(), 1);
        assert_eq!(
            log.tracks[1].1,
            Range {
                low: 0.1,
                high: 1000.0,
                log: true
            }
        );
        let s = log.draw(0, &CancelToken::default()).unwrap();
        assert!(s.marks.len() > 20);
        assert_eq!(log.name(0).unwrap(), "1669–1670 m");
    }

    #[test]
    fn wrapped_old_and_new() {
        let old = "~V\nVERS. 1.2: x\nWRAP. YES: y\n~W\nWELL. WELL: ANY 1\nNULL. -9 : z\n~C\nDEPT.FT : \nA. :\nB. :\n~A\n1\n2 3\n2\n-9\n5\n3\n1";
        let w = read(old).unwrap();
        assert_eq!(w.facts[0].value, "ANY 1");
        assert_eq!(w.depth, [1.0, 2.0]);
        assert_eq!(w.data[1], [3.0, 5.0]);
        assert!(w.short && w.data[0][1].is_nan());
        let new = "~Version\nVERS. 3.0 :\nWRAP. NO :\nDLM. COMMA :\n~Well\n~Log_Parameter\n~Log_Definition\nDEPT.M : {F}\nGR.API : {F}\n~Log_Data | Log_Definition\n1.0,50\n1.5,\n2.0,70\n~Core_Data[1] | Core_Definition\n9,9\n";
        let w = read(new).unwrap();
        assert_eq!(w.depth, [1.0, 1.5, 2.0]);
        assert!(w.data[0][1].is_nan());
        assert!(read("~V\n~A\n1 2").is_none());
    }

    #[test]
    fn long_wells_are_split() {
        let mut text = "~V\nVERS. 2.0:\n~C\nDEPT.M:\n".to_owned();
        for i in 0..8 {
            text += &format!("C{i}.API:\n");
        }
        text += "~A\n";
        for d in 0..4000 {
            text += &format!("{}", 100.0 + f64::from(d) * 0.25);
            for i in 0..8 {
                text += &format!(" {}", (d * (i + 1)) % 97);
            }
            text.push('\n');
        }
        let log = Log::new(read(&text).unwrap()).unwrap();
        // 0–150……1050–1200 共八段，外加一页从头到尾的；八条曲线分成两组。
        assert_eq!((log.parts, log.count()), (8, 18));
        assert_eq!(&*log.contents()[9].title, "C6 C7");
        assert_eq!(log.name(1).unwrap(), "0–150 m");
        for n in [0, 1, 17] {
            assert!(
                !log.draw(n, &CancelToken::default())
                    .unwrap()
                    .marks
                    .is_empty()
            );
        }
    }
}
