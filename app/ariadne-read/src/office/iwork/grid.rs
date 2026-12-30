//! 新版的表格：格子一行一条，压成一段段字节；字、样式、格式另外存着，按编号去查。

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::code;
use super::iwa::Msg;
use super::model::*;
use super::newer::{New, stroke, up};
use super::nine::words;

/// 一格里写着什么，编号都还没有查。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Raw {
    pub kind: u8,
    pub number: Option<f64>,
    pub plain: Option<f64>,
    pub date: Option<f64>,
    pub text: Option<u32>,
    pub rich: Option<u32>,
    pub style: Option<u32>,
    pub letters: Option<u32>,
    /// 数、货币、日期、时长的格式。
    pub codes: [Option<u32>; 4],
    pub remark: Option<u32>,
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (a, b) = self.0.split_first_chunk::<N>()?;
        self.0 = b;
        Some(*a)
    }

    fn id(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn real(&mut self) -> Option<f64> {
        self.take().map(f64::from_le_bytes)
    }
}

/// 十进制的浮点数，十六个字节。
pub fn decimal(b: [u8; 16]) -> f64 {
    let whole = u128::from_le_bytes(b);
    let power = ((whole >> 113) & 0x3FFF) as i32 - 0x1820;
    let digits = whole & ((1 << 113) - 1);
    let v: f64 = format!("{digits}e{power}").parse().unwrap_or(0.0);
    if b[15] & 0x80 != 0 { -v } else { v }
}

/// 2014 年起的一格。
pub fn cell(b: &[u8]) -> Option<Raw> {
    let head = b.get(..12)?;
    if head[0] != 5 {
        return None;
    }
    let mut r = Raw {
        kind: head[1],
        ..Raw::default()
    };
    let has = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
    let mut b = Bytes(&b[12..]);
    if has & 1 != 0 {
        r.number = Some(decimal(b.take()?));
    }
    if has & 2 != 0 {
        r.plain = Some(b.real()?);
    }
    if has & 4 != 0 {
        r.date = Some(b.real()?);
    }
    for bit in 3..=19 {
        if has & (1 << bit) == 0 {
            continue;
        }
        let id = Some(b.id()?);
        match bit {
            3 => r.text = id,
            4 => r.rich = id,
            5 => r.style = id,
            6 => r.letters = id,
            13..=16 => r.codes[bit - 13] = id,
            19 => r.remark = id,
            _ => {}
        }
    }
    Some(r)
}

/// 更早的一格：各项的次序不一样，数是普通的双精度。
pub fn early(b: &[u8]) -> Option<Raw> {
    let head = b.get(..12)?;
    if head[0] == 0 || head[0] > 4 {
        return None;
    }
    let mut r = Raw {
        kind: head[1],
        ..Raw::default()
    };
    let has = u16::from_le_bytes([head[4], head[5]]);
    let mut b = Bytes(&b[12..]);
    for bit in [
        0x2, 0x80, 0x400, 0x800, 0x4, 0x8, 0x1000, 0x10, 0x20, 0x40, 0x200,
    ] {
        if has & bit == 0 {
            continue;
        }
        match bit {
            0x20 => r.plain = Some(b.real()?),
            0x40 => r.date = Some(b.real()?),
            _ => {
                let id = Some(b.id()?);
                match bit {
                    0x2 => r.style = id,
                    0x80 => r.letters = id,
                    0x4 => r.codes = [id; 4],
                    0x1000 => r.remark = id,
                    0x10 => r.text = id,
                    0x200 => r.rich = id,
                    _ => {}
                }
            }
        }
    }
    Some(r)
}

/// 一行里各格从哪里开始；没有的那一列是空的。
fn starts(b: &[u8], wide: bool) -> impl Iterator<Item = (usize, usize)> {
    let k = if wide { 4 } else { 1 };
    b.as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .filter_map(move |(i, c)| {
            let v = usize::from(u16::from_le_bytes(*c));
            // 宽的那种，最高一位也用上了，只有全 1 是空的。
            let none = if wide { v == 0xFFFF } else { v >= 0x8000 };
            (!none).then_some((i, v * k))
        })
}

/// 合并的格子：行和列压在四个字节里。
fn packed(m: &Msg, f: u32) -> Option<(u32, u32)> {
    let p = m.msg(f)?;
    if let (Some(c), Some(r)) = (p.whole(2), p.whole(3)) {
        return Some((r as u32, c as u32));
    }
    let v = p.whole(1)? as u32;
    Some((v & 0xFFFF, v >> 16))
}

