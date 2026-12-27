//! 把工作表当一整张看：不分页，要哪一块画哪一块，还能问某一格里写了什么。

use std::ops::Range;
use std::sync::Arc;

use specular_core::CancelToken;
use specular_drawpage::kurbo::{Rect, Vec2};

use super::grid::{Area, Cell, Face, Grid, Tab, Thing, Value, letters};
use super::{format, formula, link};
use crate::page::Sheet;
use crate::pixels::Rgba;
use crate::words::Needle;

/// 复制最多这么多字节；再多剪贴板和收的一方都吃不消。
const MOST_TEXT: usize = 64 << 20;

/// 冻结的行列占得比这还多（点），就不冻结了，不然没有地方滚。
const MOST_FROZEN: f64 = 330.0;

impl Default for Lines {
    fn default() -> Lines {
        Lines::Even(0, 0.0)
    }
}

/// 每行（列）在哪儿。
#[derive(Clone, Debug)]
pub enum Lines {
    /// 各有各的大小：每条的起点，最后多一个。
    Each(Arc<[f64]>),
    /// 一样大：几条、多大。
    Even(u64, f64),
}

impl Lines {
    pub fn count(&self) -> u64 {
        match self {
            Lines::Each(v) => v.len().saturating_sub(1) as u64,
            Lines::Even(n, _) => *n,
        }
    }

    /// 第 `i` 条从哪儿开始；`count()` 是末尾。
    pub fn at(&self, i: u64) -> f64 {
        match self {
            Lines::Each(v) => v.get(i as usize).or(v.last()).copied().unwrap_or_default(),
            Lines::Even(n, h) => i.min(*n) as f64 * h,
        }
    }

    pub fn end(&self) -> f64 {
        self.at(self.count())
    }

    /// `p` 落在第几条里；超出去的算最边上那条。
    pub fn find(&self, p: f64) -> u64 {
        let last = self.count().saturating_sub(1);
        match self {
            // 藏起来的宽度是零，取最后一条起点不超过它的。
            Lines::Each(v) => (v.partition_point(|x| *x <= p).saturating_sub(1) as u64).min(last),
            Lines::Even(_, h) => ((p / h).max(0.0) as u64).min(last),
        }
    }
}

/// 一张工作表的样子，单位是点。
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub name: String,
    pub columns: Lines,
    pub rows: Lines,
    /// 冻结了前面几行、几列。
    pub frozen: (u64, u64),
    /// 整张就是一幅图表：多大。
    pub chart: Option<(f64, f64)>,
    /// 有内容的有几行几列；再往后是为了好看补上的空格子。
    pub used: (u64, u64),
    /// 第一行是数据库里的列名，不算数据。
    pub named: bool,
    /// 从右往左：第一列在最右边。位置照样从第一列量起，摆的时候整个反过来。
    pub rtl: bool,
    /// 标签的颜色。
    pub tint: Option<[u8; 3]>,
    /// 有内容的部分里藏起来了几行、几列。
    pub hidden: (u64, u64),
    /// 正在筛选的几行：从哪行到哪行。
    pub sieves: Vec<(u64, u64)>,
}

impl Plan {
    /// 把第 `i` 列改成这么宽（点），后面的跟着挪；返回每一列的新位置。
    pub fn widen(&mut self, i: u64, width: f64) -> Arc<[f64]> {
        let old = self.columns.at(i + 1) - self.columns.at(i);
        let xs: Vec<f64> = (0..=self.columns.count())
            .map(|n| self.columns.at(n) + if n > i { width - old } else { 0.0 })
            .collect();
        self.hidden.1 = gone(&xs, self.used.1 as u32);
        let xs: Arc<[f64]> = xs.into();
        self.columns = Lines::Each(Arc::clone(&xs));
        xs
    }

    /// 有多大，给人看的。
    pub fn extent(&self) -> String {
        let rows = self.used.0 - u64::from(self.named).min(self.used.0);
        let mut out = vec![tf!("{rows} 行 × {columns} 列", rows, columns = self.used.1)];
        if self.hidden.0 > 0 {
            out.push(tf!("隐藏 {n} 行", n = self.hidden.0));
        }
        if self.hidden.1 > 0 {
            out.push(tf!("隐藏 {n} 列", n = self.hidden.1));
        }
        ariadne_lang::clauses(&out)
    }
}

/// 一格里有什么。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spot {
    /// 写成 `B7`。
    pub name: String,
    pub text: String,
    pub formula: Option<String>,
    /// 它占的格子（合并过的不止一格）：上、左、下、右，都算在内。
    pub area: [u64; 4],
}

/// 点一下去哪儿。
#[derive(Clone, Debug, PartialEq)]
pub enum Jump {
    Web(Arc<str>),
    /// 第几张工作表的哪几格。
    Cells(usize, [u64; 4]),
}

