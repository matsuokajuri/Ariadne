//! 测井记录（LAS 1.2、2.0、3.0）：深度从上往下，每条曲线一栏，栏头写着名称、单位和左右两端是多少。
//! 电阻率、渗透率这样相差几十倍的，横向用对数。3.0 里的岩心、分层、射孔这些列成表，接在后面。
//! 和激光点云（也叫 `.las`）没有关系。

mod list;
mod read;

use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, Format, Result, Session};

use super::strip::round;
use super::{INK, RULE, SOFT, Side, curve, write};
use crate::facts::{self, Facts};
use crate::page::{Mark, Pages, Rgba, Sheet, session};
use crate::typeset::Look;
use read::{Entry, Group, read};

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

/// 有的软件存成 UTF-16。
fn text(b: &[u8]) -> String {
    let wide = b[..b.len().min(64)].contains(&0);
    let own = wide.then(|| crate::text_of(b.to_vec())).flatten();
    own.unwrap_or_else(|| crate::mail::plain_text(b))
}

pub fn is(b: &[u8]) -> bool {
    if b.starts_with(b"LASF") {
        return false;
    }
    let head = text(&b[..b.len().min(4096)]).to_uppercase();
    let first = head
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim());
    let mut first = first.filter(|l| !l.is_empty() && !l.starts_with('#'));
    first.next().is_some_and(|l| {
        let own = l.strip_prefix('~').and_then(|l| l.chars().next());
        own.is_some_and(|c| "VWCPA".contains(c))
    })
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

/// 一栏里画什么。
#[derive(Debug, PartialEq)]
enum Track {
    Line(Range),
    /// 写着文字的（岩性）。
    Words,
}

struct Log {
    own: Group,
    name: String,
    /// 画得出来的曲线：第几条、多宽的刻度。
    tracks: Vec<(usize, Track)>,
    /// 一页多深；从哪儿起，分几段。
    span: f64,
    from: f64,
    parts: u32,
}

