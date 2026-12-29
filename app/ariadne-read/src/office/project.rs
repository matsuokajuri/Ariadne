//! Microsoft Project 的计划（`.mpp`，和拿来交换的 XML、MPX），和别家软件的（见 `plans`）：
//! 任务表和甘特图，另有任务的其他信息、资源各一份表。

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use ariadne_lang::Key;
use specular_core::Source;
use specular_decode::{DecodeError, Result, Session};
use specular_project::{Constraint, Duration, Error, Kind, LinkKind, Project, ResourceKind};
use specular_project::{Task, Time, Unit, Value, read_mpx, read_xml, sniff, sniff_xml};

use super::draw::r2;
use super::old::{rtf, xml_text};
use super::sheaf::{Lacks, Press, Sheaf, Sheet};
use super::xml::{El, Package, escape};
use crate::plain;

/// 甘特图一行多高、表头多高，磅。
const ROW: f64 = 17.0;
const HEAD: f64 = 32.0;
/// 一页放几行。
const ROWS: usize = 40;
const MARGIN: f64 = 18.0;
/// 页面上标题占的高度。
const TITLE: f64 = 40.0;
/// 所有页上一共画多少条连线；一条线经过几页就算几条。
const LINES: usize = 300_000;

/// Project 和 Primavera 写给别的软件看的 XML。
pub fn is_xml(b: &[u8]) -> bool {
    if !b.iter().take(64).any(|c| *c == b'<') {
        return false;
    }
    let head = xml_text(&b[..b.len().min(8192)]);
    sniff_xml(&head) || head.contains("<APIBusinessObjects")
}

/// 照文件的写法读：平常的 `.mpp`，和拿来交换的 XML、MPX。
fn read(source: &Arc<Source>) -> Option<specular_project::Result<Project>> {
    let b = source.bytes();
    if sniff(b) {
        Some(specular_project::open(b))
    } else if sniff_xml(&xml_text(&b[..b.len().min(8192)])) {
        Some(read_xml(&xml_text(b)))
    } else if b.starts_with(b"MPX") {
        let text = plain::source_file(source, false).ok()?;
        Some(read_mpx(&text.head_text(usize::MAX)))
    } else {
        super::plans::read(b, &|| {
            Some(
                plain::source_file(source, false)
                    .ok()?
                    .head_text(usize::MAX),
            )
        })
    }
}

/// 不是 Project 的文件返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let plan = read(source)?;
    let press = Press::start();
    let show = || {
        let plan = plan.map_err(why)?;
        let (sheets, crowded) = sheets(&plan);
        let sheaf = Sheaf {
            sheets,
            css: include_str!("project.css"),
            grow: true,
            ..Sheaf::default()
        };
        press.bind(source, sheaf, lacks(&plan, crowded))
    };
    Some(show())
}

fn why(e: Error) -> DecodeError {
    match e {
        Error::Protected => crate::told(t!("文件受密码保护，不支持显示")),
        Error::Unsupported => crate::told(t!("不支持 Project 98 之前的文件")),
        e => DecodeError::Malformed(e.to_string()),
    }
}

/// `crowded`：连线太多，没有画全。
fn lacks(p: &Project, crowded: bool) -> Lacks {
    let m = &p.missing;
    let mut told = Vec::new();
    if m.end {
        told.push(t!("文件不完整，末尾数据缺失").into());
    }
    if m.tasks > 0 {
        told.push(tf!("{n} 个任务的数据损坏，未显示", n = m.tasks));
    }
    let rest = m.links + m.resources + m.assignments + m.values;
    if rest > 0 {
        told.push(tf!("已跳过 {n} 处损坏的数据", n = rest));
    }
    if crowded {
        told.push(t!("任务关联过多，部分连线未显示").into());
    }
    let inside = p.tasks.iter().filter(|t| !t.subproject.is_empty()).count();
    if inside > 0 {
        told.push(tf!("{n} 个链接的子项目未加载", n = inside));
    }
    Lacks {
        told,
        ..Lacks::default()
    }
}

/// 日期和时间；`Time` 没有时区，照原样写。
fn when(t: Time) -> String {
    let ((y, m, d), (h, n)) = (t.date(), t.clock());
    format!("{y}-{m:02}-{d:02} {h:02}:{n:02}")
}

fn maybe(t: Option<Time>) -> String {
    t.map(when).unwrap_or_default()
}

/// 数最多两位小数，末尾的零不写。
fn plain(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    ariadne_lang::decimal(if s == "-0" { "0" } else { s })
}

fn long(d: Duration) -> String {
    let n = plain(d.value);
    let mut s = match d.unit {
        Unit::Minutes => tf!("{n} 分钟", n),
        Unit::Hours => tf!("{n} 小时", n),
        Unit::Days => tf!("{n} 天", n),
        Unit::Weeks => tf!("{n} 周", n),
        Unit::Months => tf!("{n} 个月", n),
        Unit::Years => tf!("{n} 个月", n = plain(d.value * 12.0)),
        Unit::Percent => format!("{n}%"),
    };
    if d.elapsed {
        s = tf!("{duration}（连续）", duration = s);
    }
    if d.estimated {
        s.push('?');
    }
    s
}

fn hours(v: f64) -> String {
    tf!("{n} 小时", n = plain(v))
}