/// 新一些的把合并写成公式里的一块区域：列从几到几、行从几到几。
fn tract(m: &Msg, deep: usize) -> Option<(u32, u32, u32, u32)> {
    let range = |f: u32| {
        let all = m.msgs(f);
        let [r] = &all[..] else { return None };
        let a = r.whole(1)?;
        let b = r.whole(2).unwrap_or(a);
        (r.only(&[1, 2]) && b >= a && b < 1 << 20).then_some((a as u32, b as u32))
    };
    if m.only(&[1, 2, 3, 4, 5])
        && let (Some(c), Some(r)) = (range(3), range(4))
    {
        return Some((r.0, c.0, r.1 - r.0 + 1, c.1 - c.0 + 1));
    }
    if deep > 12 {
        return None;
    }
    m.inner().iter().find_map(|k| tract(k, deep + 1))
}

/// 数字格式。
pub fn number_code(f: &Msg) -> Option<String> {
    let places = f.whole(2).filter(|p| *p <= 30).map(|p| p as u32);
    let mut d = code::Digits {
        places,
        comma: f.flag(5) == Some(true),
        minus: f.whole(4).unwrap_or(0).min(3) as u32,
        before: String::new(),
        after: String::new(),
    };
    match f.whole(1)? {
        257 => {
            d.before = code::currency(&f.text(3).unwrap_or_default());
            Some(d.code())
        }
        258 => {
            d.after = "%".to_owned();
            Some(d.code())
        }
        259 => Some(code::science(places)),
        261 => f.text(14).map(|t| code::date(&t)),
        262 => Some(code::fraction(f.whole(11).map_or(-3, |v| v as i32))),
        // 小数位按数字自己的来，又没有别的的，就是常规。
        256 if places.is_some() || d.comma || d.minus > 0 => Some(d.code()),
        _ => None,
    }
}

/// 样式、字、格式各存成一张表：编号 → 内容。
struct Lists(HashMap<u32, Msg>);

impl Lists {
    fn read(n: &New, store: &Msg, f: u32) -> Lists {
        let mut out = HashMap::new();
        if let Some(t) = n.pool.at(store, f) {
            let mut all = t.msgs(3);
            for s in t.tos(4) {
                all.extend(n.pool.get(s).map(|s| s.msgs(3)).unwrap_or_default());
            }
            for e in all {
                if let Some(k) = e.whole(1) {
                    out.insert(k as u32, e);
                }
            }
        }
        Lists(out)
    }

    fn get(&self, k: Option<u32>) -> Option<&Msg> {
        self.0.get(&k?)
    }
}

/// 表格的哪一块。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    Body,
    Row,
    Column,
    Foot,
}

type Edges = [Option<Option<Edge>>; 4];

/// 一格的位置决定的样子：哪一块，隔行的底色，四边是不是在边上。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Place {
    part: Part,
    odd: bool,
    top: Rim,
    bottom: Rim,
    left: Rim,
    right: Rim,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Rim {
    /// 整张表的边。
    Out,
    /// 标题和正文之间。
    Head,
    Foot,
    In,
    /// 由旁边那一格画。
    None,
}

struct Table<'n, 'a> {
    n: &'n New<'a>,
    style: Vec<Msg>,
    /// 四块各自的格子样式、字的样式。
    usual: [(u64, u64); 4],
    styles: Lists,
    made: HashMap<(Option<u32>, Option<u32>, Place), Arc<CellStyle>>,
}

impl Table<'_, '_> {
    /// 表格样式里的一条线；那一类线整个关掉的不画。
    fn line(&self, f: u32, seen: u32) -> Option<Edge> {
        let on = |m: &Msg| m.flag(seen);
        if self.style.iter().find_map(on) == Some(false) {
            return None;
        }
        self.style
            .iter()
            .find_map(|m| m.msg(f))
            .as_ref()
            .and_then(stroke)
    }

    fn rim(&self, r: Rim, part: Part, flat: bool) -> Option<Edge> {
        let (border, across, down) = match part {
            Part::Body => (if flat { 59 } else { 58 }, 61, 60),
            Part::Row => (47, 48, 49),
            Part::Column => (50, 52, 53),
            Part::Foot => (55, 56, 57),
        };
        match r {
            Rim::None => None,
            Rim::Out => self.line(border, 38),
            Rim::Head if flat => self.line(46, 35),
            Rim::Head => self.line(51, 36),
            Rim::Foot => self.line(54, 37),
            Rim::In if flat => self.line(across, 34),
            Rim::In => self.line(down, 33),
        }
    }