/// 找到的几格，和找过的地方有没有字。
pub type Hits = (Vec<(u64, u64)>, bool);

/// 选中的一片里有些什么。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub filled: u64,
    pub numbers: u64,
    pub sum: f64,
    pub least: f64,
    pub most: f64,
}

impl Tally {
    pub(super) fn add(&mut self, number: Option<f64>) {
        self.filled += 1;
        let Some(v) = number else { return };
        if self.numbers == 0 {
            (self.least, self.most) = (v, v);
        }
        self.numbers += 1;
        self.sum += v;
        self.least = self.least.min(v);
        self.most = self.most.max(v);
    }
}

pub trait Table: Send + Sync {
    fn tabs(&self) -> &[Plan];
    /// 画出第 `tab` 张里从 `at`（点）开始的一块，每点 `k` 个像素。
    fn piece(
        &self,
        tab: usize,
        at: (f64, f64),
        k: f64,
        size: (u32, u32),
        xs: Option<&[f64]>,
        cancel: &CancelToken,
    ) -> Option<Rgba>;
    /// 这一列要多宽才放得下这几行（和附近的）里的字，点。
    fn fit(&self, tab: usize, column: u64, rows: Range<u64>) -> f64 {
        let one = |r| {
            let s = self.spot(tab, r, column);
            if s.area[1] == s.area[3] {
                wide(&s.text)
            } else {
                0.0
            }
        };
        rows.take(500).map(one).fold(0.0, f64::max) * f64::from(Face::default().size) + 9.0
    }
    fn spot(&self, tab: usize, row: u64, column: u64) -> Spot;
    /// 这一格连着哪些格子（合并过的不止一格）。
    fn area(&self, _tab: usize, row: u64, column: u64) -> [u64; 4] {
        [row, column, row, column]
    }
    /// 这一格的批注。
    fn note(&self, _tab: usize, _cell: (u64, u64)) -> Option<&str> {
        None
    }
    /// 整张里 `at`（点）的位置上盖着一个写了字的图形：什么字，占着哪一块。
    fn label(&self, _tab: usize, _at: (f64, f64), _xs: Option<&[f64]>) -> Option<(&str, [f64; 4])> {
        None
    }
    /// 左上角压着这一格、写着要找的字的图形。
    fn labelled(
        &self,
        _tab: usize,
        _cell: (u64, u64),
        _what: &Needle,
        _xs: Option<&[f64]>,
    ) -> Option<(&str, [f64; 4])> {
        None
    }
    /// 上、左、下、右，都算在内；藏起来的行列不算。
    fn tally(&self, tab: usize, area: [u64; 4], cancel: &CancelToken) -> Tally;
    /// 这一片写成文字：一行一行，格子之间是制表符。太多了放不下的是 `None`。
    fn text(&self, tab: usize, area: [u64; 4], cancel: &CancelToken) -> Option<String>;
    /// 在这几行里找。半路取消的是 `None`。
    fn find(
        &self,
        tab: usize,
        rows: Range<u64>,
        what: &Needle,
        cancel: &CancelToken,
    ) -> Option<Hits>;
    /// 指着这一格、整张里 `at`（点）的位置，点一下去哪儿。
    fn jump(
        &self,
        _tab: usize,
        _cell: (u64, u64),
        _at: (f64, f64),
        _xs: Option<&[f64]>,
    ) -> Option<Jump> {
        None
    }
}

/// 最长的一行大概几个字宽。
fn wide(t: &str) -> f64 {
    let line = |l: &str| l.chars().take(1000).map(super::csv::rough).sum::<f64>();
    t.lines().map(line).fold(0.0, f64::max)
}

/// 一格的字找得到找不到：`1,234.5` 用 `1234.5` 也找得到。
pub(super) fn matches(what: &Needle, text: &str) -> bool {
    let digits = |c: char| c.is_ascii_digit() || "+-.,%$¥￥€£ ".contains(c);
    what.within(text)
        || text.contains(',') && text.chars().all(digits) && what.within(&text.replace(',', ""))
}

/// 图形的左上角压着哪一格。
fn corner(t: &Tab, l: &Thing) -> (u64, u64) {
    let find =
        |v: &[f64], p: f64| v[..v.len().saturating_sub(1)].partition_point(|x| *x <= p + 0.5);
    let at = |v: &[f64], p: f64| find(v, p).saturating_sub(1) as u64;
    (at(&t.ys, l.at.y0), at(&t.xs, l.at.x0))
}

/// 图形上的字，和它占着的左、上、右、下。
fn label<'a>(l: &'a Thing, r: &Rect) -> (&'a str, [f64; 4]) {
    (&l.text, [r.x0, r.y0, r.x1, r.y1])
}

/// 图形在哪儿；列宽拖过的（`xs`）跟着挪。
fn place(t: &Tab, l: &Thing, xs: Option<&[f64]>) -> Rect {
    let d = xs.map_or(0.0, |xs| t.slip(&l.at, xs));
    l.at + Vec2::new(d, 0.0)
}