fn money(p: &Project, v: f64) -> String {
    let c = &p.currency;
    let n = format!("{v:.*}", usize::from(c.digits));
    let gap = if c.space { " " } else { "" };
    if c.after {
        format!("{n}{gap}{}", c.symbol)
    } else {
        format!("{}{gap}{n}", c.symbol)
    }
}

/// 估计一段字有多宽，磅。
fn wide(s: &str) -> f64 {
    s.chars()
        .map(|c| if c.is_ascii() { 4.9 } else { 8.7 })
        .sum()
}

/// 前置任务：“3”“5SS+1 天”。
fn before(p: &Project) -> HashMap<i32, String> {
    let ids: HashMap<i32, &Task> = p.tasks.iter().map(|t| (t.uid, t)).collect();
    let mut all: HashMap<i32, Vec<(i32, String)>> = HashMap::new();
    for l in &p.links {
        let Some(&id) = ids.get(&l.from) else {
            continue;
        };
        let kind = match l.kind {
            LinkKind::FinishToFinish => "FF",
            LinkKind::FinishToStart => "FS",
            LinkKind::StartToFinish => "SF",
            LinkKind::StartToStart => "SS",
        };
        let plain = l.kind == LinkKind::FinishToStart && l.lag.value == 0.0;
        let (id, code) = (id.id, &id.code);
        let mut s = if code.is_empty() {
            id.to_string()
        } else {
            code.clone()
        };
        if !code.is_empty() && !(l.kind == LinkKind::FinishToStart && l.lag.value == 0.0) {
            s.push(' ');
        }
        if !plain {
            s.push_str(kind);
        }
        if l.lag.value != 0.0 {
            if l.lag.value > 0.0 {
                s.push('+');
            }
            s.push_str(&long(l.lag));
        }
        all.entry(l.to).or_default().push((id, s));
    }
    let join = |(to, mut v): (i32, Vec<(i32, String)>)| {
        v.sort_by_key(|x| x.0);
        let v: Vec<_> = v.into_iter().map(|x| x.1).collect();
        (to, v.join(", "))
    };
    all.into_iter().map(join).collect()
}

/// 每个任务由谁做：“王五[50%]”。
fn staff(p: &Project) -> HashMap<i32, String> {
    let who: HashMap<i32, _> = p.resources.iter().map(|r| (r.uid, r)).collect();
    let mut all: HashMap<i32, Vec<String>> = HashMap::new();
    for a in &p.assignments {
        let Some(r) = who.get(&a.resource) else {
            continue;
        };
        let n = match r.kind {
            ResourceKind::Work if a.units > 0.0 && (a.units - 1.0).abs() > 0.005 => {
                format!("[{}%]", plain(a.units * 100.0))
            }
            _ => String::new(),
        };
        let name = format!("{}{n}", r.name);
        all.entry(a.task).or_default().push(name);
    }
    all.into_iter().map(|(t, v)| (t, v.join(", "))).collect()
}

struct Column {
    name: Key,
    width: f64,
    right: bool,
    cells: Vec<String>,
}

/// 各页，以及连线有没有画不下的。
fn sheets(p: &Project) -> (Vec<Sheet>, bool) {
    let staff = staff(p);
    let (mut all, crowded) = gantt(p, &staff);
    all.extend(details(p));
    all.extend(resources(p));
    (all, crowded)
}

/// 页面上方的标题。
fn heading(p: &Project, what: &str) -> String {
    let mut about = Vec::new();
    about.extend(
        [&p.author, &p.company]
            .into_iter()
            .filter(|s| !s.is_empty())
            .cloned(),
    );
    if let (Some(a), Some(b)) = (p.start, p.finish) {
        about.push(format!("{} – {}", when(a), when(b)));
    }
    let name = if p.title.is_empty() { what } else { &p.title };
    format!(
        "<h1>{}</h1><p class=\"about\">{}</p>",
        escape(name),
        escape(&about.join("  ·  "))
    )
}

