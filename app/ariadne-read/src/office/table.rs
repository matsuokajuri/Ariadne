//! 把工作表当一整张看：不分页，要哪一块画哪一块，还能问某一格里写了什么。

use std::sync::Arc;

use specular_core::CancelToken;
use specular_drawpage::kurbo::Rect;

use super::grid::{Area, Cell, Grid, Tab, Value, letters};
use super::{format, formula};
use crate::page::Sheet;
use crate::pixels::Rgba;

/// 冻结的行列占得比这还多（点），就不冻结了，不然没有地方滚。
const MOST_FROZEN: f64 = 330.0;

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
#[derive(Clone, Debug)]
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
        cancel: &CancelToken,
    ) -> Option<Rgba>;
    fn spot(&self, tab: usize, row: u64, column: u64) -> Spot;
    /// 上、左、下、右，都算在内。
    fn tally(&self, tab: usize, area: [u64; 4], cancel: &CancelToken) -> Tally;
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
        cancel: &CancelToken,
    ) -> Option<Rgba> {
        let (w, h) = (f64::from(size.0) / k, f64::from(size.1) / k);
        let area = Rect::new(at.0, at.1, at.0 + w, at.1 + h);
        paint(self.block(tab, area)?, k, size, cancel)
    }

    fn spot(&self, tab: usize, row: u64, column: u64) -> Spot {
        let mut out = Spot {
            name: name(row, column),
            area: [row, column, row, column],
            ..Spot::default()
        };
        let Some(t) = self.book.tabs.get(tab) else {
            return out;
        };
        let (mut r, mut c) = (row as u32, column as u32);
        if let Some(m) = t.merges.iter().find(|m| m.has(r, c)) {
            let Area { r0, c0, r1, c1 } = *m;
            (r, c) = (r0, c0);
            out.area = [r0, c0, r1, c1].map(u64::from);
            out.name = name(r0.into(), c0.into());
        }
        if let Some(cell) = t.cell(r, c) {
            out.text = self.say(t, r, cell).0;
        }
        out.formula = t.formula(r, c);
        out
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
            for cell in &row.cells {
                if (c0..=c1).contains(&u32::from(cell.col)) && !matches!(cell.value, Value::Blank) {
                    out.add(self.say(t, row.n, cell).1);
                }
            }
        }
        out
    }
}

impl Grid {
    /// 这一格显示成什么；是数的话，也给出这个数。
    fn say(&self, tab: &Tab, r: u32, cell: &Cell) -> (String, Option<f64>) {
        let book = &self.book;
        let style = book.styles.get(cell.style as usize);
        let code = style.map_or("", |s| &s.code);
        let number = |v: f64| (format::show(v, code, book.old_mac).text, Some(v));
        let yes = |b: bool| (if b { "TRUE" } else { "FALSE" }.to_owned(), None);
        match &cell.value {
            Value::Blank => Default::default(),
            Value::Number(v) => number(*v),
            Value::Text(t) => (t.text.to_string(), None),
            Value::Bool(b) => yes(*b),
            Value::Error(e) => (e.to_string(), None),
            Value::Formula(f) => {
                match formula::evaluate(f, book, tab, r, cell.col.into()) {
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