/// 复制出去的一行行格子。
#[derive(Default)]
pub(super) struct Rows {
    out: String,
    /// 不止一格的，里面有换行、制表符的要加引号，贴到别的表格里才不散。
    many: bool,
}

impl Rows {
    pub fn new(many: bool) -> Rows {
        Rows {
            many,
            ..Rows::default()
        }
    }

    pub fn row<'a>(&mut self, cells: impl Iterator<Item = &'a str>) {
        for (i, s) in cells.enumerate() {
            if i > 0 {
                self.out.push('\t');
            }
            if self.many && (s.contains(['\t', '\n', '\r']) || s.starts_with('"')) {
                self.out.push('"');
                self.out.push_str(&s.replace('"', "\"\""));
                self.out.push('"');
            } else {
                self.out.push_str(s);
            }
        }
        if self.many {
            self.out.push('\n');
        }
    }

    pub fn full(&self) -> bool {
        self.out.len() > MOST_TEXT
    }

    pub fn done(self) -> Option<String> {
        (!self.full()).then_some(self.out)
    }
}

/// 从 `from` 到 `to` 里露着的几条。
pub(super) fn shown(lines: &Lines, from: u64, to: u64) -> impl Iterator<Item = u64> {
    let to = to.min(lines.count().saturating_sub(1));
    (from..=to).filter(|i| lines.at(i + 1) > lines.at(*i))
}

pub(super) fn paint(sheet: Sheet, k: f64, size: (u32, u32), cancel: &CancelToken) -> Option<Rgba> {
    let request = specular_drawpage::RenderRequest {
        scale_x: k,
        scale_y: k,
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    };
    let data =
        specular_drawpage::render(&sheet.finish(), request, &|| cancel.is_cancelled()).ok()?;
    Some(Rgba {
        w: size.0,
        h: size.1,
        data,
    })
}

pub(super) fn name(row: u64, column: u64) -> String {
    format!("{}{}", letters(column as u32), row + 1)
}

/// 工作簿的每一张。
pub(super) fn plans(tabs: &[Tab], used: &[(u32, u32)]) -> Vec<Plan> {
    tabs.iter()
        .zip(used)
        .map(|(t, u)| {
            let hold = |v: &[f64], n: u32, from: u32| {
                let end = if n == 0 { 0 } else { from + n };
                let len = v.get(end as usize).copied().unwrap_or(f64::MAX);
                if len > MOST_FROZEN { 0 } else { u64::from(end) }
            };
            Plan {
                name: t.name.clone(),
                named: false,
                rtl: t.rtl,
                tint: t.tint.map(|[r, g, b, _]| [r, g, b]),
                hidden: (gone(&t.ys, u.0), gone(&t.xs, u.1)),
                sieves: t
                    .sieves
                    .iter()
                    .map(|(a, b)| (u64::from(*a), u64::from(*b)))
                    .collect(),
                columns: Lines::Each(t.xs.as_slice().into()),
                rows: Lines::Each(t.ys.as_slice().into()),
                frozen: (
                    hold(&t.ys, t.frozen.0, t.origin.0),
                    hold(&t.xs, t.frozen.1, t.origin.1),
                ),
                chart: t.chart.then(|| {
                    t.things
                        .first()
                        .map_or((640.0, 420.0), |t| (t.at.width(), t.at.height()))
                }),
                used: (u.0.into(), u.1.into()),
            }
        })
        .collect()
}

impl Table for Grid {
    fn tabs(&self) -> &[Plan] {
        &self.plans
    }

    fn piece(
        &self,
        tab: usize,
        at: (f64, f64),
        k: f64,
        size: (u32, u32),
        xs: Option<&[f64]>,
        cancel: &CancelToken,
    ) -> Option<Rgba> {
        let (w, h) = (f64::from(size.0) / k, f64::from(size.1) / k);
        let area = Rect::new(at.0, at.1, at.0 + w, at.1 + h);
        paint(self.block(tab, area, xs)?, k, size, cancel)
    }

    fn fit(&self, tab: usize, column: u64, rows: Range<u64>) -> f64 {
        let Some(t) = self.book.tabs.get(tab) else {
            return 0.0;
        };
        let rows = rows.start.saturating_sub(10_000)..rows.end + 10_000;
        let from = t.rows.partition_point(|r| u64::from(r.n) < rows.start);
        let own = t.rows[from..]
            .iter()
            .take_while(|r| u64::from(r.n) < rows.end);
        let need = own.filter_map(|row| {
            let c = column as u32;
            let cell = row.cell(c)?;
            let s = self.book.styles.get(cell.style as usize)?;
            if t.merges.iter().any(|m| m.has(row.n, c)) || !matches!(s.turn, 0 | 255) {
                return None;
            }
            let text = match self.say(t, row.n, cell) {
                (_, Some(v)) if s.code.is_empty() || s.code.eq_ignore_ascii_case("general") => {
                    format::general(v)
                }
                (text, _) => text,
            };
            let bold = if s.face.bold { 1.08 } else { 1.0 };
            let indent = f64::from(s.indent) * t.indent + f64::from(s.pad);
            Some(wide(&text) * f64::from(s.face.size) * bold + indent)
        });
        need.fold(0.0, f64::max) + 9.0
    }