fn gantt(p: &Project, staff: &HashMap<i32, String>) -> (Vec<Sheet>, bool) {
    let before = before(p);
    let tasks = &p.tasks;
    let cells = |f: &dyn Fn(&Task) -> String| -> Vec<String> {
        let one = |t: &Task| if t.blank { String::new() } else { f(t) };
        tasks.iter().map(one).collect()
    };
    let text = |own: &str, or: String| if own.is_empty() { or } else { own.to_owned() };
    let of = |m: &HashMap<i32, String>, t: &Task| m.get(&t.uid).cloned().unwrap_or_default();
    let mut columns = vec![
        Column {
            name: key!("标识号"),
            width: 0.0,
            right: true,
            cells: tasks.iter().map(|t| t.id.to_string()).collect(),
        },
        Column {
            name: key!("任务名称"),
            width: 0.0,
            right: false,
            cells: cells(&|t| t.name.clone()),
        },
        Column {
            name: key!("工期"),
            width: 0.0,
            right: false,
            cells: cells(&|t| text(&t.duration_text, t.duration.map(long).unwrap_or_default())),
        },
        Column {
            name: key!("开始时间"),
            width: 0.0,
            right: false,
            cells: cells(&|t| text(&t.start_text, maybe(t.start))),
        },
        Column {
            name: key!("完成时间"),
            width: 0.0,
            right: false,
            cells: cells(&|t| text(&t.finish_text, maybe(t.finish))),
        },
    ];
    let some = |name, right, cells: Vec<String>| Column {
        name,
        width: 0.0,
        right,
        cells,
    };
    if tasks.iter().any(|t| !t.code.is_empty()) {
        columns.insert(1, some(key!("代码"), false, cells(&|t| t.code.clone())));
    }
    let names = columns.len() - 4;
    if tasks.iter().any(|t| t.percent > 0) {
        let done = cells(&|t| format!("{}%", t.percent));
        columns.push(some(key!("完成百分比"), true, done));
    }
    if !before.is_empty() {
        columns.push(some(key!("前置任务"), false, cells(&|t| of(&before, t))));
    }
    if !staff.is_empty() {
        columns.push(some(key!("资源名称"), false, cells(&|t| of(staff, t))));
    }
    for (i, c) in columns.iter_mut().enumerate() {
        let deep = |k: usize| if i == names { indent(&tasks[k]) } else { 0.0 };
        let long = c.cells.iter().enumerate().map(|(k, s)| wide(s) + deep(k));
        let most = if i == names { 420.0 } else { 260.0 };
        let long = long.fold(wide(c.name.text()) * 1.06, f64::max).min(most);
        c.width = (long * 1.04 + 10.0).ceil();
    }
    let left: f64 = columns.iter().map(|c| c.width).sum();
    let axis = Axis::new(p);
    let chart = Chart {
        plan: p,
        axis: &axis,
        staff,
        at: tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect(),
    };
    let links = chart.links();
    let mut room = LINES;
    let mut crowded = false;
    let mut out = Vec::new();
    let count = tasks.len().div_ceil(ROWS).max(1);
    for page in 0..count {
        let range = page * ROWS..((page + 1) * ROWS).min(tasks.len());
        let mut s = String::from("<div class=\"plan\">");
        s.push_str(&heading(p, t!("甘特图")));
        let _ = write!(
            s,
            "<div class=\"both\"><table class=\"rows\" style=\"width:{left}pt\"><colgroup>"
        );
        for c in &columns {
            let _ = write!(s, "<col style=\"width:{}pt\">", c.width);
        }
        s.push_str("</colgroup><thead><tr>");
        for c in &columns {
            let _ = write!(s, "<th>{}</th>", escape(c.name.text()));
        }
        s.push_str("</tr></thead><tbody>");
        for i in range.clone() {
            let t = &tasks[i];
            let class = match (t.inactive, t.summary) {
                (true, _) => " class=\"off\"",
                (_, true) => " class=\"sum\"",
                _ => "",
            };
            let _ = write!(s, "<tr{class}>");
            for (k, c) in columns.iter().enumerate() {
                let class = if c.right { " class=\"r\"" } else { "" };
                let deep = if k == names { indent(t) } else { 0.0 };
                let style = if deep > 0.0 {
                    format!(" style=\"padding-left:{}pt\"", r2(deep + 4.0))
                } else {
                    String::new()
                };
                let _ = write!(s, "<td{class}{style}>{}</td>", escape(&c.cells[i]));
            }
            s.push_str("</tr>");
        }
        s.push_str("</tbody></table>");
        let here = |l: &&Arrow| l.0 < range.end && l.1 >= range.start;
        let mut here = links.iter().filter(here);
        let shown: Vec<&Arrow> = here.by_ref().take(room).collect();
        room -= shown.len();
        crowded |= here.next().is_some();
        s.push_str(&chart.draw(range.clone(), &shown));
        s.push_str("</div></div>");
        let mut over = Vec::new();
        if page == 0 {
            over.push((t!("甘特图").to_owned(), 0));
        }
        let parts = tasks[range.clone()].iter().filter(|t| t.summary);
        over.extend(parts.map(|t| (t.name.clone(), t.level.min(8) as u8)));
        out.push(Sheet {
            title: String::new(),
            depth: 0,
            over,
            html: s,
            size: (
                left + axis.width + MARGIN * 2.0,
                TITLE + HEAD + ROW * range.len() as f64 + MARGIN * 2.0,
            ),
        });
    }
    (out, crowded)
}

fn indent(t: &Task) -> f64 {
    f64::from(t.level.saturating_sub(1).min(20)) * 10.0
}

/// 时间轴一格是多久。
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Hours,
    Day,
    Week,
    Month,
    Quarter,
    /// 几年。
    Years(i32),
}

/// 时间轴：从哪天起，一天多宽。
struct Axis {
    first: i32,
    last: i32,
    day: f64,
    step: Step,
    width: f64,
}

impl Axis {
    fn new(p: &Project) -> Axis {
        let all = p.tasks.iter();
        let days = all.flat_map(|t| [t.start, t.finish, t.deadline].into_iter().flatten());
        let days: Vec<i32> = days.chain(p.start).map(Time::day).collect();
        let from = days.iter().min().copied().unwrap_or(15_000);
        let to = days.iter().max().copied().unwrap_or(from);
        let long = f64::from(to - from + 1);
        let day = if long <= 4.0 {
            240.0
        } else {
            (1100.0 / long).min(24.0)
        };
        let step = match day {
            d if d >= 100.0 => Step::Hours,
            d if d >= 12.0 => Step::Day,
            d if d >= 3.0 => Step::Week,
            d if d >= 0.6 => Step::Month,
            d if d >= 0.2 => Step::Quarter,
            d => Step::Years((22.0 / (d * 365.0)).ceil().max(1.0) as i32),
        };
        // 两头留一点，条旁边还要写字。
        let edge = (18.0 / day).ceil().min(30.0) as i32;
        let first = from - edge;
        let names = p.assignments.is_empty();
        let room = if names { 60.0 } else { 150.0 };
        let last = to + (room / day).ceil() as i32;
        let mut axis = Axis {
            first,
            last,
            day,
            step,
            width: 0.0,
        };
        if step == Step::Week {
            // 从星期一起。
            axis.first -= (specular_project::weekday(first) as i32 + 6) % 7;
        }
        axis.width = f64::from(axis.last - axis.first + 1) * day;
        axis
    }