    fn look(&mut self, style: Option<u32>, letters: Option<u32>, at: Place) -> Arc<CellStyle> {
        let key = (style, letters, at);
        if let Some(s) = self.made.get(&key) {
            return Arc::clone(s);
        }
        let usual = self.usual[at.part as usize];
        let id = |k: Option<u32>, or: u64| self.styles.get(k).and_then(|e| e.to(4)).unwrap_or(or);
        let l = self.n.layers(id(style, usual.0), &[11]);
        let text = id(letters, usual.1);
        let first = |f: u32| l.iter().find_map(|m| m.msg(f));
        let mut fill = first(1).and_then(|f| self.n.fill(&f));
        let banded = self.style.iter().find_map(|m| m.flag(1)) == Some(true);
        if fill.is_none() && at.odd && banded {
            let band = self.style.iter().find_map(|m| m.msg(2));
            fill = band.and_then(|f| self.n.fill(&f));
        }
        let own = |f: u32| first(f).map(|s| stroke(&s));
        let rims = [
            (13, at.left, false),
            (10, at.top, true),
            (11, at.right, false),
            (12, at.bottom, true),
        ];
        let s = Arc::new(CellStyle {
            look: self.n.look(text),
            form: self.n.form(text),
            fill,
            up: up(l.iter().find_map(|m| m.whole(8))),
            pad: first(9).map(|p| [1, 2, 3, 4].map(|f| p.num(f).unwrap_or(0.0))),
            wrap: l.iter().find_map(|m| m.flag(3)) == Some(true),
            edges: rims.map(|(f, r, flat)| own(f).unwrap_or_else(|| self.rim(r, at.part, flat))),
        });
        self.made.insert(key, Arc::clone(&s));
        s
    }
}