    fn spot(&self, tab: usize, row: u64, column: u64) -> Spot {
        let area = self.area(tab, row, column);
        let mut out = Spot {
            name: name(area[0], area[1]),
            area,
            ..Spot::default()
        };
        let Some(t) = self.book.tabs.get(tab) else {
            return out;
        };
        let (r, c) = (area[0] as u32, area[1] as u32);
        if let Some(cell) = t.cell(r, c) {
            out.text = self.say(t, r, cell).0;
        }
        out.formula = t.formula(r, c);
        out
    }

    fn area(&self, tab: usize, row: u64, column: u64) -> [u64; 4] {
        let (r, c) = (row as u32, column as u32);
        let t = self.book.tabs.get(tab);
        match t.and_then(|t| t.merges.iter().find(|m| m.has(r, c))) {
            Some(Area { r0, c0, r1, c1 }) => [*r0, *c0, *r1, *c1].map(u64::from),
            None => [row, column, row, column],
        }
    }

    fn note(&self, tab: usize, (row, column): (u64, u64)) -> Option<&str> {
        let at = (row as u32, column as u32);
        let t = self.book.tabs.get(tab)?;
        let own = t.notes.binary_search_by_key(&at, |n| n.at).ok();
        let own = own.map(|i| t.notes[i].text.as_str());
        let hint = || t.hints.iter().find(|(a, _)| a.has(at.0, at.1));
        own.filter(|t| !t.is_empty())
            .or_else(|| hint().map(|h| h.1.as_str()))
    }

    fn label(&self, tab: usize, at: (f64, f64), xs: Option<&[f64]>) -> Option<(&str, [f64; 4])> {
        let t = self.book.tabs.get(tab)?;
        let mut all = t.things.iter().rev().map(|l| (l, place(t, l, xs)));
        let (l, r) = all.find(|(_, r)| r.contains(at))?;
        (!l.text.is_empty()).then(|| label(l, &r))
    }

    fn labelled(
        &self,
        tab: usize,
        cell: (u64, u64),
        what: &Needle,
        xs: Option<&[f64]>,
    ) -> Option<(&str, [f64; 4])> {
        let t = self.book.tabs.get(tab)?;
        let on = |l: &&Thing| corner(t, l) == cell && what.within(&l.text);
        t.things.iter().find(on).map(|l| label(l, &place(t, l, xs)))
    }

    fn tally(&self, tab: usize, area: [u64; 4], cancel: &CancelToken) -> Tally {
        let mut out = Tally::default();
        let Some(t) = self.book.tabs.get(tab) else {
            return out;
        };
        let [r0, c0, r1, c1] = area.map(|v| v as u32);
        let from = t.rows.partition_point(|r| r.n < r0);
        for row in t.rows[from..].iter().take_while(|r| r.n <= r1) {
            if cancel.is_cancelled() {
                break;
            }
            if hidden(&t.ys, row.n) {
                continue;
            }
            for cell in &row.cells {
                let c = cell.col;
                if (c0..=c1).contains(&c)
                    && !hidden(&t.xs, c)
                    && !matches!(cell.value, Value::Blank)
                {
                    out.add(self.say(t, row.n, cell).1);
                }
            }
        }
        out
    }

    fn text(&self, tab: usize, area: [u64; 4], cancel: &CancelToken) -> Option<String> {
        let (t, p) = (self.book.tabs.get(tab)?, self.plans.get(tab)?);
        let [r0, c0, r1, c1] = area;
        let mut out = Rows::new(r0 != r1 || c0 != c1);
        // 整行整列选中的，后面全是空的不要。
        let (r1, c1) = (
            r1.min(p.used.0.saturating_sub(1).max(r0)),
            c1.min(p.used.1.saturating_sub(1).max(c0)),
        );
        let columns: Vec<u64> = shown(&p.columns, c0, c1).collect();
        let mut merges: Vec<&Area> = t.merges.iter().collect();
        merges.sort_by_key(|m| m.r0);
        let mut merges = merges.into_iter().peekable();
        let mut over: Vec<&Area> = Vec::new();
        for r in shown(&p.rows, r0, r1) {
            if cancel.is_cancelled() || out.full() {
                return None;
            }
            let n = r as u32;
            let row = t.row(n);
            // 盖在合并的格子底下的，看不见，也不复制。
            over.extend(std::iter::from_fn(|| merges.next_if(|m| m.r0 <= n)));
            over.retain(|m| m.r1 >= n);
            let say = |c: &u64| {
                let c = *c as u32;
                let cell = row?.cell(c)?;
                let under = |m: &&Area| m.has(n, c) && (m.r0, m.c0) != (n, c);
                (!over.iter().any(under)).then(|| self.say(t, n, cell).0)
            };
            let cells: Vec<String> = columns.iter().map(|c| say(c).unwrap_or_default()).collect();
            out.row(cells.iter().map(String::as_str));
        }
        out.done()
    }