    fn x(&self, t: Time) -> f64 {
        (t.days() - f64::from(self.first)) * self.day
    }

    fn at(&self, day: i32) -> f64 {
        f64::from(day - self.first) * self.day
    }

    /// 上下两行刻度：从哪里起、写什么。
    fn ticks(&self) -> [Vec<(f64, String)>; 2] {
        let mut big = Vec::new();
        let mut small = Vec::new();
        for d in self.first..=self.last {
            let (y, m, n) = specular_project::date(d);
            let begin = d == self.first;
            let x = self.at(d);
            let month = || format!("{y}-{m:02}");
            match self.step {
                Step::Hours => {
                    big.push((x, format!("{y}-{m:02}-{n:02}")));
                    let hour = |h: i32| (x + self.day * f64::from(h) / 24.0, format!("{h:02}"));
                    small.extend((0..24).step_by(3).map(hour));
                }
                Step::Day | Step::Week => {
                    if n == 1 || begin {
                        big.push((x, month()));
                    }
                    if self.step == Step::Day {
                        small.push((x, n.to_string()));
                    } else if (d - self.first) % 7 == 0 {
                        small.push((x, format!("{m:02}-{n:02}")));
                    }
                }
                Step::Month | Step::Quarter => {
                    if (m, n) == (1, 1) || begin {
                        big.push((x, y.to_string()));
                    }
                    let first = n == 1 && (self.step == Step::Month || m % 3 == 1);
                    if first && self.step == Step::Month {
                        small.push((x, m.to_string()));
                    } else if first {
                        small.push((x, format!("Q{}", m / 3 + 1)));
                    }
                }
                Step::Years(every) => {
                    if (m, n) == (1, 1) && y % every == 0 {
                        small.push((x, y.to_string()));
                    }
                }
            }
        }
        // 头一段太窄，字和下一段叠在一起。
        if let [(a, first), (b, _), ..] = &mut big[..]
            && *b - *a < 34.0
        {
            first.clear();
        }
        [big, small]
    }
}

struct Chart<'a> {
    plan: &'a Project,
    axis: &'a Axis,
    staff: &'a HashMap<i32, String>,
    /// 任务在第几行。
    at: HashMap<i32, usize>,
}

/// 一条箭头：从第几行到第几行、路径（纵坐标从第一行的上边算起）。
struct Arrow(usize, usize, String);