impl Log {
    fn new(own: Group, name: String) -> Option<Log> {
        let all = own.data.iter().enumerate();
        let tracks: Vec<_> = all
            .filter_map(|(i, d)| {
                let line = Range::of(&own.curves[i + 1], d).map(Track::Line);
                let words = || (!own.words[i].is_empty()).then_some(Track::Words);
                Some((i, line.or_else(words)?))
            })
            .collect();
        if tracks.is_empty() {
            return None;
        }
        let (a, b) = (*own.depth.first()?, *own.depth.last()?);
        // 差不多 1:500；英尺也一样，数字大三倍。
        let feet = own.curves[0].unit.to_uppercase().starts_with('F');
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
        Some(Log {
            own,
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

    fn group(&self, g: usize) -> &[(usize, Track)] {
        let from = (g * BESIDE).min(self.tracks.len());
        &self.tracks[from..(from + BESIDE).min(self.tracks.len())]
    }

    fn unit(&self) -> &str {
        &self.own.curves[0].unit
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
        let mut lines = 40;
        while d <= b + step * 1e-6 && lines > 0 {
            lines -= 1;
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
        let first = self.own.depth.partition_point(|d| *d < a).saturating_sub(1);
        let last = self.own.depth.partition_point(|d| *d <= b) + 1;
        let rows = first..last.min(self.own.depth.len());
        for (k, (i, track)) in own.iter().enumerate() {
            let x = left + TRACK * k as f32;
            let color = COLORS[(group * BESIDE + k) % COLORS.len()];
            let c = &self.own.curves[i + 1];
            if let Track::Line(range) = track {
                for r in range.rules() {
                    let x = x + range.place(r) as f32 * TRACK;
                    s.marks.push(line(x, top, x, top + TALL, 0.5, RULE));
                }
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
            let unit = if matches!(track, Track::Line(r) if r.log) {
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
            let range = match track {
                Track::Line(r) => r,
                Track::Words => {
                    let mut last = f32::MIN;
                    for (d, t) in self.own.words[*i].iter().filter(|w| w.0 >= a && w.0 <= b) {
                        // 挨得太近的，写不下。
                        let at = y(*d) + 3.0;
                        if at - last < 10.0 {
                            continue;
                        }
                        last = at;
                        let look = Look::new(8.0).color(INK);
                        write(&mut s, t, &look, (x + 5.0, at), Side::Left, TRACK - 10.0);
                    }
                    continue;
                }
            };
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
            let data = &self.own.data[*i];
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
                let at = y(self.own.depth[(from + to - 1) / 2]).clamp(top, top + TALL);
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
                let names: Vec<&str> = names.map(|t| &*self.own.curves[t.0 + 1].name).collect();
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
        let short = self.own.short;
        short
            .then(|| crate::ended().to_owned())
            .into_iter()
            .collect()
    }
}

/// 一口井的几组数据，一组接着一组。
struct Whole {
    parts: Vec<(String, Box<dyn Pages>)>,
}

impl Whole {
    /// 第几页是哪一组的第几页。
    fn at(&self, mut n: u32) -> (&dyn Pages, u32) {
        for (_, p) in &self.parts {
            if n < p.count() {
                return (&**p, n);
            }
            n -= p.count();
        }
        let last = &*self.parts[self.parts.len() - 1].1;
        (last, last.count() - 1)
    }
}

impl Pages for Whole {
    fn count(&self) -> u32 {
        self.parts.iter().map(|p| p.1.count()).sum()
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let (p, n) = self.at(n);
        p.size(n)
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let (p, n) = self.at(n);
        p.draw(n, cancel)
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        let (mut from, mut all) = (0, Vec::new());
        for (name, p) in &self.parts {
            if !name.is_empty() {
                all.push(ContentsEntry {
                    title: name.as_str().into(),
                    depth: 0,
                    page: Some(from),
                });
            }
            all.extend(p.contents().into_iter().map(|mut e| {
                e.depth += u32::from(!name.is_empty());
                e.page = e.page.map(|n| n + from);
                e
            }));
            from += p.count();
        }
        all
    }

    fn name(&self, n: u32) -> Option<String> {
        let (p, n) = self.at(n);
        p.name(n)
    }

    fn describe(&self) -> String {
        self.parts[0].1.describe()
    }

    fn torn(&self) -> Vec<String> {
        let mut all: Vec<String> = self.parts.iter().flat_map(|p| p.1.torn()).collect();
        all.dedup();
        all
    }
}

/// 画得成曲线的画曲线，别的列成表。
fn whole(groups: Vec<Group>, name: &str) -> Option<Whole> {
    let mut parts: Vec<(String, Box<dyn Pages>)> = Vec::new();
    for g in groups {
        let own = list::title(&g.name);
        let full = [name, "  ", &own].concat().trim().to_owned();
        if g.name.is_empty() || g.is_run() {
            parts.extend(Log::new(g, full).map(|l| (own, Box::new(l) as _)));
        } else {
            parts.extend(list::List::new(g).map(|l| (own, Box::new(l) as _)));
        }
    }
    (!parts.is_empty()).then_some(Whole { parts })
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let empty = || Some(Err(crate::told(t!("文件中没有测井数据"))));
    let Some(well) = read(&text(source.bytes())) else {
        return empty();
    };
    let own = |k: &str| {
        let e = well.facts.iter().find(|e| e.name.eq_ignore_ascii_case(k));
        e.map(|e| e.value.clone()).filter(|v| !v.is_empty())
    };
    let name = own("WELL").or_else(|| own("UWI")).unwrap_or_default();
    let Some(log) = whole(well.groups, &name) else {
        return empty();
    };
    let rows = well.facts.iter().map(|e| {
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
        let all = read(LAS).unwrap();
        let w = &all.groups[0];
        assert_eq!(w.depth, [1669.0, 1669.25, 1669.5, 1669.75, 1670.0]);
        assert_eq!(w.data[0][..2], [121.0, 120.0]);
        assert!(w.data[0][2].is_nan());
        assert_eq!(w.data[1], [7.0, 5.0, 20.0, 110.2, 0.2]);
        let at = |k: &str| {
            all.facts
                .iter()
                .find(|e| e.name == k)
                .unwrap()
                .value
                .clone()
        };
        assert_eq!(
            (&*at("WELL"), &*at("DATE"), &*at("MUD")),
            ("甲 12-3", "13:20:05", "GEL CHEM")
        );
        assert_eq!(w.curves[1].unit, "US/M");
        let own = all.groups.into_iter().next().unwrap();
        let log = Log::new(own, String::new()).unwrap();
        // 什么也没测到的一条不画。
        assert_eq!(log.tracks.len(), 2);
        assert_eq!(log.count(), 1);
        assert_eq!(
            log.tracks[1].1,
            Track::Line(Range {
                low: 0.1,
                high: 1000.0,
                log: true
            })
        );
        let s = log.draw(0, &CancelToken::default()).unwrap();
        assert!(s.marks.len() > 20);
        assert_eq!(log.name(0).unwrap(), "1669–1670 m");
    }

    #[test]
    fn wrapped_old_and_new() {
        let old = "~V\nVERS. 1.2: x\nWRAP. YES: y\n~W\nWELL. WELL: ANY 1\nNULL. -9 : z\n~C\nDEPT.FT : \nA. :\nB. :\n~A\n1\n2 3\n2\n-9\n5\n3\n1";
        let all = read(old).unwrap();
        assert_eq!(all.facts[0].value, "ANY 1");
        let w = &all.groups[0];
        assert_eq!(w.depth, [1.0, 2.0]);
        assert_eq!(w.data[1], [3.0, 5.0]);
        assert!(w.short && w.data[0][1].is_nan());
        let new = "~Version\nVERS. 3.0 :\nWRAP. NO :\nDLM. COMMA :\n~Well\n~Log_Parameter\n~Log_Definition\nDEPT.M : {F}\nGR.API : {F}\n~Log_Data | Log_Definition\n1.0,50\n1.5,\n2.0,70\n~Core_Data[1] | Core_Definition\n9,9\n";
        let w = &read(new).unwrap().groups[0];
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
        let own = read(&text).unwrap().groups.remove(0);
        let log = Log::new(own, String::new()).unwrap();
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

    #[test]
    fn groups_of_version_three() {
        let mut text = "~Version\nVERS. 3.0 :\nWRAP. NO :\nDLM. COMMA :\n~Well\nWELL. 甲 :\n\
~Drilling_Definition\nDEPT.ft : {F}\nROP.ft/hr : {F}\n~Drilling_Data | Drilling_Definition\n"
            .to_owned();
        for i in 0..30 {
            text += &format!("{},{}\n", 300 + i, i % 7);
        }
        text += "~Core_Definition\nCORET.M : {F}\nCDES. : {S}\n~Core_Data[1] | Core_Definition\n\
545.5,砂岩\n551.2,-999.25\n~Core_Data[2] | Core_Definition\n655.5,\"泥岩, \"\n\
~Log_Definition\nDEPT.M : {F}\nGR.API : {F}\nLITH. : {S}\n~Log_Data | Log_Definition\n\
1.0,50,白云岩\n1.5,,白云岩\n2.0,70,石灰岩\n";
        let well = read(&text).unwrap();
        let names: Vec<&str> = well.groups.iter().map(|g| &*g.name).collect();
        assert_eq!(names, ["", "DRILLING", "CORE[1]", "CORE[2]"]);
        assert_eq!(
            well.groups[0].words[1],
            [(1.0, "白云岩".to_owned()), (2.0, "石灰岩".to_owned())]
        );
        assert!(well.groups[1].is_run() && !well.groups[2].is_run());
        assert_eq!(well.groups[2].rows[1], ["551.2", ""]);
        assert_eq!(well.groups[3].curves.len(), 2);
        let all = whole(well.groups, "甲").unwrap();
        assert_eq!(all.count(), 4);
        let titles: Vec<String> = all.contents().iter().map(|e| e.title.to_string()).collect();
        assert_eq!(titles, ["Drilling", "Core[1]", "Core[2]"]);
        for n in 0..4 {
            assert!(all.draw(n, &CancelToken::default()).unwrap().marks.len() > 5);
        }
    }

    #[test]
    fn odd_ones() {
        // 只有数据和栏名的；第一栏是时间的；数据那一节没有名字的。
        let bare = "~A  DEPTH  DT\n1670.0 123.4\n1669.5 -999.25\n";
        assert!(is(bare.as_bytes()));
        let w = read(bare).unwrap();
        assert_eq!(w.groups[0].curves[1].name, "DT");
        assert_eq!(w.groups[0].depth, [1669.5, 1670.0]);
        let timed = "~V\nVERS. 2.0:\n~C\nTIME.HHMMSS:\nDEPT.M:\nGR.GAPI:\n~   TIME DEPTH GR\n00:00:00 1500.2 126.5\n00:00:01 1500.3 127\n";
        let w = read(timed).unwrap();
        assert_eq!(w.groups[0].curves[0].name, "DEPT");
        assert_eq!(w.groups[0].data[1], [126.5, 127.0]);
        let wide: Vec<u8> = LAS.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(is(&wide));
        assert_eq!(read(&text(&wide)).unwrap().groups[0].depth.len(), 5);
    }
}