    fn find(
        &self,
        tab: usize,
        rows: Range<u64>,
        what: &Needle,
        cancel: &CancelToken,
    ) -> Option<Hits> {
        let t = self.book.tabs.get(tab)?;
        let (mut hits, mut letters) = (Vec::new(), false);
        let within = |r: u32| rows.contains(&u64::from(r));
        let from = t.rows.partition_point(|r| u64::from(r.n) < rows.start);
        for row in t.rows[from..].iter().take_while(|r| within(r.n)) {
            if cancel.is_cancelled() {
                return None;
            }
            if hidden(&t.ys, row.n) {
                continue;
            }
            for cell in &row.cells {
                let c = cell.col;
                if hidden(&t.xs, c) || matches!(cell.value, Value::Blank) {
                    continue;
                }
                let (mut text, number) = self.say(t, row.n, cell);
                // 格子里显示的是科学记数法，照着它也要找得到。
                if let Some(v) = number
                    && !matches(what, &text)
                {
                    let shown = format::general(v);
                    if shown.contains('E') {
                        text = shown;
                    }
                }
                letters |= !text.is_empty();
                // 盖在合并的格子底下的，看不见，不算。
                let under = |m: &Area| m.has(row.n, c) && (m.r0, m.c0) != (row.n, c);
                if matches(what, &text) && !t.merges.iter().any(under) {
                    hits.push((u64::from(row.n), u64::from(c)));
                }
            }
        }
        let notes = t.notes.iter().filter(|n| within(n.at.0));
        let before = hits.len();
        for n in notes {
            letters |= !n.text.is_empty();
            let at = (u64::from(n.at.0), u64::from(n.at.1));
            if what.within(&n.text) && hits[..before].binary_search(&at).is_err() {
                hits.push(at);
            }
        }
        // 文本框里的字，算在它左上角压着的那一格。
        for l in t.things.iter().filter(|l| !l.text.is_empty()) {
            let at = corner(t, l);
            if !rows.contains(&at.0) {
                continue;
            }
            letters = true;
            if what.within(&l.text) {
                hits.push(at);
            }
        }
        hits.sort_unstable();
        hits.dedup();
        Some((hits, letters))
    }

    fn jump(
        &self,
        tab: usize,
        cell: (u64, u64),
        at: (f64, f64),
        xs: Option<&[f64]>,
    ) -> Option<Jump> {
        let t = self.book.tabs.get(tab)?;
        // 图形压着格子，后画的在上面。
        let on = |l: &&Thing| place(t, l, xs).contains(at);
        if let Some(thing) = t.things.iter().rev().find(on) {
            return self.aim(thing.link.as_deref()?, tab);
        }
        let (r, c) = (cell.0 as u32, cell.1 as u32);
        let own = t.links.iter().find(|(a, _)| a.has(r, c));
        if let Some((_, to)) = own {
            return self.aim(to, tab);
        }
        let text = t.formula(r, c)?;
        let to = formula::link(&text, &self.book, t, r, c)?;
        self.aim(&to, tab)
    }
}

/// 前 `n` 行（列）里藏起来了几行。
fn gone(v: &[f64], n: u32) -> u64 {
    let v = &v[..v.len().min(n as usize + 1)];
    v.windows(2).filter(|w| w[1] <= w[0]).count() as u64
}

/// 这一行（列）藏起来了。
fn hidden(v: &[f64], i: u32) -> bool {
    let i = i as usize;
    matches!((v.get(i), v.get(i + 1)), (Some(a), Some(b)) if b <= a)
}

impl Grid {
    /// 网址，或者自己里面的一处：`#工作表!A1`、`#工作表.A1`、`#名字`。
    fn aim(&self, to: &str, tab: usize) -> Option<Jump> {
        match to.trim().strip_prefix('#') {
            Some(at) => self.place(at, tab, 0),
            None => link::web(to).map(|w| Jump::Web(w.into())),
        }
    }