impl Chart<'_> {
    /// 任务的条从哪里到哪里；里程碑两头一样。
    fn span(&self, t: &Task) -> Option<(f64, f64)> {
        let a = t.start.or(t.finish)?;
        let b = t.finish.or(t.start)?;
        let (a, b) = (self.axis.x(a), self.axis.x(b));
        Some(if t.milestone && !t.summary {
            (b, b)
        } else {
            (a, b.max(a + 1.0))
        })
    }

    fn links(&self) -> Vec<Arrow> {
        let one = |l: &specular_project::Link| {
            let (i, k) = (*self.at.get(&l.from)?, *self.at.get(&l.to)?);
            let (from, to) = (&self.plan.tasks[i], &self.plan.tasks[k]);
            let (a, b) = (self.span(from)?, self.span(to)?);
            let half = |t: &Task| if t.milestone && !t.summary { 5.0 } else { 0.0 };
            let (hf, ht) = (half(from), half(to));
            let middle = |n: usize| (n as f64 + 0.5) * ROW;
            let (y1, y2) = (middle(i), middle(k));
            let down = if k > i { 1.0 } else { -1.0 };
            let late = matches!(l.kind, LinkKind::FinishToFinish | LinkKind::FinishToStart);
            let into = matches!(l.kind, LinkKind::FinishToStart | LinkKind::StartToStart);
            let x1 = if late { a.1 + hf } else { a.0 - hf };
            let x2 = if into { b.0 - ht } else { b.1 + ht };
            // 后一个不早开始：从上面进去。
            let drop = b.0 + if ht > 0.0 { 0.0 } else { 3.0 };
            let path = if l.kind == LinkKind::FinishToStart && drop >= x1 {
                let top = y2 - down * (4.0 + ht.min(1.5));
                format!("M{} {}H{}V{}", r2(x1), r2(y1), r2(drop), r2(top))
            } else {
                let out = x1 + if late { 5.0 } else { -5.0 };
                let back = x2 + if into { -8.0 } else { 8.0 };
                let edge = y1 + down * ROW / 2.0;
                format!(
                    "M{} {}H{}V{}H{}V{}H{}",
                    r2(x1),
                    r2(y1),
                    r2(out),
                    r2(edge),
                    r2(back),
                    r2(y2),
                    r2(x2)
                )
            };
            Some(Arrow(i.min(k), i.max(k), path))
        };
        self.plan.links.iter().filter_map(one).collect()
    }

    fn draw(&self, rows: std::ops::Range<usize>, links: &[&Arrow]) -> String {
        let axis = self.axis;
        let w = r2(axis.width);
        let high = HEAD + rows.len() as f64 * ROW;
        let mut s = format!(
            "<svg style=\"width:{w}pt;height:{}pt\" viewBox=\"0 0 {w} {}\"><defs>\
             <marker id=\"a\" markerWidth=\"5\" markerHeight=\"5\" refX=\"4.2\" refY=\"2.5\" \
             orient=\"auto\" markerUnits=\"userSpaceOnUse\"><path d=\"M0 0L5 2.5L0 5Z\" \
             fill=\"#5a6b80\"/></marker></defs>\
             <rect width=\"{w}\" height=\"{HEAD}\" fill=\"#eef1f5\"/>",
            r2(high),
            r2(high)
        );
        // 不上班的日子。
        if axis.day >= 2.0 {
            let mut d = axis.first;
            while d <= axis.last {
                let start = d;
                while d <= axis.last && !self.plan.calendar.works(d) {
                    d += 1;
                }
                if d > start {
                    let _ = write!(
                        s,
                        "<rect x=\"{}\" y=\"{HEAD}\" width=\"{}\" height=\"{}\" fill=\"#f1f1f1\"/>",
                        r2(axis.at(start)),
                        r2(f64::from(d - start) * axis.day),
                        r2(high - HEAD)
                    );
                }
                d += 1;
            }
        }
        // 格子线和刻度。
        let half = HEAD / 2.0;
        let mut lines = String::new();
        let [big, small] = axis.ticks();
        for (x, _) in &small {
            let _ = write!(lines, "M{} {half}V{HEAD}", r2(*x));
        }
        for (x, _) in &big {
            let _ = write!(lines, "M{} 0V{}", r2(*x), r2(high));
        }
        for i in 0..=rows.len() {
            let _ = write!(lines, "M0 {}H{w}", r2(HEAD + i as f64 * ROW));
        }
        let _ = write!(
            s,
            "<path d=\"M0 {half}H{w}{lines}M0 .25H{w}M{} 0V{}\" stroke=\"#d5d9df\" \
             stroke-width=\".5\" fill=\"none\"/>",
            r2(axis.width - 0.25),
            r2(high)
        );
        for (y, ticks) in [(half - 4.5, &big), (HEAD - 4.5, &small)] {
            for (x, text) in ticks.iter().filter(|t| !t.1.is_empty()) {
                if x + wide(text) * 0.9 < axis.width {
                    let _ = write!(s, "<text x=\"{}\" y=\"{y}\">{text}</text>", r2(x + 2.5));
                }
            }
        }
        // 只画这一页有的那几行。
        let up = HEAD - rows.start as f64 * ROW;
        let _ = write!(
            s,
            "<svg y=\"{HEAD}\" width=\"{w}\" height=\"{}\"><g transform=\"translate(0 {})\">",
            r2(high - HEAD),
            r2(up - HEAD)
        );
        for i in rows.clone() {
            self.bar(&mut s, &self.plan.tasks[i], i as f64 * ROW);
        }
        for Arrow(_, _, path) in links {
            let _ = write!(
                s,
                "<path d=\"{path}\" fill=\"none\" stroke=\"#5a6b80\" stroke-width=\".7\" \
                 marker-end=\"url(#a)\"/>"
            );
        }
        s.push_str("</g></svg></svg>");
        s
    }

    fn bar(&self, s: &mut String, t: &Task, y: f64) {
        let middle = y + ROW / 2.0;
        if let Some(d) = t.deadline.filter(|_| !t.blank) {
            let x = self.axis.x(d);
            let _ = write!(
                s,
                "<path d=\"M{} {}h2v5h2.5l-3.5 4.5l-3.5 -4.5h2.5z\" fill=\"#fff\" \
                 stroke=\"#2e8b57\" stroke-width=\".9\"/>",
                r2(x - 1.0),
                r2(middle - 4.5)
            );
        }
        let Some((a, b)) = self.span(t).filter(|_| !t.blank) else {
            return;
        };
        let mut label = self.staff.get(&t.uid).cloned().unwrap_or_default();
        let mut after = b + 4.0;
        if t.summary {
            // 两头朝下的括号。
            let tip = 4.0_f64.min((b - a) / 2.0);
            let _ = write!(
                s,
                "<path d=\"M{} {}H{}v7l-{tip} -3.5H{}l-{tip} 3.5z\" fill=\"{}\"/>",
                r2(a),
                r2(middle - 3.5),
                r2(b),
                r2(a + tip),
                if t.inactive { "#b9b9b9" } else { "#3f4650" }
            );
        } else if t.milestone {
            let _ = write!(
                s,
                "<path d=\"M{} {}l5 5l-5 5l-5 -5z\" fill=\"{}\"/>",
                r2(b),
                r2(middle - 5.0),
                if t.inactive { "#b9b9b9" } else { "#3f4650" }
            );
            after = b + 8.0;
            if let (true, Some(d)) = (label.is_empty(), t.finish.or(t.start)) {
                let (_, m, n) = d.date();
                label = format!("{m:02}-{n:02}");
            }
        } else {
            let (fill, edge) = match (t.inactive, t.manual) {
                (true, _) => ("#fff", "#9b9b9b"),
                (_, true) => ("#6cc3b9", "#2f8f85"),
                _ => ("#93b7e3", "#4f7fb8"),
            };
            let _ = write!(
                s,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"8\" fill=\"{fill}\" \
                 stroke=\"{edge}\" stroke-width=\".6\"/>",
                r2(a),
                r2(middle - 4.0),
                r2(b - a)
            );
            if t.percent > 0 {
                let _ = write!(
                    s,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"3\" fill=\"#24476f\"/>",
                    r2(a),
                    r2(middle - 1.5),
                    r2((b - a) * f64::from(t.percent) / 100.0)
                );
            }
        }
        if !label.is_empty() {
            let _ = write!(
                s,
                "<text x=\"{}\" y=\"{}\">{}</text>",
                r2(after),
                r2(middle + 2.8),
                escape(&label)
            );
        }
    }
}