impl New<'_> {
    pub fn grid(&self, info: &Msg) -> Option<Grid> {
        let m = self.pool.at(info, 2)?;
        let store = m.msg(4)?;
        let count = |f: u32| usize::try_from(m.whole(f).unwrap_or(0)).unwrap_or(usize::MAX);
        let (rows, cols) = (count(6), count(7));
        if rows == 0 || cols == 0 || rows > 1 << 20 || cols > 16_384 {
            return None;
        }
        let heads = (count(9).min(rows), count(10).min(cols));
        let feet = count(11).min(rows - heads.0);
        let usual = |f: u32, or: f64| m.num(f).filter(|v| *v > 0.0).unwrap_or(or);
        let mut out = Grid {
            name: m.text(8).unwrap_or_default(),
            titled: m.flag(22) == Some(true),
            columns: vec![usual(17, 98.0); cols],
            rows: vec![
                Tall {
                    high: usual(16, 20.0),
                    hidden: false,
                };
                rows
            ],
            heads,
            cells: BTreeMap::new(),
            spans: Vec::new(),
        };
        self.sizes(&store, &mut out);
        let list = |f: u32| Lists::read(self, &store, f);
        let (texts, rich, notes) = (list(4), list(17), list(19));
        let codes = Lists(list(11).0.into_iter().chain(list(22).0).collect());
        let mut table = Table {
            n: self,
            style: self.layers(m.to(3).unwrap_or(0), &[11]),
            usual: [(18, 24), (19, 25), (20, 26), (21, 27)]
                .map(|(a, b)| (m.to(a).unwrap_or(0), m.to(b).unwrap_or(0))),
            styles: list(5),
            made: HashMap::new(),
        };
        let place = |r: usize, c: usize| {
            let part = if r < heads.0 {
                Part::Row
            } else if r >= rows - feet {
                Part::Foot
            } else if c < heads.1 {
                Part::Column
            } else {
                Part::Body
            };
            let only = |last: bool| if last { Rim::Out } else { Rim::None };
            Place {
                part,
                odd: part == Part::Body && (r - heads.0) % 2 == 1,
                top: match r {
                    0 => Rim::Out,
                    r if r == heads.0 => Rim::Head,
                    r if r == rows - feet => Rim::Foot,
                    _ => Rim::In,
                },
                bottom: only(r + 1 == rows),
                left: match c {
                    0 => Rim::Out,
                    c if c == heads.1 => Rim::Head,
                    _ => Rim::In,
                },
                right: only(c + 1 == cols),
            }
        };
        let mut read = 0usize;
        self.records(&store, |r, c, raw| {
            if r >= rows || c >= cols {
                return;
            }
            read += 1;
            let style = table.look(raw.style, raw.letters, place(r, c));
            let mut cell = Cell {
                style,
                ..Cell::default()
            };
            self.value(&raw, &texts, &rich, &codes, &mut cell);
            if let Some(n) = notes.get(raw.remark).and_then(|e| self.pool.at(e, 10)) {
                cell.remark = n.text(1).filter(|t| !t.trim().is_empty());
            }
            out.cells.insert((r as u32, c as u32), cell);
        });
        // 空着的格子也有底色和格线；太大的表只管有内容的。
        if rows * cols <= 300_000 {
            for r in 0..rows {
                for c in 0..cols {
                    out.cells
                        .entry((r as u32, c as u32))
                        .or_insert_with(|| Cell {
                            style: table.look(None, None, place(r, c)),
                            ..Cell::default()
                        });
                }
            }
        }
        self.merges(&m, &store, &mut out);
        self.borders(&m, &mut out);
        Some(out)
    }

    /// 行高、列宽、藏起来的。
    fn sizes(&self, store: &Msg, out: &mut Grid) {
        let each = |bucket: &Msg, put: &mut dyn FnMut(usize, f64, bool)| {
            for h in bucket.msgs(2) {
                let i = h.whole(1).and_then(|i| usize::try_from(i).ok());
                if let Some(i) = i {
                    let hidden = h.whole(3).unwrap_or(0) != 0;
                    put(i, h.num(2).unwrap_or(0.0).clamp(0.0, 20_000.0), hidden);
                }
            }
        };
        let buckets = store.msg(1).map(|h| h.tos(2)).unwrap_or_default();
        for b in buckets.into_iter().filter_map(|b| self.pool.get(b)) {
            each(&b, &mut |i, size, hidden| {
                if let Some(r) = out.rows.get_mut(i) {
                    if size > 0.0 {
                        r.high = size;
                    }
                    r.hidden = hidden;
                }
            });
        }
        if let Some(b) = self.pool.at(store, 2) {
            each(&b, &mut |i, size, hidden| {
                if let Some(c) = out.columns.get_mut(i) {
                    if hidden {
                        *c = 0.0;
                    } else if size > 0.0 {
                        *c = size;
                    }
                }
            });
        }
    }

    /// 所有的格子：分成一块块存着，一块最多 256 行。
    fn records(&self, store: &Msg, mut each: impl FnMut(usize, usize, Raw)) {
        let Some(tiles) = store.msg(3) else { return };
        let high = tiles.whole(2).filter(|h| *h > 0).unwrap_or(256);
        let from: HashMap<u64, u64> = store
            .msg(9)
            .map(|t| t.msgs(1))
            .unwrap_or_default()
            .iter()
            .filter_map(|n| Some((n.whole(2)?, n.whole(1).unwrap_or(0))))
            .collect();
        for t in tiles.msgs(1) {
            let id = t.whole(1).unwrap_or(0);
            let Some(tile) = self.pool.at(&t, 2) else {
                continue;
            };
            let base = from
                .get(&id)
                .copied()
                .unwrap_or_else(|| id.saturating_mul(high));
            for row in tile.msgs(5) {
                let r = base.saturating_add(row.whole(1).unwrap_or(0));
                let Ok(r) = usize::try_from(r) else { continue };
                let new = row.bytes(6).filter(|b| !b.is_empty());
                let (data, at, wide) = match new {
                    Some(b) => (b, row.bytes(7), row.flag(8) == Some(true)),
                    None => (row.bytes(3).unwrap_or(&[]), row.bytes(4), false),
                };
                for (c, at) in starts(at.unwrap_or(&[]), wide) {
                    let b = data.get(at..).unwrap_or(&[]);
                    if let Some(raw) = cell(b).or_else(|| early(b)) {
                        each(r, c, raw);
                    }
                }
            }
        }
    }

    fn value(&self, raw: &Raw, texts: &Lists, rich: &Lists, codes: &Lists, out: &mut Cell) {
        const FROM: f64 = 36892.0;
        let format = |i: usize| codes.get(raw.codes[i]).and_then(|e| e.msg(6));
        match raw.kind {
            2 | 10 => {
                let Some(v) = raw.number.or(raw.plain) else {
                    return;
                };
                out.value = Value::Number(v);
                let f = if raw.kind == 10 {
                    format(1).or_else(|| format(0))
                } else {
                    format(0)
                };
                out.code = f.as_ref().and_then(number_code);
            }
            3 => {
                let t = texts.get(raw.text).and_then(|e| e.text(3));
                out.value = t.map_or(Value::None, Value::Text);
            }
            5 => {
                let Some(d) = raw.date.or(raw.plain) else {
                    return;
                };
                // 2001 年起的秒数。
                out.value = Value::Date(FROM + d / 86400.0);
                out.code = format(2).and_then(|f| f.text(14)).map(|t| code::date(&t));
            }
            6 => out.value = Value::Bool(raw.plain.or(raw.number).unwrap_or(0.0) != 0.0),
            7 => out.value = Value::Span(raw.plain.or(raw.number).unwrap_or(0.0) / 86400.0),
            8 => out.value = Value::Error,
            9 => {
                let storage = rich
                    .get(raw.rich)
                    .and_then(|e| self.pool.at(e, 9).or_else(|| self.pool.at(e, 4)))
                    .and_then(|p| p.to(1));
                if let Some(s) = storage {
                    let t = self.story(s, &out.style.look);
                    out.value = Value::Text(words(&t));
                    out.story = Some(t);
                }
            }
            _ => {}
        }
    }

    fn merges(&self, m: &Msg, store: &Msg, out: &mut Grid) {
        let (rows, cols) = (out.rows.len() as u32, out.columns.len() as u32);
        let mut all = Vec::new();
        if let Some(map) = self.pool.at(store, 13) {
            for r in map.msgs(1) {
                if let (Some(a), Some(n)) = (packed(&r, 1), packed(&r, 2)) {
                    all.push((a.0, a.1, n.0, n.1));
                }
            }
        }
        if let Some(owner) = m.msg(47) {
            // 公式一条一块区域。
            for pair in owner.inner().iter().flat_map(|s| s.msgs(2)) {
                all.extend(tract(&pair, 0));
            }
        }
        for (r, c, h, w) in all {
            let fits = h > 0
                && w > 0
                && r.checked_add(h).is_some_and(|v| v <= rows)
                && c.checked_add(w).is_some_and(|v| v <= cols);
            if fits && (h, w) != (1, 1) && !out.spans.iter().any(|s| (s.0, s.1) == (r, c)) {
                out.spans.push((r, c, h, w));
            }
        }
    }

    /// 单独画的边线：一条线上分几段。
    fn borders(&self, m: &Msg, out: &mut Grid) {
        let Some(side) = self.pool.at(m, 49) else {
            return;
        };
        let (rows, cols) = (out.rows.len(), out.columns.len());
        let mut edges: HashMap<(u32, u32), Edges> = HashMap::new();
        // 左、右、上、下；旁边那一格的对边也跟着换。
        for (f, own, other) in [(4, 0, 2), (5, 2, 0), (6, 1, 3), (7, 3, 1)] {
            for l in side.tos(f).into_iter().filter_map(|l| self.pool.get(l)) {
                let Some(line) = l.whole(1).and_then(|v| usize::try_from(v).ok()) else {
                    continue;
                };
                for run in l.msgs(2) {
                    let edge = run.msg(3).as_ref().and_then(stroke);
                    let from = run.whole(1).unwrap_or(0).min(1 << 20) as usize;
                    let long = run.whole(2).unwrap_or(0).min(1 << 20) as usize;
                    for i in from..from + long {
                        let (r, c) = if own % 2 == 0 { (i, line) } else { (line, i) };
                        if r >= rows || c >= cols {
                            break;
                        }
                        let near = match own {
                            0 => c.checked_sub(1).map(|c| (r, c)),
                            1 => r.checked_sub(1).map(|r| (r, c)),
                            2 => Some((r, c + 1)).filter(|p| p.1 < cols),
                            _ => Some((r + 1, c)).filter(|p| p.0 < rows),
                        };
                        let mut put = |at: (usize, usize), k: usize| {
                            let at = (at.0 as u32, at.1 as u32);
                            edges.entry(at).or_default()[k] = Some(edge);
                        };
                        put((r, c), own);
                        if let Some(n) = near {
                            put(n, other);
                        }
                    }
                }
            }
        }
        apply(out, edges);
    }
}

/// 换掉一些格子的边线；换完一样的共用一份。
pub fn apply(out: &mut Grid, edges: HashMap<(u32, u32), Edges>) {
    let mut same: HashMap<(usize, String), Arc<CellStyle>> = HashMap::new();
    let mut kept = Vec::new();
    for (at, e) in edges {
        let cell = out.cells.entry(at).or_default();
        // 原来那份留着，免得地址被别的占去。
        kept.push(Arc::clone(&cell.style));
        let key = (Arc::as_ptr(&cell.style) as usize, format!("{e:?}"));
        let style = same.entry(key).or_insert_with(|| {
            let mut s = (*cell.style).clone();
            for (k, v) in e.iter().enumerate() {
                if let Some(v) = v {
                    s.edges[k] = *v;
                }
            }
            Arc::new(s)
        });
        cell.style = Arc::clone(style);
    }
}