    fn place(&self, at: &str, tab: usize, deep: u8) -> Option<Jump> {
        let at = at.trim().trim_start_matches('=');
        let named = |n: &str| {
            let n = n
                .trim_start_matches('$')
                .trim_matches('\'')
                .replace("''", "'");
            // 有的连文件名也写着：`[甲.xlsx]表一`。
            let n = link::name(n.rsplit(']').next().unwrap_or(&n));
            let tabs = &self.book.tabs;
            tabs.iter().position(|t| link::name(&t.name) == n)
        };
        let (own, cells) = match at.rsplit_once('!') {
            Some((s, c)) => (Some(s), c),
            None => match at.rsplit_once('.') {
                Some((s, c)) if Area::parse(c).is_some() && !s.is_empty() => (Some(s), c),
                _ => (None, at),
            },
        };
        let tab = match own {
            Some(s) => named(s)?,
            None => tab,
        };
        if let Some(a) = Area::parse(cells) {
            let p = self.plans.get(tab)?;
            let most = |v: u32, n: u64| u64::from(v).min(n.saturating_sub(1));
            let (rows, columns) = (p.rows.count(), p.columns.count());
            let area = [
                most(a.r0, rows),
                most(a.c0, columns),
                most(a.r1, rows),
                most(a.c1, columns),
            ];
            return Some(Jump::Cells(tab, area));
        }
        let names = &self.book.names;
        let known = names
            .iter()
            .find(|(k, _)| link::name(k) == link::name(cells));
        match known {
            Some((_, v)) if deep < 4 => self.place(v, tab, deep + 1),
            _ => named(cells).map(|t| Jump::Cells(t, [0; 4])),
        }
    }

    /// 这一格显示成什么；是数的话，也给出这个数。
    fn say(&self, tab: &Tab, r: u32, cell: &Cell) -> (String, Option<f64>) {
        let book = &self.book;
        let style = book.styles.get(cell.style as usize);
        let code = style.map_or("", |s| &s.code);
        // 格子里放不下才写成科学记数法的，这里写全。
        let plain = code.is_empty() || code.eq_ignore_ascii_case("general");
        let number = |v: f64| {
            let text = if plain {
                format::full(v)
            } else {
                format::show(v, code, book.old_mac).text
            };
            (text, Some(v))
        };
        let yes = |b: bool| (if b { "TRUE" } else { "FALSE" }.to_owned(), None);
        match &cell.value {
            Value::Blank => Default::default(),
            Value::Number(v) => number(*v),
            Value::Text(t) => (t.text.to_string(), None),
            Value::Bool(b) => yes(*b),
            Value::Error(e) => (e.to_string(), None),
            Value::Formula(f) => {
                match formula::evaluate(f, book, tab, r, cell.col) {
                    Some(formula::Value::Number(v)) => number(v),
                    Some(formula::Value::Blank) => number(0.0),
                    Some(formula::Value::Bool(b)) => yes(b),
                    Some(formula::Value::Text(t)) => (t, None),
                    Some(formula::Value::Error(e)) => (e.to_owned(), None),
                    // 算不了的，公式本身就是内容。
                    _ => (format!("={}", f.text), None),
                }
            }
        }
    }
}

/// 公式从写它的那格挪过 `rows` 行、`columns` 列以后怎么写：没用 `$` 定住的都跟着挪。
pub(super) fn moved(text: &str, rows: i64, columns: i64) -> String {
    if rows == 0 && columns == 0 {
        return text.to_owned();
    }
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 4);
    let mut i = 0;
    let mut quote = None;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == b'"' || c == b'\'' {
            quote = Some(c);
        } else if (c == b'$' || c.is_ascii_alphabetic())
            && !i.checked_sub(1).is_some_and(|p| wordy(b[p]))
            && let Some((len, new)) = reference(&text[i..], rows, columns)
        {
            out.push_str(&new);
            i += len;
            continue;
        }
        let n = text[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&text[i..i + n]);
        i += n;
    }
    out
}

/// 新函数在文件里带着给老版本看的前缀，写给人看的时候去掉。
pub(super) fn plainly(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("_xl") {
        return text.into();
    }
    let mut out = text.to_owned();
    // `_xlfn.SINGLE(…)` 就是前面加个 @，`_xlfn.ANCHORARRAY(…)` 是后面加个 #。
    for (name, before, after) in [("_xlfn.SINGLE(", "@", ""), ("_xlfn.ANCHORARRAY(", "", "#")] {
        while let Some(at) = out.find(name) {
            let from = at + name.len();
            let mut deep = 1;
            let end = out[from..].bytes().position(|b| {
                deep += i32::from(b == b'(') - i32::from(b == b')');
                deep == 0
            });
            let Some(end) = end.map(|e| from + e) else {
                break;
            };
            out = format!(
                "{}{before}{}{after}{}",
                &out[..at],
                &out[from..end],
                &out[end + 1..]
            );
        }
    }
    for name in ["_xlfn.", "_xlws.", "_xlpm.", "_xludf."] {
        out = out.replace(name, "");
    }
    out.into()
}

fn wordy(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$') || b >= 0x80
}