/// 一张普通的表；`rows` 每行和 `heads` 一样长，全空的列不要。
fn table(p: &Project, title: &str, heads: &[String], rows: Vec<Vec<String>>) -> Vec<Sheet> {
    let used: Vec<usize> = (0..heads.len())
        .filter(|&i| rows.iter().any(|r| !r[i].is_empty()))
        .collect();
    let width = |i: usize| {
        let cells = rows.iter().map(|r| {
            let lines = r[i].lines().map(wide);
            lines.fold(0.0, f64::max)
        });
        cells.fold(wide(&heads[i]) * 1.06, f64::max).min(300.0) * 1.04 + 12.0
    };
    let widths: Vec<f64> = used.iter().map(|&i| width(i).ceil()).collect();
    let all: f64 = widths.iter().sum();
    let mut out = Vec::new();
    for (n, part) in rows.chunks(ROWS).enumerate() {
        let mut s = String::from("<div class=\"plan\">");
        s.push_str(&heading(p, title));
        let _ = write!(
            s,
            "<table class=\"list\" style=\"width:{all}pt\"><colgroup>"
        );
        for w in &widths {
            let _ = write!(s, "<col style=\"width:{w}pt\">");
        }
        s.push_str("</colgroup><thead><tr>");
        for &i in &used {
            let _ = write!(s, "<th>{}</th>", escape(&heads[i]));
        }
        s.push_str("</tr></thead><tbody>");
        for r in part {
            s.push_str("<tr>");
            for &i in &used {
                let _ = write!(s, "<td>{}</td>", escape(&r[i]));
            }
            s.push_str("</tr>");
        }
        s.push_str("</tbody></table></div>");
        out.push(Sheet {
            title: if n == 0 {
                title.to_owned()
            } else {
                String::new()
            },
            depth: 0,
            over: Vec::new(),
            html: s,
            size: (all + MARGIN * 2.0, TITLE + MARGIN * 2.0),
        });
    }
    out
}

/// 备注是一份 RTF，只取里面的字。
fn notes(b: &[u8]) -> String {
    fn walk(e: &El, out: &mut String) {
        match &*e.name {
            "t" => out.push_str(&e.words()),
            "br" => out.push('\n'),
            "tab" => out.push('\t'),
            _ => e.kids.iter().for_each(|k| walk(k, out)),
        }
        if e.is("p") {
            out.push('\n');
        }
    }
    let read = || -> Option<String> {
        let doc: Package = rtf::convert(b).ok()?;
        let mut out = String::new();
        walk(doc.xml("word/document.xml")?.kid("body")?, &mut out);
        Some(out)
    };
    let text = if rtf::sniff(b) {
        read().unwrap_or_default()
    } else {
        String::from_utf8_lossy(b).into_owned()
    };
    text.trim_matches(|c: char| c.is_whitespace() || c == '\0')
        .to_owned()
}

fn limit(c: Constraint, at: Option<Time>) -> String {
    let date = maybe(at);
    match c {
        Constraint::AsLateAsPossible => t!("越晚越好").to_owned(),
        Constraint::MustStartOn => tf!("必须开始于 {date}", date),
        Constraint::MustFinishOn => tf!("必须完成于 {date}", date),
        Constraint::StartNoEarlierThan => tf!("不得早于 {date} 开始", date),
        Constraint::StartNoLaterThan => tf!("不得晚于 {date} 开始", date),
        Constraint::FinishNoEarlierThan => tf!("不得早于 {date} 完成", date),
        Constraint::FinishNoLaterThan => tf!("不得晚于 {date} 完成", date),
    }
}

/// 甘特图上没有的：限制、实际和基线的日期、工时、成本、备注、自定义的字段。
fn details(p: &Project) -> Vec<Sheet> {
    let mut heads: Vec<String> = [
        t!("标识号"),
        t!("任务名称"),
        "WBS",
        t!("限制"),
        t!("最后期限"),
        t!("实际开始时间"),
        t!("实际完成时间"),
        t!("基线开始时间"),
        t!("基线完成时间"),
        t!("优先级"),
        t!("工时"),
        t!("成本"),
        t!("子项目"),
    ]
    .map(str::to_owned)
    .into();
    let fixed = heads.len();
    let mut own: Vec<(Kind, u8)> = Vec::new();
    for c in p.tasks.iter().flat_map(|t| &t.custom) {
        if !own.contains(&(c.kind, c.index)) {
            own.push((c.kind, c.index));
        }
    }
    own.sort_unstable();
    heads.extend(own.iter().map(|&(kind, n)| {
        let named = p.names.iter().find(|x| (x.0, x.1) == (kind, n));
        named.map_or_else(
            || match kind {
                Kind::Text => tf!("文本 {n}", n),
                Kind::Number => tf!("数字 {n}", n),
                Kind::Date => tf!("日期 {n}", n),
                Kind::Start => tf!("开始时间 {n}", n),
                Kind::Finish => tf!("完成时间 {n}", n),
                Kind::Cost => tf!("成本 {n}", n),
                Kind::Duration => tf!("工期 {n}", n),
            },
            |x| x.2.clone(),
        )
    }));
    heads.push(t!("备注").to_owned());
    let mut rows = Vec::new();
    for t in p.tasks.iter().filter(|t| !t.blank) {
        let when_some = |v: f64, f: &dyn Fn(f64) -> String| {
            if v == 0.0 { String::new() } else { f(v) }
        };
        let mut r = vec![
            t.id.to_string(),
            t.name.clone(),
            t.wbs.clone(),
            t.constraint.map(|c| limit(c.0, c.1)).unwrap_or_default(),
            maybe(t.deadline),
            maybe(t.actual_start),
            maybe(t.actual_finish),
            maybe(t.baseline_start),
            maybe(t.baseline_finish),
            if t.priority == 500 {
                String::new()
            } else {
                t.priority.to_string()
            },
            when_some(t.work, &hours),
            when_some(t.cost, &|v| money(p, v)),
            t.subproject.clone(),
        ];
        for &(kind, index) in &own {
            let found = t.custom.iter().find(|c| (c.kind, c.index) == (kind, index));
            r.push(match found.map(|c| &c.value) {
                None => String::new(),
                Some(Value::Text(s)) => s.clone(),
                Some(Value::Number(n)) => plain(*n),
                Some(Value::Date(d)) => when(*d),
                Some(Value::Cost(v)) => money(p, *v),
                Some(Value::Duration(d)) => long(*d),
            });
        }
        r.push(notes(&t.notes));
        // 只有编号、名称和自动编的 WBS 的不占地方。
        let more = r.iter().enumerate().any(|(i, s)| i > 2 && !s.is_empty());
        if more {
            rows.push(r);
        }
    }
    debug_assert!(heads.len() == fixed + own.len() + 1);
    table(p, t!("任务的其他信息"), &heads, rows)
}