/// 开头是不是一个格子的地址：有多长，挪过以后怎么写。
fn reference(s: &str, rows: i64, columns: i64) -> Option<(usize, String)> {
    let b = s.as_bytes();
    let run = |from: usize, f: fn(&u8) -> bool| b[from..].iter().take_while(|c| f(c)).count();
    let hold = |i: usize| usize::from(b.get(i) == Some(&b'$'));
    let a = hold(0);
    let n = run(a, u8::is_ascii_alphabetic);
    let d = a + n + hold(a + n);
    let m = run(d, u8::is_ascii_digit);
    let end = d + m;
    // `LOG10(` 是函数，`A1B` 是名字。
    if !(1..=3).contains(&n) || m == 0 || b.get(end).is_some_and(|c| wordy(*c) || *c == b'(') {
        return None;
    }
    let at = Area::parse(&s[..end])?;
    let shift = |v: u32, by: i64, held: bool| {
        if held {
            Some(v)
        } else {
            u32::try_from(i64::from(v) + by).ok()
        }
    };
    let c = shift(at.c0, columns, a > 0)?;
    let r = shift(at.r0, rows, d > a + n)?;
    let new = format!(
        "{}{}{}{}",
        &s[..a],
        letters(c),
        if d > a + n { "$" } else { "" },
        r + 1
    );
    Some((end, new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_formulas_move_with_their_cell() {
        assert_eq!(moved("A1+$B$2*C$3", 2, 1), "B3+$B$2*D$3");
        assert_eq!(moved("LOG10(A1)&\"A1\"", 1, 0), "LOG10(A2)&\"A1\"");
        assert_eq!(moved("'表 A1'!B2:B9", 1, 1), "'表 A1'!C3:C10");
        assert_eq!(moved("Rate2*A1", 0, 1), "Rate2*B1");
    }

    #[test]
    fn finds_the_line_under_a_point() {
        // 第二条藏起来了，宽度是零。
        let v = Lines::Each([0.0, 10.0, 10.0, 30.0].as_slice().into());
        assert_eq!((v.find(-5.0), v.find(9.9)), (0, 0));
        assert_eq!((v.find(10.0), v.find(99.0)), (2, 2));
        let e = Lines::Even(1000, 15.0);
        assert_eq!((e.find(29.0), e.end()), (1, 15_000.0));
    }

    /// 三行三列：`甲` 到 `壬`，第二列藏着。
    fn grid() -> Grid {
        use super::super::grid::{Book, Column, Note, Phrase, Row};
        let mut words = "甲乙丙丁戊己庚辛壬".chars();
        let row = |n: u32| Row {
            n,
            cells: (0..3)
                .map(|col| Cell {
                    col,
                    style: 0,
                    value: Value::Text(Arc::new(Phrase::plain(&words.next().unwrap().to_string()))),
                })
                .collect(),
            ..Row::default()
        };
        let mut one = Tab {
            name: "表 一".into(),
            rows: (0..3).map(row).collect(),
            columns: vec![Column {
                first: 1,
                last: 1,
                width: Some(40.0),
                hidden: true,
                style: None,
            }],
            default_width: 40.0,
            default_height: 15.0,
            merges: vec![Area {
                r0: 1,
                c0: 0,
                r1: 2,
                c1: 0,
            }],
            notes: vec![Note {
                at: (2, 2),
                text: "壬上有批注".into(),
            }],
            links: vec![
                (Area::one(0, 0), "#'二.表'!B2:C3".into()),
                (Area::one(0, 2), "#名字".into()),
                (Area::one(1, 2), "file:///c:/a.exe".into()),
            ],
            ..Tab::default()
        };
        let mut two = Tab {
            name: "二.表".into(),
            default_width: 40.0,
            default_height: 15.0,
            ..Tab::default()
        };
        one.lay_out(&[Default::default()], (0, 0), &[]);
        two.lay_out(&[Default::default()], (0, 0), &[]);
        let mut book = Book::of(vec![one, two]);
        book.names.insert("名字".into(), "'表 一'!$C$2".into());
        book.into_pages()
    }

    #[test]
    fn columns_can_be_dragged() {
        let g = grid();
        let mut p = g.tabs()[0].clone();
        assert_eq!(p.hidden, (0, 1));
        assert_eq!((p.columns.at(1), p.columns.at(2)), (40.0, 40.0));
        // 把藏着的第二列拉出来。
        let xs = p.widen(1, 25.0);
        assert_eq!((xs[1], xs[2], xs[3]), (40.0, 65.0, 105.0));
        assert_eq!((p.columns.find(50.0), p.hidden), (1, (0, 0)));
        // 图形跟着它左边那一列走。
        let t = &g.book.tabs[0];
        assert_eq!(t.slip(&Rect::new(5.0, 0.0, 90.0, 9.0), &xs), 0.0);
        assert_eq!(t.slip(&Rect::new(45.0, 0.0, 90.0, 9.0), &xs), 25.0);
        // 双击：越长的字要越宽。
        assert!(g.fit(0, 0, 0..3) > 15.0 && g.fit(0, 0, 0..3) < 40.0);
    }

    #[test]
    fn copies_what_is_seen() {
        let g = grid();
        let c = CancelToken::new();
        let all = g.text(0, [0, 0, 999, 999], &c);
        assert_eq!(all.as_deref(), Some("甲\t丙\n丁\t己\n\t壬\n"));
        assert_eq!(g.text(0, [2, 2, 2, 2], &c).as_deref(), Some("壬"));
    }

    #[test]
    fn words_in_a_text_box_can_be_found_and_read() {
        use super::super::grid::Drawn;
        let mut g = grid();
        g.book.tabs[1].things.push(Thing {
            at: Rect::new(50.0, 20.0, 110.0, 50.0),
            what: Drawn::Art(0),
            link: None,
            text: "框里的字\n第二段".into(),
        });
        let what = Needle::new("第二").unwrap();
        let hits = |rows| g.find(1, rows, &what, &CancelToken::new()).unwrap();
        assert_eq!(hits(0..4000), (vec![(1, 1)], true));
        assert_eq!(hits(2..4000), (vec![], false));
        let at = [50.0, 20.0, 110.0, 50.0];
        let label = Some(("框里的字\n第二段", at));
        assert_eq!(g.labelled(1, (1, 1), &what, None), label);
        assert_eq!(g.labelled(1, (1, 0), &what, None), None);
        assert_eq!(g.label(1, (60.0, 45.0), None), label);
        assert_eq!(g.label(1, (10.0, 45.0), None), None);
    }

    #[test]
    fn finds_cells_and_notes_but_not_hidden_ones() {
        let g = grid();
        let find = |s: &str| {
            g.find(0, 0..4000, &Needle::new(s).unwrap(), &CancelToken::new())
                .unwrap()
        };
        assert_eq!(find("己"), (vec![(1, 2)], true));
        assert_eq!(find("批注"), (vec![(2, 2)], true));
        assert_eq!(find("壬"), (vec![(2, 2)], true));
        // 藏起来的列，和压在合并格子底下的。
        assert_eq!(find("戊").0, vec![]);
        assert_eq!(find("庚").0, vec![]);
        let what = Needle::new("甲").unwrap();
        assert_eq!(
            g.find(1, 0..4000, &what, &CancelToken::new()),
            Some((vec![], false))
        );
    }

    #[test]
    fn links_lead_to_cells() {
        let g = grid();
        let jump = |r, c| g.jump(0, (r, c), (-1.0, -1.0), None);
        assert_eq!(jump(0, 0), Some(Jump::Cells(1, [1, 1, 2, 2])));
        assert_eq!(jump(0, 2), Some(Jump::Cells(0, [1, 2, 1, 2])));
        assert_eq!(jump(1, 2), None);
        let to = |s: &str| g.aim(s, 1);
        assert_eq!(to("#B3"), Some(Jump::Cells(1, [2, 1, 2, 1])));
        assert_eq!(to("#二.表.A1"), Some(Jump::Cells(1, [0, 0, 0, 0])));
        assert_eq!(to("#[书.xlsx]表 一!A1"), Some(Jump::Cells(0, [0; 4])));
        assert_eq!(to("#表 一"), Some(Jump::Cells(0, [0; 4])));
        assert_eq!(to("#没有!A1"), None);
        assert_eq!(to("www.a.b"), Some(Jump::Web("http://www.a.b".into())));
    }

    #[test]
    fn rows_paste_back_into_a_table() {
        let mut r = Rows::new(true);
        r.row(["一", "二\n三", "\"引\""].into_iter());
        r.row(["", "x", "a\"b"].into_iter());
        let want = "一\t\"二\n三\"\t\"\"\"引\"\"\"\n\tx\ta\"b\n";
        assert_eq!(r.done().as_deref(), Some(want));
        // 只有一格的，原样。
        let mut r = Rows::new(false);
        r.row(["二\n三"].into_iter());
        assert_eq!(r.done().as_deref(), Some("二\n三"));
    }

    #[test]
    fn numbers_are_found_without_their_commas() {
        let what = Needle::new("1234.5").unwrap();
        assert!(matches(&what, "¥1,234.50"));
        assert!(!matches(&what, "1,234 或 1,234.5"));
        assert!(matches(&Needle::new("1,234").unwrap(), "1,234.50"));
    }

    #[test]
    fn counts_what_is_selected() {
        let mut t = Tally::default();
        for v in [Some(-2.0), None, Some(5.0)] {
            t.add(v);
        }
        assert_eq!((t.filled, t.numbers, t.sum), (3, 2, 3.0));
        assert_eq!((t.least, t.most), (-2.0, 5.0));
    }
}