fn resources(p: &Project) -> Vec<Sheet> {
    let heads = [
        t!("标识号"),
        t!("资源名称"),
        t!("类型"),
        t!("材料单位"),
        t!("缩写"),
        t!("组"),
        t!("最大单位"),
        t!("标准费率"),
        t!("工时"),
        t!("成本"),
        t!("代码"),
        t!("电子邮件"),
        t!("分配的任务"),
        t!("备注"),
    ]
    .map(str::to_owned);
    let names: HashMap<i32, &Task> = p.tasks.iter().map(|t| (t.uid, t)).collect();
    let mut given: HashMap<i32, Vec<String>> = HashMap::new();
    for a in &p.assignments {
        if let Some(t) = names.get(&a.task) {
            let own = given.entry(a.resource).or_default();
            own.push(format!("{} {}", t.id, t.name));
        }
    }
    let rows = p.resources.iter().map(|r| {
        let kind = match r.kind {
            ResourceKind::Work => t!("工时资源"),
            ResourceKind::Material => t!("材料资源"),
            ResourceKind::Cost => t!("成本资源"),
        };
        let some = |v: f64, f: &dyn Fn(f64) -> String| {
            if v == 0.0 { String::new() } else { f(v) }
        };
        let rate = some(r.rate, &|v| {
            let v = money(p, v);
            match r.rate_unit {
                Some(Unit::Minutes) => tf!("{rate}/分钟", rate = v),
                Some(Unit::Hours) => tf!("{rate}/小时", rate = v),
                Some(Unit::Days) => tf!("{rate}/天", rate = v),
                Some(Unit::Weeks) => tf!("{rate}/周", rate = v),
                Some(Unit::Months) => tf!("{rate}/月", rate = v),
                Some(Unit::Years) => tf!("{rate}/年", rate = v),
                Some(Unit::Percent) | None => v,
            }
        });
        let tasks = given.get(&r.uid).map_or_else(String::new, |t| t.join("\n"));
        let work = r.kind == ResourceKind::Work;
        vec![
            r.id.to_string(),
            r.name.clone(),
            kind.to_owned(),
            r.label.clone(),
            r.initials.clone(),
            r.group.clone(),
            if work {
                some(r.max_units, &|v| format!("{}%", plain(v * 100.0)))
            } else {
                String::new()
            },
            rate,
            if work {
                some(r.work, &hours)
            } else {
                String::new()
            },
            some(r.cost, &|v| money(p, v)),
            r.code.clone(),
            r.email.clone(),
            tasks,
            notes(&r.notes),
        ]
    });
    table(p, t!("资源"), &heads, rows.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_notes_are_written_plainly() {
        assert_eq!(plain(2.50), "2.5");
        assert_eq!(plain(-0.001), "0");
        assert_eq!(plain(12.0), "12");
        let b = br"{\rtf1\ansi\ansicpg1252 {\fonttbl{\f0 Arial;}}\f0 One\par two\tab x\par}";
        assert_eq!(notes(b), "One\ntwo\tx");
        assert_eq!(notes(b"plain\0"), "plain");
    }

    /// 刻度不挤在一起，宽度有限，任务再长也一样。
    #[test]
    fn the_axis_fits_any_span() {
        let mut p = plan();
        for days in [1, 3, 20, 80, 300, 900, 4000, 30_000] {
            p.tasks[0].start = Some(Time::midnight(10_000));
            p.tasks[0].finish = Some(Time::midnight(10_000 + days));
            let axis = Axis::new(&p);
            assert!(
                (60.0..1500.0).contains(&axis.width),
                "{days}: {}",
                axis.width
            );
            let [_, small] = axis.ticks();
            assert!(small.len() > 2, "{days}");
            for w in small.windows(2) {
                assert!(w[1].0 - w[0].0 > wide(&w[1].1) * 0.85, "{days}: {w:?}");
            }
        }
    }

    fn plan() -> Project {
        Project {
            version: specular_project::Version::V14,
            title: String::new(),
            author: String::new(),
            company: String::new(),
            start: None,
            finish: None,
            currency: specular_project::Currency {
                symbol: "¥".into(),
                digits: 2,
                after: false,
                space: false,
            },
            tasks: vec![Task {
                uid: 1,
                id: 1,
                name: "任务 <1>".into(),
                notes: br"{\rtf1 note}".to_vec(),
                ..Task::default()
            }],
            links: Vec::new(),
            resources: Vec::new(),
            assignments: Vec::new(),
            calendar: specular_project::Calendar::default(),
            names: Vec::new(),
            missing: specular_project::Missing::default(),
        }
    }

    /// 拿来交换的两种写法，断在半路的也说明白。
    #[test]
    fn plans_for_other_programs_open() {
        let task = |id: i32, name: &str| {
            format!(
                "<Task><UID>{id}</UID><ID>{id}</ID><Name>{name}</Name><OutlineLevel>1</OutlineLevel>\
                 <Start>2026-09-14T08:00:00</Start><Finish>2026-09-15T17:00:00</Finish>\
                 <Duration>PT16H0M0S</Duration><DurationFormat>7</DurationFormat></Task>"
            )
        };
        let xml = format!(
            "<?xml version=\"1.0\"?><Project xmlns=\"http://schemas.microsoft.com/project\">\
             <Title>盖房子</Title><Tasks>{}{}</Tasks></Project>",
            task(1, "打地基"),
            task(2, "砌墙")
        );
        let text = |s: &dyn Session| -> String {
            let page = s.page_text(&specular_core::CancelToken::new()).unwrap();
            page.unwrap().chars.iter().collect()
        };
        let open = |name: &str, b: &[u8]| crate::open(Arc::new(Source::from_vec(name, b.to_vec())));
        let wide: Vec<u8> = "\u{FEFF}"
            .chars()
            .chain(xml.chars())
            .flat_map(|c| (c as u16).to_le_bytes())
            .collect();
        let mpx = encoding_rs::GBK.encode(
            "MPX,Microsoft Project for Windows,4.0,ANSI\r\n12,2,1,480,-,:,,,20,0\r\n\
             30,盖房子,某某建筑公司,,,2026-09-14 08:00,2026-09-15 17:00\r\n\
             61,90,1,3,40,50,51\r\n\
             70,1,打地基,1,2d,2026-09-14 08:00,2026-09-15 17:00\r\n\
             70,2,砌墙,1,2d,2026-09-14 08:00,2026-09-15 17:00\r\n",
        );
        let cut = xml.find("</Name><OutlineLevel>1</OutlineLevel>").unwrap();
        let cut = &xml[..cut + xml[cut..].find("<Task>").unwrap()];
        if !crate::web::ready() {
            return;
        }
        for (name, b, count, told) in [
            ("计划.xml", xml.as_bytes(), 2, None),
            ("计划.xml", &wide, 2, None),
            ("计划.mpx", &mpx.0, 2, None),
            (
                "计划.xml",
                cut.as_bytes(),
                1,
                Some("文件不完整，末尾数据缺失"),
            ),
        ] {
            let s = open(name, b).unwrap();
            let all = text(&*s);
            for want in ["盖房子", "打地基", "砌墙"].iter().take(count + 1) {
                assert!(all.contains(want), "{name}: {want}: {all}");
            }
            assert!(all.contains("2026-09-15 17:00"), "{all}");
            let missing = crate::missing(&*s, false);
            assert_eq!(missing.first().map(String::as_str), told, "{name}");
        }
        // 别的 XML 还是照样显示源代码。
        let build = br#"<Project xmlns="http://schemas.microsoft.com/developer/msbuild/2003"/>"#;
        assert!(!is_xml(build));
    }

    #[test]
    fn sheets_hold_every_task_once() {
        let mut p = plan();
        let one = p.tasks[0].clone();
        p.tasks = (1..=100)
            .map(|n| Task {
                uid: n,
                id: n,
                start: Some(Time::midnight(10_000 + n)),
                finish: Some(Time::midnight(10_002 + n)),
                ..one.clone()
            })
            .collect();
        let (all, crowded) = sheets(&p);
        assert!(!crowded);
        // 三页甘特图，三页备注。
        assert_eq!(all.len(), 6);
        let rows: usize = all[..3]
            .iter()
            .map(|s| s.html.matches("<tr>").count() - 1)
            .sum();
        assert_eq!(rows, 100);
        assert!(all.iter().all(|s| s.html.contains("任务 &lt;1&gt;")));
        assert!(all[3].html.contains(">note<"));
    }
}
