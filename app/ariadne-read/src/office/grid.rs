//! 电子表格的样子和画法。
//!
//! 一张工作表切成一页一页，像在屏幕上看到的那样：有列标和行号，冻结的行列每页都在。
//! 翻到哪页才画哪页，几十万行也能马上翻到底。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use specular_core::CancelToken;
use specular_decode::{ContentsEntry, Result};
use specular_drawpage::kurbo::{Affine, BezPath, Point, Rect, Shape};
use specular_drawpage::{Image, Op, Paint, Stop};

use super::art::{Art, missing, moved};
use super::format::{self, Shown};
use super::formula::{self, Formula, Value as Answer};
use super::looks::{self, Pivot, Worn};
use super::rules::{Bar, Effect, Rule};
use super::xlsx::mix;
use crate::page::{Mark, Pages, Rgba, Sheet, WHITE, line, marks_to_ops, shifted};
use crate::typeset::{Align, Line, Look, Setting, Type, quoted, setter};

/// 列标那一条的高度。
const STRIP: f64 = 17.0;
const STRIP_BACK: Rgba = [243, 244, 246, 255];
const STRIP_LINE: Rgba = [208, 211, 216, 255];
const STRIP_INK: Rgba = [98, 103, 112, 255];
const GRID: Rgba = [218, 220, 224, 255];
/// 冻结窗格的分界线。
const FREEZE: Rgba = [150, 155, 163, 255];

/// 一页里内容最宽多少，再宽就把右边的列放到下一页。
pub const WIDEST: f64 = 1400.0;
/// 小表格也给这么大一张纸，不然几个格子会撑满屏幕。
const LEAST: (f64, f64) = (640.0, 420.0);
/// 格子里的字离边线多远。
const PAD: f64 = 2.2;
/// 一格最多排多少字节的文字；Excel 的一格最多三万多字。
const LONGEST: usize = 100_000;

/// 一块格子，两头都算。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Area {
    pub r0: u32,
    pub c0: u32,
    pub r1: u32,
    pub c1: u32,
}

impl Area {
    pub fn one(r: u32, c: u32) -> Area {
        Area {
            r0: r,
            c0: c,
            r1: r,
            c1: c,
        }
    }
    pub fn has(&self, r: u32, c: u32) -> bool {
        (self.r0..=self.r1).contains(&r) && (self.c0..=self.c1).contains(&c)
    }
    pub fn meets(&self, o: &Area) -> bool {
        self.r0 <= o.r1 && o.r0 <= self.r1 && self.c0 <= o.c1 && o.c0 <= self.c1
    }

    /// `B2:D5`、`$A$1`、`C:C`、`3:7`。
    pub fn parse(s: &str) -> Option<Area> {
        let (a, b) = s.split_once(':').unwrap_or((s, s));
        let one = |s: &str| -> Option<(Option<u32>, Option<u32>)> {
            let s = s.replace('$', "");
            let n = s.bytes().take_while(u8::is_ascii_alphabetic).count();
            let (letters, digits) = s.split_at(n);
            let col = letters.bytes().try_fold(0u32, |v, b| {
                v.checked_mul(26)?
                    .checked_add(u32::from(b.to_ascii_uppercase() - b'A') + 1)
            });
            let col = if letters.is_empty() {
                None
            } else {
                Some(col.filter(|c| *c <= 16384)? - 1)
            };
            let row = if digits.is_empty() {
                None
            } else {
                Some(
                    digits
                        .parse::<u32>()
                        .ok()
                        .filter(|r| (1..=1_048_576).contains(r))?
                        - 1,
                )
            };
            (col.is_some() || row.is_some()).then_some((row, col))
        };
        let ((ra, ca), (rb, cb)) = (one(a)?, one(b)?);
        // 只写一个 `A` 或 `3` 的不是地址。
        if !s.contains(':') && (ra.is_none() || ca.is_none()) {
            return None;
        }
        let (r0, r1) = (ra.unwrap_or(0), rb.unwrap_or(1_048_575));
        let (c0, c1) = (ca.unwrap_or(0), cb.unwrap_or(16383));
        Some(Area {
            r0: r0.min(r1),
            c0: c0.min(c1),
            r1: r0.max(r1),
            c1: c0.max(c1),
        })
    }
}

/// 列号变成字母：0 → A，26 → AA。
pub fn letters(mut c: u32) -> String {
    let mut v = Vec::new();
    loop {
        v.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    v.iter().rev().map(|b| *b as char).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub name: Arc<str>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// 下划线的样子：0 单线，1 双线，2、3 是会计用的单线、双线（和格子一样宽）。
    pub rule: u8,
    pub strike: bool,
    pub color: Rgba,
    /// 没有专门指定颜色，表格样式可以改。
    pub auto: bool,
    /// 上标 1，下标 -1。
    pub shift: i8,
}

impl Default for Face {
    fn default() -> Face {
        Face {
            name: "Calibri".into(),
            size: 11.0,
            bold: false,
            italic: false,
            underline: false,
            rule: 0,
            strike: false,
            color: [0, 0, 0, 255],
            auto: true,
            shift: 0,
        }
    }
}

impl Face {
    /// Excel 里这种字体一行占多高，用多行的格子一种种量出来的；没量过的没有。
    fn pitch(&self) -> Option<f64> {
        let k = match self.name.to_ascii_lowercase().as_str() {
            "yu gothic" | "游ゴシック" | "yu gothic medium" | "yu gothic light" => 1.61,
            "yu mincho" | "游明朝" => 1.6,
            "meiryo" | "メイリオ" => 1.555,
            "ms pgothic"
            | "ms gothic"
            | "ms ui gothic"
            | "ms pmincho"
            | "ms mincho"
            | "ｍｓ ｐゴシック"
            | "ｍｓ ゴシック"
            | "ｍｓ ｐ明朝"
            | "ｍｓ 明朝" => 1.14,
            "宋体" | "simsun" | "新宋体" | "nsimsun" | "楷体" | "kaiti" | "黑体" | "simhei"
            | "仿宋" | "fangsong" => 1.25,
            "微软雅黑" | "microsoft yahei" | "微软雅黑 light" => 1.35,
            "等线" | "dengxian" | "等线 light" => 1.235,
            "malgun gothic" | "맑은 고딕" => 1.415,
            "microsoft jhenghei" | "微軟正黑體" => 1.265,
            "meiryo ui" => 1.32,
            "yu gothic ui" | "segoe ui" => 1.4,
            "calibri" | "times new roman" | "trebuchet ms" => 1.265,
            "arial" | "cambria" | "georgia" => 1.22,
            "tahoma" | "verdana" => 1.2,
            "consolas" => 1.25,
            "courier new" => 1.28,
            "aptos narrow" | "aptos" => 1.305,
            _ => return None,
        };
        Some(f64::from(self.size) * k + 0.5)
    }

    fn look(&self, k: f32) -> Look {
        let name: Arc<str> = quoted(&self.name).into();
        let small = if self.shift == 0 { 1.0 } else { 0.65 };
        Look {
            latin: Arc::clone(&name),
            east: name,
            weight: if self.bold { 700.0 } else { 400.0 },
            italic: self.italic,
            color: self.color,
            underline: self.underline,
            strike: self.strike,
            shift: -f32::from(self.shift)
                * self.size
                * k
                * if self.shift > 0 { 0.35 } else { 0.12 },
            ..Look::new(self.size * k * small)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dash {
    Solid,
    Dotted,
    Dashed,
    DashDot,
    DashDotDot,
    Double,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub width: f32,
    pub dash: Dash,
    pub color: Rgba,
}

impl Edge {
    /// 写明了没有线：挡住下面样式里的线。
    pub const NONE: Edge = Edge {
        width: 0.0,
        dash: Dash::Solid,
        color: [0; 4],
    };

    pub fn thin(color: Rgba) -> Edge {
        Edge {
            width: 0.75,
            dash: Dash::Solid,
            color,
        }
    }

    pub fn thick(self, width: f32) -> Edge {
        Edge { width, ..self }
    }

    fn weight(&self) -> f32 {
        self.width
            + if self.dash == Dash::Solid { 0.1 } else { 0.0 }
            + if self.dash == Dash::Double { 0.3 } else { 0.0 }
    }

    fn draw(&self, a: (f64, f64), b: (f64, f64), out: &mut Vec<Mark>) {
        let p = |v: (f64, f64)| (v.0 as f32, v.1 as f32);
        if self.dash == Dash::Double {
            // 顺着线的方向往两边各让开一点。
            let (dx, dy) = if (a.1 - b.1).abs() < 0.01 {
                (0.0, 0.75)
            } else {
                (0.75, 0.0)
            };
            for k in [-1.0, 1.0] {
                out.push(line(
                    p((a.0 + dx * k, a.1 + dy * k)),
                    p((b.0 + dx * k, b.1 + dy * k)),
                    0.6,
                    &[],
                    self.color,
                ));
            }
            return;
        }
        let dash: &[f64] = match self.dash {
            Dash::Dotted => &[1.2, 1.2],
            Dash::Dashed => &[4.0, 2.0],
            Dash::DashDot => &[5.0, 2.0, 1.5, 2.0],
            Dash::DashDotDot => &[5.0, 2.0, 1.5, 2.0, 1.5, 2.0],
            _ => &[],
        };
        out.push(line(p(a), p(b), self.width, dash, self.color));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(Rgba),
    /// 角度（度，0 从左到右），或者从中间往外。
    Gradient {
        angle: Option<f64>,
        stops: Vec<(f32, Rgba)>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Across {
    #[default]
    General,
    Left,
    Center,
    Right,
    Fill,
    Justify,
    /// 分散：每一行都撑满。
    Spread,
    /// 在后面的空格子之间居中。
    Span,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Down {
    Top,
    Middle,
    #[default]
    Bottom,
}

/// 一种单元格的格式。
#[derive(Clone, Debug, Default)]
pub struct Style {
    pub face: Arc<Face>,
    pub fill: Option<Fill>,
    /// 左、上、右、下。
    pub edges: [Option<Edge>; 4],
    /// 斜线：样子、`/`、`\`。
    pub diagonal: Option<(Edge, bool, bool)>,
    pub code: Arc<str>,
    pub across: Across,
    pub down: Down,
    /// 上下撑满：几行字均匀分开。
    pub spread: bool,
    /// 对错显示成复选框。
    pub check: bool,
    pub wrap: bool,
    pub shrink: bool,
    /// 转多少度，逆时针为正；255 是竖着一个字一行。
    pub turn: i16,
    /// 缩进几级；再加几点（开放文档直接写长度）。
    pub indent: u8,
    pub pad: f32,
}

/// 盖在格式上面的改动：条件格式、表格样式的一部分。
#[derive(Clone, Debug, Default)]
pub struct Diff {
    pub color: Option<Rgba>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub fill: Option<Fill>,
    pub edges: [Option<Edge>; 4],
    /// 里面的横线、竖线，只有表格样式有。
    pub inner: [Option<Edge>; 2],
    pub code: Option<Arc<str>>,
}

/// 从第几个字节到第几个，用什么字体。
type Run = (Range<usize>, Option<Face>);

/// 一段文字，可能分成几种字体。
#[derive(Debug)]
pub struct Phrase {
    pub text: Box<str>,
    pub runs: Vec<Run>,
}

impl Phrase {
    pub fn plain(s: &str) -> Phrase {
        Phrase {
            text: s.into(),
            runs: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Value {
    Blank,
    Number(f64),
    Text(Arc<Phrase>),
    Bool(bool),
    Error(Box<str>),
    /// 只存了公式，没存算好的结果。
    Formula(Arc<Formula>),
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub col: u32,
    pub style: u32,
    pub value: Value,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub n: u32,
    pub height: Option<f32>,
    pub hidden: bool,
    /// 整行的格式。
    pub style: Option<u32>,
    pub cells: Vec<Cell>,
}

impl Row {
    pub fn cell(&self, c: u32) -> Option<&Cell> {
        self.cells
            .binary_search_by_key(&c, |x| x.col)
            .ok()
            .map(|i| &self.cells[i])
    }
}

#[derive(Clone, Debug)]
pub struct Column {
    pub first: u32,
    pub last: u32,
    /// 点；没写就用默认的。
    pub width: Option<f64>,
    pub hidden: bool,
    pub style: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub area: Area,
    pub header: bool,
    pub total: bool,
    pub first: bool,
    pub last: bool,
    pub row_bands: bool,
    pub col_bands: bool,
    pub look: Arc<looks::Look>,
    /// 是数据透视表的话，它的结构。
    pub pivot: Option<Pivot>,
    pub name: String,
    pub columns: Vec<String>,
}

/// 浮在格子上面的东西的位置。
#[derive(Clone, Copy, Debug)]
pub enum Anchor {
    /// 从哪格的哪个位置，到哪格的哪个位置：列、偏移、行、偏移（点）。
    Two((u32, f64, u32, f64), (u32, f64, u32, f64)),
    /// 同上，但偏移是占那一格的比例。
    Part((u32, f64, u32, f64), (u32, f64, u32, f64)),
    One((u32, f64, u32, f64), f64, f64),
    /// 从哪格的左上角挪多少，可以挪到格子外面去；多宽、多高。
    Loose((u32, f64, u32, f64), f64, f64),
    Fixed(f64, f64, f64, f64),
}

#[derive(Clone, Debug)]
pub enum Drawn {
    /// 第几张图片；裁掉的四边（左、上、右、下，占比）、转角、翻转。
    Picture {
        index: usize,
        crop: [f64; 4],
        turn: f64,
        flip: (bool, bool),
        /// 放在格子里的：不变形，居中放下。
        fit: bool,
    },
    /// 图表和形状：排好的画里的第几幅。
    Art(u32),
}

#[derive(Clone, Debug)]
pub struct Thing {
    pub at: Rect,
    pub what: Drawn,
    /// 点它去哪儿。
    pub link: Option<Arc<str>>,
    /// 上面写着的字，一行一段。
    pub text: String,
}

/// 一格的批注。
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub at: (u32, u32),
    pub text: String,
}

/// 迷你图。
#[derive(Clone, Debug)]
pub struct Spark {
    pub at: (u32, u32),
    /// 0 折线，1 柱形，2 盈亏。
    pub kind: u8,
    pub values: Vec<Option<f64>>,
    /// 数据在哪儿。
    pub from: String,
    pub color: Rgba,
    /// 折线多粗，点。
    pub weight: f64,
    /// 最高、最低、第一个、最后一个、负的、每一个：要标出来的用什么颜色。
    pub marks: [Option<Rgba>; 6],
    pub axis: Option<Rgba>,
    /// 空格子：断开、当作零、接着连。
    pub empty: Empty,
    /// 从右往左画。
    pub turned: bool,
    /// 自己定的上下限。
    pub range: (Option<f64>, Option<f64>),
    /// 第几组；下限、上限是不是整组用一样的。
    pub group: (u32, bool, bool),
}

/// 迷你图遇到空格子怎么画。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Empty {
    Gap,
    #[default]
    Zero,
    Span,
}

/// 一条公式：在哪格、怎么写的、原来写在哪格（几格共用一条时）。
#[derive(Debug)]
pub struct Written {
    pub at: (u32, u32),
    pub text: Arc<str>,
    pub home: (u32, u32),
}

#[derive(Debug, Default)]
pub struct Tab {
    pub name: String,
    pub rows: Vec<Row>,
    pub columns: Vec<Column>,
    pub default_width: f64,
    pub default_height: f64,
    /// 缩进一级有多宽。
    pub indent: f64,
    /// 没写高度的行都藏着。
    pub default_hidden: bool,
    /// 没写宽度的列，让里面的数字撑开。
    pub fit: bool,
    /// 不自动换行的格子里，手动换的行也分开（LibreOffice 是这样，Excel 不是）。
    pub breaks: bool,
    /// 这张表坏了，没读全。
    pub torn: bool,
    pub merges: Vec<Area>,
    /// 冻结了几行几列。
    pub frozen: (u32, u32),
    /// 冻结的部分从第几行、第几列起。
    pub origin: (u32, u32),
    pub lines: bool,
    pub zeros: bool,
    /// 从右往左：A 列在最右边。
    pub rtl: bool,
    /// 显示公式，不显示结果。
    pub source: bool,
    /// 工作表标签的颜色。
    pub tint: Option<Rgba>,
    /// 选中这几格时给的提示（数据验证）。
    pub hints: Vec<(Area, String)>,
    /// 正在筛选的几行。
    pub sieves: Vec<(u32, u32)>,
    pub tables: Vec<Table>,
    pub rules: Vec<Rule>,
    pub sparks: Vec<Spark>,
    pub things: Vec<Thing>,
    /// 批注，按行列排好。
    pub notes: Vec<Note>,
    /// 点这几格去哪儿：网址，或者 `#工作表!A1`、`#名字`。
    pub links: Vec<(Area, Arc<str>)>,
    /// 整页就是一张图表。
    pub chart: bool,

    /// 从第几行起，行号要多加多少（大表格只装进来一页）。
    pub jump: (u32, u64),
    /// 哪格是公式算出来的，按行列排好。
    pub formulas: Vec<Written>,
    /// 一条公式算出一片的：这一片在哪，和那条公式。
    pub arrays: Vec<(Area, Arc<str>)>,

    /// 每列左边、每行上边的位置；最后多一个。
    pub xs: Vec<f64>,
    pub ys: Vec<f64>,
    pub gutter: f64,
}

/// 图形最多能把表格撑到多少列、多少行。
const MOST: (u32, u32) = (2000, 200_000);

/// 接着加格子，直到从第 `from` 格起够 `len` 长。
fn reach(v: &mut Vec<f64>, from: u32, len: f64, most: u32, one: impl Fn(u32) -> f64) {
    let mut have: f64 = v.iter().skip(from as usize).sum();
    while (have < len || v.len() <= from as usize) && v.len() < most as usize {
        let w = one(v.len() as u32);
        if v.len() >= from as usize {
            have += w;
        }
        v.push(w);
    }
}

impl Tab {
    pub fn row(&self, r: u32) -> Option<&Row> {
        // 多数表格一行挨一行，先猜位置。
        let first = self.rows.first()?.n;
        let guess = r.checked_sub(first)? as usize;
        if let Some(x) = self.rows.get(guess)
            && x.n == r
        {
            return Some(x);
        }
        self.rows
            .binary_search_by_key(&r, |x| x.n)
            .ok()
            .map(|i| &self.rows[i])
    }

    pub fn cell(&self, r: u32, c: u32) -> Option<&Cell> {
        self.row(r)?.cell(c)
    }

    /// 这一格的公式，带等号。
    pub fn formula(&self, r: u32, c: u32) -> Option<String> {
        let Ok(i) = self.formulas.binary_search_by_key(&(r, c), |f| f.at) else {
            let one = self.arrays.iter().find(|a| a.0.has(r, c))?;
            return Some(format!("={}", super::table::plainly(&one.1)));
        };
        let f = &self.formulas[i];
        let by = |a: u32, b: u32| i64::from(a) - i64::from(b);
        let text = super::table::moved(&f.text, by(r, f.home.0), by(c, f.home.1));
        Some(format!("={}", super::table::plainly(&text)))
    }

    /// 后面补上空的行列，窗口再大也是满满的格子。
    fn pad(&mut self) {
        let more = |v: &mut Vec<f64>, one: f64, least: usize, room: f64| {
            let one = if one > 1.0 { one } else { 15.0 };
            let end = v.last().copied().unwrap_or_default() + room;
            while v.len() <= least || v.last().is_some_and(|x| *x < end) {
                v.push(v.last().copied().unwrap_or_default() + one);
            }
        };
        more(&mut self.xs, self.default_width, 26, 700.0);
        more(&mut self.ys, self.default_height, 50, 500.0);
    }

    /// 列宽改成 `xs` 以后，图形跟着它左边那一列挪了多少。
    pub(super) fn slip(&self, at: &Rect, xs: &[f64]) -> f64 {
        let own = self.xs.partition_point(|x| *x <= at.x0).saturating_sub(1);
        xs.get(own)
            .zip(self.xs.get(own))
            .map_or(0.0, |(a, b)| a - b)
    }

    /// 写了东西的有几行几列。
    fn filled(&self) -> (u32, u32) {
        let mut end = (0, 0);
        for r in &self.rows {
            let last = r.cells.iter().filter(|c| !matches!(c.value, Value::Blank));
            if let Some(c) = last.map(|c| c.col + 1).max() {
                end = (end.0.max(r.n + 1), end.1.max(c));
            }
        }
        end
    }

    /// 算好每行每列的位置。`least` 是至少几行几列；`floats` 是格子上面的图形，它们占到的地方也要有格子。
    pub fn lay_out(&mut self, styles: &[Style], least: (u32, u32), floats: &[Anchor]) {
        let least = floats.iter().fold(least, |m: (u32, u32), a| {
            let (r, c) = match *a {
                Anchor::Two(_, b) | Anchor::Part(_, b) => (b.2 + 1, b.0 + 1),
                Anchor::One(a, ..) | Anchor::Loose(a, ..) => (a.2 + 1, a.0 + 1),
                Anchor::Fixed(..) => (1, 1),
            };
            (m.0.max(r.min(MOST.1)), m.1.max(c.min(MOST.0)))
        });
        let shows = |s: u32| {
            styles
                .get(s as usize)
                .is_some_and(|s| s.fill.is_some() || s.edges.iter().any(Option::is_some))
        };
        // 到最后一个有内容的格子为止；后面只有格式的，留一小段。
        let (mut rows, mut cols) = (least.0, least.1);
        let (mut dressed_rows, mut dressed_cols) = (0, 0);
        for r in &self.rows {
            for c in &r.cells {
                let end = c.col + 1;
                if !matches!(c.value, Value::Blank) {
                    rows = rows.max(r.n + 1);
                    cols = cols.max(end);
                } else if shows(c.style) {
                    dressed_rows = dressed_rows.max(r.n + 1);
                    dressed_cols = dressed_cols.max(end);
                }
            }
        }
        for t in &self.tables {
            rows = rows.max(t.area.r1 + 1);
            cols = cols.max(t.area.c1 + 1);
        }
        for s in &self.sparks {
            rows = rows.max(s.at.0 + 1);
            cols = cols.max(s.at.1 + 1);
        }
        let mut rows = rows.max(dressed_rows.min(rows + 60));
        let mut cols = cols.max(dressed_cols.min(cols + 12));
        let most = (rows + 200, cols + 30);
        for m in &self.merges {
            if m.r0 >= rows || m.c0 >= cols {
                continue;
            }
            rows = rows.max((m.r1 + 1).min(most.0));
            cols = cols.max((m.c1 + 1).min(most.1));
        }

        let mut widths: Vec<f64> = vec![self.default_width; cols as usize];
        for c in &self.columns {
            for i in c.first..=c.last.min(cols.saturating_sub(1)) {
                if let Some(w) = widths.get_mut(i as usize) {
                    *w = if c.hidden {
                        0.0
                    } else {
                        c.width.unwrap_or(self.default_width)
                    };
                }
            }
        }
        if self.fit {
            self.fit_numbers(&mut widths, styles);
        }
        // 哪些行有合并的格子：先记每一处从哪一行起、到哪一行止，再从头数一遍。
        let mut merged = vec![0i32; rows as usize + 1];
        for m in self.merges.iter().filter(|m| m.r0 < rows) {
            merged[m.r0 as usize] += 1;
            merged[(m.r1.min(rows - 1) + 1) as usize] -= 1;
        }
        let mut open = 0;
        for n in &mut merged {
            open += *n;
            *n = open;
        }
        let mut heights: Vec<f64> = vec![
            if self.default_hidden {
                0.0
            } else {
                self.default_height
            };
            rows as usize
        ];
        for r in self.rows.iter().filter(|r| r.n < rows) {
            heights[r.n as usize] = match (r.hidden, r.height) {
                (true, _) => 0.0,
                (_, Some(h)) => f64::from(h),
                _ => self
                    .natural(r, styles, &widths, merged[r.n as usize] > 0)
                    .max(self.default_height),
            };
        }
        // 只写了大小的图形，伸到哪一格要等格子的宽高定了才知道。
        for a in floats {
            let ((c, right), (r, bottom)) = match *a {
                Anchor::One(f, w, h) | Anchor::Loose(f, w, h) => ((f.0, f.1 + w), (f.2, f.3 + h)),
                Anchor::Fixed(l, t, w, h) => ((0, l + w), (0, t + h)),
                _ => continue,
            };
            let wide = |i: u32| match self
                .columns
                .iter()
                .rev()
                .find(|c| (c.first..=c.last).contains(&i))
            {
                Some(c) if c.hidden => 0.0,
                c => c.and_then(|c| c.width).unwrap_or(self.default_width),
            };
            reach(&mut widths, c, right, MOST.0, wide);
            reach(&mut heights, r, bottom, MOST.1, |i| {
                self.row(i)
                    .and_then(|r| r.height)
                    .map_or(self.default_height, f64::from)
            });
        }
        // 小表格把格子铺满一张纸。
        while widths.iter().sum::<f64>() < LEAST.0 && widths.len() < 16384 {
            widths.push(self.default_width.max(20.0));
        }
        while heights.iter().sum::<f64>() < LEAST.1 && heights.len() < 1_048_576 {
            heights.push(self.default_height.max(8.0));
        }
        let sum = |v: &[f64]| -> Vec<f64> {
            let mut at = 0.0;
            std::iter::once(0.0)
                .chain(v.iter().map(|w| {
                    at += w;
                    at
                }))
                .collect()
        };
        self.xs = sum(&widths);
        self.ys = sum(&heights);
        let digits = (self.ys.len().max(10)).ilog10() + 1;
        self.gutter = f64::from(digits.max(2)) * 5.0 + 9.0;
    }

    /// 没写宽度的列放得下最长的数字和日期；文字不算，长的可以伸到旁边去。
    fn fit_numbers(&self, widths: &mut [f64], styles: &[Style]) {
        let mut free = vec![true; widths.len()];
        for c in self
            .columns
            .iter()
            .filter(|c| c.hidden || c.width.is_some())
        {
            for i in c.first..=c.last {
                match free.get_mut(i as usize) {
                    Some(f) => *f = false,
                    None => break,
                }
            }
        }
        // 各种格式的字体里，数字比估计的宽多少。
        let mut faces = std::collections::HashMap::new();
        for r in &self.rows {
            for c in &r.cells {
                let i = c.col as usize;
                let (Value::Number(v), Some(true), Some(s)) =
                    (&c.value, free.get(i), styles.get(c.style as usize))
                else {
                    continue;
                };
                let shown = format::show(*v, &s.code, false).text;
                let one = *faces.entry(c.style).or_insert_with(|| {
                    let bold = if s.face.bold { 1.08 } else { 1.0 };
                    super::xlsx::digit_width(&s.face) * 0.75 * bold / super::csv::rough('0')
                });
                let long = shown.chars().map(super::csv::rough).sum::<f64>();
                let need = long * one + 2.0 * PAD + 2.0;
                widths[i] = widths[i].max(need.min(400.0));
            }
        }
    }

    /// 没写高度的行，按里面的字算：竖着并在一起的格子不算，空格子只要字号大也撑开，和 Excel 一样。
    fn natural(&self, r: &Row, styles: &[Style], widths: &[f64], merged: bool) -> f64 {
        let mut most = 0.0f64;
        // 默认的行高正好放一行默认的字，别的字号照这个比例。
        let ratio = styles.first().map_or(1.3, |s| {
            let k = self.default_height / f64::from(s.face.size);
            if (1.2..1.8).contains(&k) { k } else { 1.3 }
        });
        for c in &r.cells {
            let Some(s) = styles.get(c.style as usize) else {
                continue;
            };
            let area = merged
                .then(|| self.merges.iter().find(|m| m.has(r.n, c.col)))
                .flatten();
            if area.is_some_and(|m| m.r1 > m.r0) {
                continue;
            }
            let one = (f64::from(s.face.size) * ratio).max(s.face.pitch().unwrap_or(0.0));
            let Value::Text(t) = &c.value else {
                most = most.max(one);
                continue;
            };
            // 转过来的，行高要放得下字的长度。
            if s.turn != 0 && s.turn != 255 && area.is_none() {
                let a = f64::from(if s.turn > 90 { s.turn - 90 } else { s.turn }).to_radians();
                let long = t.text.chars().take(200).map(super::csv::rough).sum::<f64>()
                    * f64::from(s.face.size);
                let need = long * a.sin().abs() + one * a.cos().abs() + 3.0;
                most = most.max(need.min(one * 12.0));
                continue;
            }
            let lines = if s.wrap {
                let room =
                    (widths.get(c.col as usize).copied().unwrap_or(0.0) - 2.0 * PAD).max(4.0);
                let width = |l: &str| {
                    l.chars()
                        .map(|c| if c.is_ascii() { 0.52 } else { 1.0 })
                        .sum::<f64>()
                        * f64::from(s.face.size)
                };
                if area.is_some() {
                    1.0
                } else {
                    t.text
                        .lines()
                        .map(|l| (width(l) / room).ceil().max(1.0))
                        .sum()
                }
            } else if self.breaks && area.is_none() {
                t.text.lines().count().max(1) as f64
            } else {
                1.0
            };
            most = most.max(one * lines);
        }
        most.min(409.0)
    }

    pub fn place(&self, a: &Anchor) -> Rect {
        let x = |c: u32, d: f64| {
            let i = (c as usize).min(self.xs.len() - 1);
            let next = self.xs.get(i + 1).copied().unwrap_or(f64::INFINITY);
            (self.xs[i] + d.max(0.0)).min(next)
        };
        let y = |r: u32, d: f64| {
            let i = (r as usize).min(self.ys.len() - 1);
            let next = self.ys.get(i + 1).copied().unwrap_or(f64::INFINITY);
            (self.ys[i] + d.max(0.0)).min(next)
        };
        match *a {
            Anchor::Two(f, t) => Rect::new(x(f.0, f.1), y(f.2, f.3), x(t.0, t.1), y(t.2, t.3)),
            Anchor::Part(f, t) => {
                let part = |v: &[f64], i: u32, k: f64| {
                    let i = (i as usize).min(v.len() - 1);
                    v[i] + (v.get(i + 1).unwrap_or(&v[i]) - v[i]) * k
                };
                Rect::new(
                    part(&self.xs, f.0, f.1),
                    part(&self.ys, f.2, f.3),
                    part(&self.xs, t.0, t.1),
                    part(&self.ys, t.2, t.3),
                )
            }
            Anchor::One(f, w, h) => {
                Rect::new(x(f.0, f.1), y(f.2, f.3), x(f.0, f.1) + w, y(f.2, f.3) + h)
            }
            Anchor::Loose(f, w, h) => {
                let (l, t) = (x(f.0, 0.0) + f.1, y(f.2, 0.0) + f.3);
                Rect::new(l, t, l + w, t + h)
            }
            Anchor::Fixed(l, t, w, h) => Rect::new(l, t, l + w, t + h),
        }
    }

    /// 切成一页一页：哪些行、哪些列。
    fn pages(&self) -> (Vec<Range<u32>>, Vec<Range<u32>>) {
        let full = |v: &[f64]| *v.last().unwrap_or(&0.0);
        let keep_x: Vec<_> = self.things.iter().map(|t| (t.at.x0, t.at.x1)).collect();
        let mut keep_y: Vec<_> = self.things.iter().map(|t| (t.at.y0, t.at.y1)).collect();
        keep_y.extend(self.merges.iter().filter(|m| m.r1 > m.r0).filter_map(|m| {
            Some((
                *self.ys.get(m.r0 as usize)?,
                *self.ys.get(m.r1 as usize + 1)?,
            ))
        }));
        let wide = full(&self.xs);
        let cols: Vec<Range<u32>> = if wide <= WIDEST * 1.25 {
            std::iter::once(0..self.xs.len() as u32 - 1).collect()
        } else {
            cuts(
                &self.xs,
                WIDEST,
                self.stay(&self.xs, self.frozen.1, self.origin.1),
                keep_x,
            )
        };
        let page = cols
            .iter()
            .map(|c| self.xs[c.end as usize] - self.xs[c.start as usize])
            .fold(0.0, f64::max);
        let tall = (page * 0.62).clamp(640.0, 880.0);
        let rows = if full(&self.ys) <= tall * 1.2 {
            std::iter::once(0..self.ys.len() as u32 - 1).collect()
        } else {
            cuts(
                &self.ys,
                tall,
                self.stay(&self.ys, self.frozen.0, self.origin.0),
                keep_y,
            )
        };
        (rows, cols)
    }

    /// 每页都重复的那几行（列）有多高；占得太多就不重复。
    fn stay(&self, v: &[f64], n: u32, from: u32) -> f64 {
        let end = (from + n) as usize;
        if n == 0 || end >= v.len() {
            return 0.0;
        }
        let h = v[end] - v[from as usize];
        if h > 330.0 { 0.0 } else { h }
    }
}

/// 从头到尾切成每段不超过 `limit` 的几段，尽量不切开 `keep` 里的东西。
pub fn cuts(at: &[f64], limit: f64, stay: f64, mut keep: Vec<(f64, f64)>) -> Vec<Range<u32>> {
    keep.sort_by(|a, b| a.0.total_cmp(&b.0));
    let last = at.len() - 1;
    let mut out = Vec::new();
    let mut from = 0;
    while from < last {
        let room = if from == 0 { limit } else { limit - stay };
        let mut to = at
            .partition_point(|y| *y <= at[from] + room)
            .saturating_sub(1)
            .clamp(from + 1, last);
        if to < last {
            let edge = at[to];
            let start = keep.partition_point(|k| k.0 < at[from]);
            for &(a, b) in keep[start..].iter().take_while(|k| k.0 < edge) {
                if b <= edge + 0.5 {
                    continue;
                }
                if a > at[from] + room * 0.35 {
                    // 挪到下一页去。
                    to = to.min(
                        at.partition_point(|y| *y <= a + 0.5)
                            .saturating_sub(1)
                            .max(from + 1),
                    );
                } else if b < at[from] + room * 1.5 {
                    to = to.max(at.partition_point(|y| *y < b - 0.5).min(last));
                }
                break;
            }
        }
        // 剩一两行单独占一页不好看。
        if at[last] - at[to] < room * 0.08 {
            to = last;
        }
        out.push(from as u32..to as u32);
        from = to;
    }
    if out.is_empty() {
        out.push(0..last as u32);
    }
    out
}

/// 一本工作簿。
pub struct Book {
    pub tabs: Vec<Tab>,
    /// 藏起来的工作表，公式还会用到。
    pub hidden: Vec<Tab>,
    pub styles: Vec<Style>,
    pub diffs: Vec<Diff>,
    pub names: HashMap<String, String>,
    pub old_mac: bool,
    pub pictures: Vec<Picture>,
    pub art: Option<Art>,
    /// 算过的公式，记着。
    pub memo: formula::Memo,
    /// 信息里的一句话。
    pub about: String,
    /// 坏了、没读全的地方，给用户看的话。
    pub torn: Vec<String>,
}

/// 图片，用到时才解开。
pub struct Picture {
    pub bytes: Vec<u8>,
    pub image: OnceLock<Option<Arc<Image>>>,
}

impl Picture {
    pub fn new(bytes: Vec<u8>) -> Picture {
        Picture {
            bytes,
            image: OnceLock::new(),
        }
    }

    fn image(&self) -> Option<Arc<Image>> {
        self.image
            .get_or_init(|| crate::pixels::decode(&self.bytes).map(Arc::new))
            .clone()
    }
}

impl Book {
    /// 只有格子，别的都是空的。
    pub fn of(tabs: Vec<Tab>) -> Book {
        Book {
            tabs,
            hidden: Vec::new(),
            styles: vec![Style::default()],
            diffs: Vec::new(),
            names: HashMap::new(),
            old_mac: false,
            pictures: Vec::new(),
            art: None,
            memo: formula::Memo::default(),
            about: String::new(),
            torn: Vec::new(),
        }
    }

    /// 迷你图的数据要等所有工作表都读完才拿得到。
    pub fn fill_sparks(&mut self) {
        for i in 0..self.tabs.len() {
            let mut sparks = std::mem::take(&mut self.tabs[i].sparks);
            for s in &mut sparks {
                s.values = formula::series(&s.from, self, &self.tabs[i]);
                match s.empty {
                    Empty::Zero => s.values.iter_mut().for_each(|v| *v = v.or(Some(0.0))),
                    Empty::Span if s.kind == 0 => {}
                    _ => {}
                }
            }
            // 整组用一样的上下限。
            let mut ends: HashMap<u32, (f64, f64)> = HashMap::new();
            for s in &sparks {
                let e = ends.entry(s.group.0).or_insert((f64::MAX, f64::MIN));
                for v in s.values.iter().flatten() {
                    *e = (e.0.min(*v), e.1.max(*v));
                }
            }
            for s in &mut sparks {
                let Some((lo, hi)) = ends.get(&s.group.0).copied().filter(|e| e.0 <= e.1) else {
                    continue;
                };
                s.range.0 = s.range.0.or(s.group.1.then_some(lo));
                s.range.1 = s.range.1.or(s.group.2.then_some(hi));
            }
            self.tabs[i].sparks = sparks;
        }
    }

    /// 只要第一张工作表的这一块。
    pub fn into_one(self, rows: Range<u32>, cols: Range<u32>) -> Grid {
        let leaf = Leaf { tab: 0, rows, cols };
        let (x, y) = leaf.panes(&self.tabs[0]);
        let sum = |v: &[Span]| v.iter().map(|p| p.2).sum::<f64>();
        let paper = vec![(sum(&x) + self.tabs[0].gutter + 0.5, sum(&y) + STRIP + 0.5)];
        Grid {
            book: self,
            leaves: vec![leaf],
            first: vec![0],
            paper,
            plans: Vec::new(),
        }
    }

    pub fn into_pages(mut self) -> Grid {
        let mut leaves = Vec::new();
        let mut first = Vec::new();
        let mut paper = Vec::new();
        for (i, t) in self.tabs.iter().enumerate() {
            first.push(leaves.len() as u32);
            if t.chart {
                let r = t
                    .things
                    .first()
                    .map_or(Rect::new(0.0, 0.0, 640.0, 420.0), |t| t.at);
                leaves.push(Leaf {
                    tab: i,
                    rows: 0..0,
                    cols: 0..0,
                });
                paper.push((r.width(), r.height()));
                continue;
            }
            let (rows, cols) = t.pages();
            let mut size = (0.0f64, 0.0f64);
            for r in &rows {
                for c in &cols {
                    leaves.push(Leaf {
                        tab: i,
                        rows: r.clone(),
                        cols: c.clone(),
                    });
                    let l = leaves.last().map(|l| l.panes(t));
                    if let Some((x, y)) = l {
                        size.0 = size.0.max(x.iter().map(|p| p.2).sum::<f64>());
                        size.1 = size.1.max(y.iter().map(|p| p.2).sum::<f64>());
                    }
                }
            }
            paper.push((size.0 + t.gutter + 0.5, size.1 + STRIP + 0.5));
        }
        let mut used = Vec::new();
        for t in &mut self.tabs {
            used.push(t.filled());
            if !t.chart {
                t.pad();
            }
        }
        Grid {
            plans: super::table::plans(&self.tabs, &used),
            book: self,
            leaves,
            first,
            paper,
        }
    }
}

struct Leaf {
    tab: usize,
    rows: Range<u32>,
    cols: Range<u32>,
}

/// 一段连着的行（列）：从哪到哪、在页面上的起点、占多长。
type Span = (Range<u32>, f64, f64);

impl Leaf {
    /// 冻结的部分在前，这一页自己的在后。
    fn panes(&self, t: &Tab) -> (Vec<Span>, Vec<Span>) {
        let side = |own: &Range<u32>, v: &[f64], n: u32, from: u32, start: f64| {
            let len = |r: &Range<u32>| v[r.end as usize] - v[r.start as usize];
            let mut out: Vec<Span> = Vec::new();
            let mut at = start;
            if t.stay(v, n, from) > 0.0 && own.start >= from + n {
                let r = from..from + n;
                out.push((r.clone(), at, len(&r)));
                at += len(&r);
            }
            out.push((own.clone(), at, len(own)));
            out
        };
        (
            side(&self.cols, &t.xs, t.frozen.1, t.origin.1, t.gutter),
            side(&self.rows, &t.ys, t.frozen.0, t.origin.0, STRIP),
        )
    }
}

pub struct Grid {
    pub(super) book: Book,
    pub(super) plans: Vec<super::table::Plan>,
    leaves: Vec<Leaf>,
    /// 每张工作表从第几页起、纸有多大。
    first: Vec<u32>,
    paper: Vec<(f64, f64)>,
}

impl Pages for Grid {
    fn count(&self) -> u32 {
        self.leaves.len() as u32
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let i = self.leaves.get(n as usize).map_or(0, |l| l.tab);
        self.paper
            .get(i)
            .map_or((1.0, 1.0), |p| (p.0 as f32, p.1 as f32))
    }

    fn name(&self, n: u32) -> Option<String> {
        self.leaves
            .get(n as usize)
            .map(|l| self.book.tabs[l.tab].name.clone())
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        if self.book.tabs.len() < 2 {
            return Vec::new();
        }
        self.book
            .tabs
            .iter()
            .zip(&self.first)
            .map(|(t, p)| ContentsEntry {
                title: t.name.as_str().into(),
                depth: 0,
                page: Some(*p),
            })
            .collect()
    }

    fn describe(&self) -> String {
        self.book.about.clone()
    }

    fn torn(&self) -> Vec<String> {
        self.book.torn.clone()
    }

    fn shape(&self) -> crate::Shape {
        crate::Shape::Table
    }

    fn table(self: Arc<Self>) -> Option<Arc<dyn super::table::Table>> {
        Some(self)
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let mut sheet = Sheet::new(self.size(n));
        let Some(leaf) = self.leaves.get(n as usize) else {
            return Ok(sheet);
        };
        let tab = &self.book.tabs[leaf.tab];
        if tab.chart {
            for t in &tab.things {
                self.thing(t, (0.0, 0.0), &mut sheet.marks);
            }
            return Ok(sheet);
        }
        let (mut cols, rows) = leaf.panes(tab);
        if tab.rtl {
            // 整页左右反过来。
            for (_, x, w) in &mut cols {
                *x = f64::from(sheet.size.0) - *x - *w;
            }
        }
        let mut set = setter();
        for (r, y, h) in &rows {
            for (c, x, w) in &cols {
                if cancel.is_cancelled() {
                    return Err(specular_decode::DecodeError::Cancelled);
                }
                let mut p = Pane {
                    grid: self,
                    tab,
                    xs: &tab.xs,
                    rows: r.clone(),
                    cols: c.clone(),
                    rect: Rect::new(*x, *y, x + w, y + h),
                    marks: Vec::new(),
                };
                p.draw(&mut set);
                sheet.marks.append(&mut p.marks);
            }
        }
        strips(tab, &cols, &rows, sheet.size, &mut set, &mut sheet.marks);
        Ok(sheet)
    }
}

impl Grid {
    /// 第 `i` 张里的一块（点），左上角挪到纸的左上角。
    /// `xs` 是拖过列宽以后每一列的新位置。
    pub(super) fn block(&self, i: usize, area: Rect, xs: Option<&[f64]>) -> Option<Sheet> {
        let tab = self.book.tabs.get(i)?;
        let xs = xs.unwrap_or(&tab.xs);
        let mut sheet = Sheet::new((area.width() as f32, area.height() as f32));
        let flip = |a: f64, b: f64| {
            if tab.rtl {
                (area.width() - b, area.width() - a)
            } else {
                (a, b)
            }
        };
        if tab.chart {
            for t in &tab.things {
                self.thing(t, (-area.x0, -area.y0), &mut sheet.marks);
            }
            return Some(sheet);
        }
        let span = |v: &[f64], a: f64, b: f64| {
            let from = v.partition_point(|x| *x <= a).saturating_sub(1);
            let to = v.partition_point(|x| *x < b).min(v.len() - 1);
            (from < to && v[from] < b).then_some(from as u32..to as u32)
        };
        let (Some(rows), Some(cols)) =
            (span(&tab.ys, area.y0, area.y1), span(xs, area.x0, area.x1))
        else {
            return Some(sheet);
        };
        let at = |v: &[f64], i: u32| v[i as usize];
        let (x0, x1) = flip(at(xs, cols.start) - area.x0, at(xs, cols.end) - area.x0);
        let mut p = Pane {
            grid: self,
            tab,
            xs,
            rect: Rect::new(
                x0,
                at(&tab.ys, rows.start) - area.y0,
                x1,
                at(&tab.ys, rows.end) - area.y0,
            ),
            rows,
            cols,
            marks: Vec::new(),
        };
        p.draw(&mut setter());
        sheet.marks = p.marks;
        Some(sheet)
    }

    /// 浮在上面的图。`shift` 是工作表的坐标换到页面要加多少。
    fn thing(&self, t: &Thing, shift: (f64, f64), out: &mut Vec<Mark>) {
        let at = t.at + specular_drawpage::kurbo::Vec2::new(shift.0, shift.1);
        match &t.what {
            Drawn::Picture {
                index,
                crop,
                turn,
                flip,
                fit,
            } => {
                let Some(image) = self.book.pictures.get(*index).and_then(Picture::image) else {
                    let put = Affine::translate((at.x0, at.y0));
                    let empty = missing(t!("图片未显示"), at.width(), at.height());
                    out.extend(empty.into_iter().map(|o| Mark::Op(moved(o, put))));
                    return;
                };
                let (iw, ih) = (f64::from(image.width), f64::from(image.height));
                let [l, t0, r, b] = *crop;
                let (sw, sh) = ((1.0 - l - r).max(0.001), (1.0 - t0 - b).max(0.001));
                let c = at.center();
                let at = if *fit {
                    let k = (at.width() / (iw * sw)).min(at.height() / (ih * sh));
                    Rect::from_center_size(c, (iw * sw * k, ih * sh * k))
                } else {
                    at
                };
                let (kx, ky) = (at.width() / (iw * sw), at.height() / (ih * sh));
                let mut m = Affine::translate((at.x0, at.y0))
                    * Affine::scale_non_uniform(kx, ky)
                    * Affine::translate((-l * iw, -t0 * ih));
                let around =
                    |a: Affine| Affine::translate((c.x, c.y)) * a * Affine::translate((-c.x, -c.y));
                if flip.0 || flip.1 {
                    m = around(Affine::scale_non_uniform(
                        if flip.0 { -1.0 } else { 1.0 },
                        if flip.1 { -1.0 } else { 1.0 },
                    )) * m;
                }
                let spin = around(Affine::rotate(turn.to_radians()));
                let clip = [l, t0, r, b].iter().any(|v| v.abs() > 1e-4);
                if clip {
                    out.push(Mark::Op(Op::PushClip {
                        path: spin * at.to_path(0.1),
                        even_odd: false,
                    }));
                }
                out.push(Mark::Op(Op::Image {
                    image,
                    transform: spin * m,
                    opacity: 1.0,
                }));
                if clip {
                    out.push(Mark::Op(Op::Pop));
                }
            }
            Drawn::Art(i) => {
                if let Some(a) = &self.book.art {
                    a.draw(*i, at, out);
                }
            }
        }
    }
}

/// 列标和行号。
fn strips(
    t: &Tab,
    cols: &[Span],
    rows: &[Span],
    size: (f32, f32),
    set: &mut Type,
    out: &mut Vec<Mark>,
) {
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    // 从右往左的，行号在右边。
    let side = if t.rtl {
        (w - t.gutter, w)
    } else {
        (0.0, t.gutter)
    };
    out.push(rect(Rect::new(0.0, 0.0, w, STRIP), STRIP_BACK));
    out.push(rect(Rect::new(side.0, 0.0, side.1, h), STRIP_BACK));
    let look = Look::new(8.5).color(STRIP_INK);
    let edge = Edge::thin(STRIP_LINE).thick(0.5);
    let mut put = |s: &str, cx: f64, cy: f64, room: f64, out: &mut Vec<Mark>| {
        let l = set.plain(s, &look);
        if f64::from(l.width) <= room + 1.0 {
            out.extend(shifted(
                l.marks,
                (cx - f64::from(l.width) / 2.0) as f32,
                (cy + 3.0) as f32,
            ));
        }
    };
    for (r, x, long) in cols {
        let base = t.xs[r.start as usize];
        for c in r.clone() {
            let (a, b) = (t.xs[c as usize] - base, t.xs[c as usize + 1] - base);
            let (a, b) = if t.rtl {
                (x + long - b, x + long - a)
            } else {
                (x + a, x + b)
            };
            if b - a < 0.5 {
                continue;
            }
            put(&letters(c), (a + b) / 2.0, STRIP / 2.0, b - a, out);
            edge.draw((b, 3.0), (b, STRIP), out);
        }
    }
    for (r, y, _) in rows {
        let base = t.ys[r.start as usize];
        for c in r.clone() {
            let (a, b) = (t.ys[c as usize] - base + y, t.ys[c as usize + 1] - base + y);
            if b - a < 0.5 {
                continue;
            }
            if b - a > 7.0 {
                let n = u64::from(c) + 1 + if c >= t.jump.0 { t.jump.1 } else { 0 };
                let mid = (side.0 + side.1) / 2.0;
                put(&n.to_string(), mid, (a + b) / 2.0, t.gutter, out);
            }
            edge.draw((side.0, b), (side.1, b), out);
        }
    }
    edge.draw((0.0, STRIP), (w, STRIP), out);
    let line = if t.rtl { side.0 } else { side.1 };
    edge.draw((line, 0.0), (line, h), out);
    let freeze = Edge::thin(FREEZE);
    // 冻结线：重复出来的部分后面，或者第一页里冻结的那一行下面。
    let mark = |v: &[Span], at: &[f64], n: u32| {
        if n == 0 {
            None
        } else if v.len() == 2 {
            Some(v[1].1)
        } else {
            let (r, start, _) = &v[0];
            (r.contains(&(n.saturating_sub(1))) && n < r.end)
                .then(|| at[n as usize] - at[r.start as usize] + start)
        }
    };
    if let Some(y) = mark(rows, &t.ys, t.origin.0 + t.frozen.0).filter(|_| t.frozen.0 > 0) {
        freeze.draw((0.0, y), (w, y), out);
    }
    if let Some(x) = mark(cols, &t.xs, t.origin.1 + t.frozen.1)
        .filter(|_| t.frozen.1 > 0)
        .map(|x| match cols {
            [_, own] if t.rtl => own.1 + own.2,
            [(_, from, long)] if t.rtl => from + long - (x - from),
            _ => x,
        })
    {
        freeze.draw((x, 0.0), (x, h), out);
    }
}

fn rect(r: Rect, color: Rgba) -> Mark {
    Mark::Rect {
        x: r.x0 as f32,
        y: r.y0 as f32,
        w: r.width() as f32,
        h: r.height() as f32,
        color,
    }
}

/// 一格最后的样子。
#[derive(Default)]
struct Seen {
    face: Option<Face>,
    fill: Option<Fill>,
    edges: [Option<Edge>; 4],
    /// 四条边各是谁定的，大的压住小的：表格样式、格子自己的格式、条件格式。
    ranks: [u8; 4],
    /// 前面要空出展开按钮的位置。
    tucked: bool,
    code: Option<Arc<str>>,
    bar: Option<Bar>,
    icon: Option<(u8, u8)>,
    /// 条件格式要求不显示数字，只看图标或数据条。
    bare: bool,
}

struct Pane<'a> {
    grid: &'a Grid,
    tab: &'a Tab,
    /// 每一列从哪儿起；拖过列宽的和表里写的不一样。
    xs: &'a [f64],
    rows: Range<u32>,
    cols: Range<u32>,
    rect: Rect,
    marks: Vec<Mark>,
}

impl Pane<'_> {
    /// 第 `c` 列从哪儿起；从右往左的表，是它的右边。
    fn x(&self, c: u32) -> f64 {
        let i = (c as usize).min(self.xs.len() - 1);
        let d = self.xs[i] - self.xs[self.cols.start as usize];
        if self.tab.rtl {
            self.rect.x1 - d
        } else {
            self.rect.x0 + d
        }
    }

    /// 从第 `a` 列起、到第 `b` 列之前，左边和右边在哪儿。
    fn span(&self, a: u32, b: u32) -> (f64, f64) {
        let (a, b) = (self.x(a), self.x(b));
        (a.min(b), a.max(b))
    }

    fn y(&self, r: u32) -> f64 {
        let i = (r as usize).min(self.tab.ys.len() - 1);
        self.rect.y0 + self.tab.ys[i] - self.tab.ys[self.rows.start as usize]
    }

    fn style(&self, r: u32, c: u32) -> &Style {
        let row = self.tab.row(r);
        let own = row.and_then(|r| r.cell(c)).map(|c| c.style);
        let i = own.or_else(|| row.and_then(|r| r.style)).or_else(|| {
            self.tab
                .columns
                .iter()
                .find(|k| (k.first..=k.last).contains(&c))
                .and_then(|k| k.style)
        });
        let v = &self.grid.book.styles;
        v.get(i.unwrap_or(0) as usize).unwrap_or(&v[0])
    }

    fn seen(&self, r: u32, c: u32) -> Seen {
        let s = self.style(r, c);
        let mut out = Seen {
            face: None,
            fill: s.fill.clone(),
            edges: s.edges,
            ranks: s.edges.map(|e| if e.is_some() { looks::OWN } else { 0 }),
            tucked: false,
            code: None,
            bar: None,
            icon: None,
            bare: false,
        };
        for t in self.tab.tables.iter().filter(|t| t.area.has(r, c)) {
            dress(t, r, c, s, &mut out);
        }
        let mut done = [false; 3];
        for rule in &self.tab.rules {
            if !rule.covers(r, c) {
                continue;
            }
            let Some(e) = rule.check(&self.grid.book, self.tab, r, c) else {
                continue;
            };
            match e {
                Effect::Diff(i) => {
                    if let Some(d) = self.grid.book.diffs.get(i as usize) {
                        put_on(d, s, &mut out, &mut done);
                    }
                }
                Effect::Fill(f) => {
                    if !done[0] {
                        out.fill = Some(Fill::Solid(f));
                        done[0] = true;
                    }
                }
                Effect::Bar { bar, bare } => {
                    out.bar = out.bar.or(Some(bar));
                    out.bare |= bare;
                }
                Effect::Icon { set, at, bare } => {
                    out.icon = out.icon.or(Some((set, at)));
                    out.bare |= bare;
                }
                Effect::Nothing => {}
            }
            if rule.stop {
                break;
            }
        }
        out
    }

    fn draw(&mut self, set: &mut Type) {
        let tab = self.tab;
        self.marks.push(rect(self.rect, WHITE));
        self.marks.push(Mark::Op(Op::PushClip {
            path: self.rect.to_path(0.1),
            even_odd: false,
        }));
        if tab.lines {
            let g = Edge::thin(GRID).thick(0.5);
            for c in self.cols.clone() {
                let x = self.x(c + 1);
                g.draw((x, self.rect.y0), (x, self.rect.y1), &mut self.marks);
            }
            for r in self.rows.clone() {
                let y = self.y(r + 1);
                g.draw((self.rect.x0, y), (self.rect.x1, y), &mut self.marks);
            }
        }
        // 这一块里的合并单元格。
        let here = Area {
            r0: self.rows.start,
            c0: self.cols.start,
            r1: self.rows.end.max(1) - 1,
            c1: self.cols.end.max(1) - 1,
        };
        let merges: Vec<&Area> = tab.merges.iter().filter(|m| m.meets(&here)).collect();
        let mut merged: HashMap<(u32, u32), usize> = HashMap::new();
        for (i, m) in merges.iter().enumerate() {
            for r in m.r0.max(here.r0.saturating_sub(1))..=m.r1.min(here.r1 + 1) {
                for c in m.c0.max(here.c0.saturating_sub(1))..=m.c1.min(here.c1 + 1) {
                    merged.insert((r, c), i);
                }
            }
        }

        let (rows, cols) = (self.rows.clone(), self.cols.clone());
        let (nr, nc) = (rows.len(), cols.len());
        let mut hor: Vec<Option<(u8, Edge)>> = vec![None; (nr + 1) * nc];
        let mut ver: Vec<Option<(u8, Edge)>> = vec![None; nr * (nc + 1)];
        // 两格合用的一条边：先看谁定的，再看谁粗。
        let heavier = |slot: &mut Option<(u8, Edge)>, s: &Seen, i: usize| {
            if let Some(e) = s.edges[i]
                && slot.is_none_or(|(k, o)| (s.ranks[i], e.weight()) > (k, o.weight()))
            {
                *slot = Some((s.ranks[i], e));
            }
        };
        let mut looks: HashMap<(u32, u32), Seen> = HashMap::new();
        for r in rows.start.saturating_sub(1)..(rows.end + 1).min(tab.ys.len() as u32 - 1) {
            for c in cols.start.saturating_sub(1)..(cols.end + 1).min(self.xs.len() as u32 - 1) {
                let mut s = self.seen(r, c);
                if !merged.contains_key(&(r, c)) && self.slant(r, c, &s).is_some() {
                    // 斜着的边和底色另外画。
                    s.fill = None;
                    s.edges[..3].fill(None);
                }
                let same =
                    |r2: u32, c2: u32| merged.get(&(r, c)).is_some_and(|i| merges[*i].has(r2, c2));
                let (ri, ci) = (
                    i64::from(r) - i64::from(rows.start),
                    i64::from(c) - i64::from(cols.start),
                );
                let inside = |v: i64, n: usize| (0..n as i64).contains(&v);
                if inside(ci, nc) {
                    if inside(ri, nr + 1) && !(r > 0 && same(r - 1, c)) {
                        heavier(&mut hor[ri as usize * nc + ci as usize], &s, 1);
                    }
                    if inside(ri + 1, nr + 1) && !same(r + 1, c) {
                        heavier(&mut hor[(ri + 1) as usize * nc + ci as usize], &s, 3);
                    }
                }
                if inside(ri, nr) {
                    if inside(ci, nc + 1) && !(c > 0 && same(r, c - 1)) {
                        heavier(&mut ver[ri as usize * (nc + 1) + ci as usize], &s, 0);
                    }
                    if inside(ci + 1, nc + 1) && !same(r, c + 1) {
                        heavier(&mut ver[ri as usize * (nc + 1) + (ci + 1) as usize], &s, 2);
                    }
                }
                if inside(ri, nr) && inside(ci, nc) {
                    looks.insert((r, c), s);
                }
            }
        }

        self.fills(&looks, &merged, &merges);
        self.slants(&merged);
        self.texts(&looks, &merged, &merges, set);
        let drawn = |v: Vec<Option<(u8, Edge)>>| -> Vec<Option<Edge>> {
            let seen = |e: Option<(u8, Edge)>| e.map(|e| e.1).filter(|e| e.width > 0.0);
            v.into_iter().map(seen).collect()
        };
        self.borders(&drawn(hor), &drawn(ver), nc);
        self.sparks();
        let notes = tab.notes.iter().map(|n| n.at);
        for (r, c) in notes.filter(|(r, c)| rows.contains(r) && cols.contains(c)) {
            // 有批注的格子，末尾上面的角上一个小红三角。
            let (x, y) = (self.x(c + 1), self.y(r));
            let mut p = BezPath::new();
            p.move_to((if tab.rtl { x + 5.0 } else { x - 5.0 }, y));
            p.line_to((x, y));
            p.line_to((x, y + 5.0));
            p.close_path();
            self.marks.push(Mark::Op(Op::Fill {
                path: p,
                even_odd: false,
                paint: Paint::Solid([214, 48, 49, 255]),
            }));
        }
        let shift = (
            self.rect.x0 - self.xs[cols.start as usize],
            self.rect.y0 - tab.ys[rows.start as usize],
        );
        let view = Rect::new(
            self.xs[cols.start as usize],
            tab.ys[rows.start as usize],
            self.xs[cols.end as usize],
            tab.ys[rows.end as usize],
        );
        for t in &tab.things {
            let mut shift = shift;
            // 列宽拖过的，图形跟着它左边那一列走。
            let moved = tab.slip(&t.at, self.xs);
            let at = t.at + specular_drawpage::kurbo::Vec2::new(moved, 0.0);
            shift.0 += moved;
            if tab.rtl {
                let from = self.xs[cols.start as usize];
                shift.0 = self.rect.x1 - (at.x1 - from) - t.at.x0;
            }
            // 转了的、带阴影的会伸出去一点。
            if at.inflate(24.0, 24.0).intersect(view).area() > 0.0 {
                self.grid.thing(t, shift, &mut self.marks);
            }
        }
        self.marks.push(Mark::Op(Op::Pop));
    }

    /// 底色：同一行里一样的连成一条，接缝处叠一点，放大了也没有缝。
    fn fills(
        &mut self,
        looks: &HashMap<(u32, u32), Seen>,
        merged: &HashMap<(u32, u32), usize>,
        merges: &[&Area],
    ) {
        const LAP: f64 = 0.2;
        for r in self.rows.clone() {
            let (y0, y1) = (self.y(r), self.y(r + 1));
            if y1 - y0 < 0.01 {
                continue;
            }
            let mut run: Option<(u32, Rgba)> = None;
            let flush = |run: &mut Option<(u32, Rgba)>, end: u32, me: &mut Self| {
                if let Some((from, color)) = run.take() {
                    let (x0, x1) = me.span(from, end);
                    let r = Rect::new(x0, y0, x1 + LAP, y1 + LAP);
                    me.marks.push(rect(r, color));
                }
            };
            for c in self.cols.clone() {
                let Some(s) = looks.get(&(r, c)) else {
                    continue;
                };
                let area = merged.get(&(r, c)).map(|i| *merges[*i]);
                // 合并的格子只看左上角那格的底色，没有底色也要盖住网格线。
                let fill = match area {
                    Some(m) if (r, c) != (m.r0, m.c0) => {
                        let (r0, c0) = (m.r0.max(self.rows.start), m.c0.max(self.cols.start));
                        if (r, c) == (r0, c0) || !looks.contains_key(&(m.r0, m.c0)) {
                            self.seen(m.r0, m.c0).fill.or(Some(Fill::Solid(WHITE)))
                        } else {
                            looks[&(m.r0, m.c0)]
                                .fill
                                .clone()
                                .or(Some(Fill::Solid(WHITE)))
                        }
                    }
                    Some(_) => s.fill.clone().or(Some(Fill::Solid(WHITE))),
                    None => s.fill.clone(),
                };
                match fill {
                    Some(Fill::Solid(k)) => {
                        if run.is_some_and(|(_, o)| o != k) {
                            flush(&mut run, c, self);
                        }
                        run.get_or_insert((c, k));
                    }
                    Some(Fill::Gradient { angle, stops }) => {
                        flush(&mut run, c, self);
                        let m = area.unwrap_or(Area::one(r, c));
                        if (r, c) == (m.r0, m.c0) {
                            let (x0, x1) = self.span(m.c0, m.c1 + 1);
                            let b = Rect::new(x0, self.y(m.r0), x1, self.y(m.r1 + 1));
                            self.marks.push(gradient(b, angle, &stops));
                        }
                    }
                    None => flush(&mut run, c, self),
                }
            }
            let end = self.cols.end;
            flush(&mut run, end, self);
        }
        // 数据条。
        let mut bars: Vec<_> = looks
            .iter()
            .filter_map(|(k, s)| Some((*k, s.bar?)))
            .collect();
        bars.sort_by_key(|b| b.0);
        for ((r, c), bar) in bars {
            let (x0, x1) = self.span(c, c + 1);
            let (x, y) = (x0 + 1.5, self.y(r) + 1.5);
            let (w, h) = (x1 - 1.5 - x, self.y(r + 1) - 1.5 - y);
            if w > 0.0 && h > 0.0 {
                let (from, to) = (x + w * bar.from, x + w * bar.to);
                let b = Rect::new(from.min(to), y, from.max(to), y + h);
                if b.width() > 0.0 {
                    self.marks.push(if bar.fade {
                        let tip = mix(bar.color, [255; 4], 0.17);
                        let turn = if to < from { 180.0 } else { 0.0 };
                        gradient(b, Some(turn), &[(0.0, bar.color), (1.0, tip)])
                    } else {
                        rect(b, bar.color)
                    });
                }
                if let (Some(color), true) = (bar.edge, b.width() > 0.0) {
                    let e = Edge {
                        width: 0.75,
                        dash: Dash::Solid,
                        color,
                    };
                    let b = b.inset(-0.375);
                    e.draw((b.x0, b.y0), (b.x1, b.y0), &mut self.marks);
                    e.draw((b.x0, b.y1), (b.x1, b.y1), &mut self.marks);
                    e.draw((b.x0, b.y0), (b.x0, b.y1), &mut self.marks);
                    e.draw((b.x1, b.y0), (b.x1, b.y1), &mut self.marks);
                }
                if let Some((at, color)) = bar.axis {
                    let a = x + w * at;
                    Edge {
                        width: 0.75,
                        dash: Dash::Dashed,
                        color,
                    }
                    .draw((a, y - 1.5), (a, y + h + 1.5), &mut self.marks);
                }
            }
        }
    }

    /// 斜着写字、又有左右边框的格子：两边跟着字斜，上边往旁边挪多少。
    fn slant(&self, r: u32, c: u32, s: &Seen) -> Option<f64> {
        let turn = self.style(r, c).turn;
        let deg = match turn {
            1..=89 => f64::from(turn),
            91..=179 => 90.0 - f64::from(turn),
            _ => return None,
        };
        (s.edges[0].is_some() || s.edges[2].is_some())
            .then(|| (self.y(r + 1) - self.y(r)) / deg.to_radians().tan())
    }

    fn slants(&mut self, merged: &HashMap<(u32, u32), usize>) {
        for r in self.rows.clone() {
            let Some(row) = self.tab.row(r) else { continue };
            let (y0, y1) = (self.y(r), self.y(r + 1));
            if y1 - y0 < 0.5 {
                continue;
            }
            for cell in &row.cells {
                let c = cell.col;
                if !matches!(self.style(r, c).turn, 1..=89 | 91..=179)
                    || merged.contains_key(&(r, c))
                {
                    continue;
                }
                let s = self.seen(r, c);
                let Some(off) = self.slant(r, c, &s) else {
                    continue;
                };
                let (x0, x1) = self.span(c, c + 1);
                if x1.max(x1 + off) < self.rect.x0 || x0.min(x0 + off) > self.rect.x1 {
                    continue;
                }
                let color = match &s.fill {
                    Some(Fill::Solid(k)) => *k,
                    Some(Fill::Gradient { stops, .. }) => stops.first().map_or(WHITE, |s| s.1),
                    None => WHITE,
                };
                let mut p = BezPath::new();
                p.move_to((x0, y1));
                p.line_to((x1, y1));
                p.line_to((x1 + off, y0));
                p.line_to((x0 + off, y0));
                p.close_path();
                self.marks.push(Mark::Op(Op::Fill {
                    path: p,
                    even_odd: false,
                    paint: Paint::Solid(color),
                }));
                let sides = [
                    ((x0, y1), (x0 + off, y0)),
                    ((x0 + off, y0), (x1 + off, y0)),
                    ((x1, y1), (x1 + off, y0)),
                ];
                for (e, (a, b)) in s.edges.iter().zip(sides) {
                    if let Some(e) = e.filter(|e| e.width > 0.0) {
                        e.draw(a, b, &mut self.marks);
                    }
                }
            }
        }
    }

    fn borders(&mut self, hor: &[Option<Edge>], ver: &[Option<Edge>], nc: usize) {
        for (i, row) in hor.chunks(nc.max(1)).enumerate() {
            let y = self.y(self.rows.start + i as u32);
            let mut c = 0;
            while c < row.len() {
                let Some(e) = row[c] else {
                    c += 1;
                    continue;
                };
                let n = row[c..].iter().take_while(|x| **x == Some(e)).count();
                let (a, b) =
                    self.span(self.cols.start + c as u32, self.cols.start + (c + n) as u32);
                if b > a {
                    let o = f64::from(e.width) / 2.0;
                    e.draw((a - o, y), (b + o, y), &mut self.marks);
                }
                c += n;
            }
        }
        let rows = ver.len() / (nc + 1);
        for c in 0..=nc {
            let x = self.x(self.cols.start + c as u32);
            let mut r = 0;
            while r < rows {
                let Some(e) = ver[r * (nc + 1) + c] else {
                    r += 1;
                    continue;
                };
                let n = (r..rows)
                    .take_while(|k| ver[k * (nc + 1) + c] == Some(e))
                    .count();
                let (a, b) = (
                    self.y(self.rows.start + r as u32),
                    self.y(self.rows.start + (r + n) as u32),
                );
                if b > a {
                    e.draw((x, a), (x, b), &mut self.marks);
                }
                r += n;
            }
        }
    }

    fn texts(
        &mut self,
        looks: &HashMap<(u32, u32), Seen>,
        merged: &HashMap<(u32, u32), usize>,
        merges: &[&Area],
        set: &mut Type,
    ) {
        let tab = self.tab;
        // 旁边的合并单元格：里面的字不会伸过来，别的字也伸不进去。
        let rows = self.rows.clone();
        let near: Vec<&Area> = tab
            .merges
            .iter()
            .filter(|m| m.r0 < rows.end && m.r1 >= rows.start)
            .collect();
        for m in merges {
            if self.rows.contains(&m.r0) && self.cols.contains(&m.c0) {
                continue;
            }
            if let Some(c) = tab.cell(m.r0, m.c0) {
                let s = self.seen(m.r0, m.c0);
                self.text(m.r0, c, &s, **m, None, set);
            }
        }
        for r in self.rows.clone() {
            let Some(row) = tab.row(r) else { continue };
            if row.hidden || self.y(r + 1) - self.y(r) < 0.5 {
                continue;
            }
            let cols = self.cols.clone();
            for c in row
                .cells
                .iter()
                .filter(|c| cols.contains(&c.col) && blank(&c.value))
            {
                if self.style(r, c.col).diagonal.is_some() {
                    self.text(r, c, &Seen::default(), Area::one(r, c.col), None, set);
                }
            }
            // 这几列里的，和两边最近的一格：长文字会从外面伸进来。
            let from = row.cells.partition_point(|c| c.col < cols.start);
            let to = row.cells.partition_point(|c| c.col < cols.end);
            let some = |c: &&Cell| !blank(&c.value);
            let before = row.cells[..from].iter().rev().find(some);
            let after = row.cells[to.max(from)..].iter().find(some);
            let full: Vec<&Cell> = before
                .into_iter()
                .chain(row.cells[from..to.max(from)].iter().filter(some))
                .chain(after)
                .collect();
            for (i, cell) in full.iter().enumerate() {
                let c = cell.col;
                let area = merged.get(&(r, c)).map(|i| *merges[*i]);
                // 够不着这几列的不必排。
                let far = |t: &Phrase| {
                    let wide = 1.3 * f64::from(self.style(r, c).face.size);
                    let gap = if c < cols.start {
                        self.xs[cols.start as usize] - self.xs[c as usize + 1]
                    } else {
                        self.xs[c as usize] - self.xs[cols.end as usize]
                    };
                    t.text.len() as f64 * wide < gap
                };
                if !cols.contains(&c)
                    && match &cell.value {
                        Value::Text(t) => far(t),
                        Value::Formula(_) => false,
                        _ => true,
                    }
                {
                    continue;
                }
                if area.is_some_and(|m| (r, c) != (m.r0, m.c0))
                    || (area.is_none() && near.iter().any(|m| m.has(r, c)))
                {
                    continue;
                }
                // 藏起来的列，里面的字也不伸出来。
                let edge = |c: u32| self.xs.get(c as usize);
                if area.is_none() && edge(c).is_some_and(|a| edge(c + 1).is_some_and(|b| b <= a)) {
                    continue;
                }
                let own;
                let s = match looks.get(&(r, c)) {
                    Some(s) => s,
                    None => {
                        own = self.seen(r, c);
                        &own
                    }
                };
                // 旁边空着的地方，长文字可以伸过去。
                let mut left = i.checked_sub(1).map_or(0, |i| full[i].col + 1);
                let end = self.xs.len() as u32 - 1;
                let mut right = full.get(i + 1).map_or(end, |n| n.col);
                for m in near.iter().filter(|m| (m.r0..=m.r1).contains(&r)) {
                    if m.c1 < c {
                        left = left.max(m.c1 + 1);
                    } else if m.c0 > c {
                        right = right.min(m.c0);
                    }
                }
                self.text(
                    r,
                    cell,
                    s,
                    area.unwrap_or(Area::one(r, c)),
                    area.is_none().then_some((left, right)),
                    set,
                );
            }
        }
    }

    /// 画一格的字。`spill` 是可以伸到的列。
    fn text(
        &mut self,
        r: u32,
        cell: &Cell,
        seen: &Seen,
        area: Area,
        spill: Option<(u32, u32)>,
        set: &mut Type,
    ) {
        let c = cell.col;
        let style = self.style(r, c).clone();
        let face = seen.face.as_ref().unwrap_or(&style.face);
        let (x0, x1) = self.span(area.c0, area.c1 + 1);
        let mut at = Rect::new(x0, self.y(area.r0), x1, self.y(area.r1 + 1));
        if let Some((e, up, down)) = &style.diagonal {
            if *up {
                e.draw((at.x0, at.y1), (at.x1, at.y0), &mut self.marks);
            }
            if *down {
                e.draw((at.x0, at.y0), (at.x1, at.y1), &mut self.marks);
            }
        }
        if let Some((kind, n)) = seen.icon {
            let size = (at.height() - 3.0)
                .min(f64::from(face.size) * 1.15)
                .max(4.0);
            let y = match style.down {
                Down::Top => at.y0 + 1.5,
                Down::Middle => at.center().y - size / 2.0,
                Down::Bottom => at.y1 - 1.5 - size,
            };
            super::rules::icon(
                kind,
                n,
                Rect::new(at.x0 + 2.5, y, at.x0 + 2.5 + size, y + size),
                &mut self.marks,
            );
            at.x0 += size + 3.0;
        }
        if seen.bare {
            return;
        }
        let code = seen.code.as_ref().unwrap_or(&style.code);
        let book = &self.grid.book;
        let answer;
        let value = if let Value::Formula(f) = &cell.value {
            // 没存结果的公式，能算就算，算不了就把公式写出来。
            answer = match formula::evaluate(f, book, self.tab, r, c) {
                Some(Answer::Number(v)) => Value::Number(v),
                Some(Answer::Bool(b)) => Value::Bool(b),
                Some(Answer::Text(t)) => Value::Text(Arc::new(Phrase::plain(&t))),
                Some(Answer::Error(e)) => Value::Error(e.into()),
                Some(Answer::Blank) => Value::Number(0.0),
                _ => Value::Text(Arc::new(Phrase::plain(&format!("={}", f.text)))),
            };
            &answer
        } else {
            &cell.value
        };
        if let (true, Value::Bool(b)) = (style.check, value) {
            self.tick(*b, at, &style, face);
            return;
        }
        let source = self.tab.source.then(|| match value {
            Value::Number(v) => self
                .tab
                .formula(r, c)
                .unwrap_or_else(|| format::general(*v)),
            _ => self.tab.formula(r, c).unwrap_or_default(),
        });
        let source = source.filter(|s| !s.is_empty());
        let (shown, runs): (Shown, &[Run]) = match value {
            _ if source.is_some() => (
                Shown {
                    text: source.clone().unwrap_or_default(),
                    ..Shown::default()
                },
                &[],
            ),
            Value::Blank => return,
            Value::Number(v) if *v == 0.0 && !self.tab.zeros => return,
            Value::Number(v) => (format::show(*v, code, book.old_mac), &[]),
            Value::Text(t) => {
                let s = format::show_text(&t.text, code);
                let same = *s.text == *t.text;
                (s, if same { &t.runs } else { &[] })
            }
            Value::Bool(b) => (
                Shown {
                    text: if *b { "TRUE" } else { "FALSE" }.into(),
                    ..Shown::default()
                },
                &[],
            ),
            Value::Error(e) => (
                Shown {
                    text: e.to_string(),
                    ..Shown::default()
                },
                &[],
            ),
            Value::Formula(_) => return,
        };
        if shown.text.trim().is_empty() {
            return;
        }
        let formula = source.as_ref().is_some_and(|s| s.starts_with('='));
        let number = matches!(value, Value::Number(_)) && !formula;
        let across = match (style.across, value) {
            (Across::General, _) if formula => Across::Left,
            (Across::General, Value::Number(_)) => Across::Right,
            (Across::General, Value::Bool(_) | Value::Error(_)) => Across::Center,
            (Across::General, _) if style.turn == 255 => Across::Center,
            // 阿拉伯文、希伯来文开头的靠右。
            (Across::General, _) if backwards(&shown.text) => Across::Right,
            (Across::General, _) => Across::Left,
            (a, _) => a,
        };
        let mut base = face.clone();
        if let Some([r, g, b]) = shown.color {
            base.color = [r, g, b, 255];
        }
        let mut text = shown.text;
        let long = text.len();
        // 再长的话，后面的反正画到格子外面去了，排它却要几个 GB 的内存。
        if text.len() > LONGEST {
            text.truncate(text.floor_char_boundary(LONGEST));
        }
        if text.contains('\t') {
            // 制表符不是方框，空开一点。
            text = text.replace('\t', if runs.is_empty() { "    " } else { " " });
        }
        if runs.is_empty() && text.contains('\0') {
            text = text.replace('\0', "");
        }
        let filled = matches!(across, Across::Justify | Across::Spread);
        if style.turn == 255 && self.stacked(&text, &base, at, across, &style, set) {
            return;
        }
        // 不换行的格子里，文字中间的换行不起作用。
        if !(style.wrap || self.tab.breaks)
            && style.turn != 255
            && text.contains(['\n', '\r'])
            && !filled
        {
            if runs.is_empty() {
                text = text.replace(['\r', '\n'], "");
            } else {
                text = text.replace(['\r', '\n'], " ");
            }
        }
        if style.turn == 255 {
            text = text
                .chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(|c| [c, '\n'])
                .collect::<String>()
                .trim_end()
                .to_owned();
        }
        let level = f64::from(style.indent);
        let mut indent = level * self.tab.indent + f64::from(style.pad);
        if seen.tucked {
            // 透视表里能展开收起的标题，前面空出按钮的位置，一级比一级多让一点。
            indent += self.tab.default_height * (0.71 + 0.25 * level);
        }
        let (lp, rp) = match across {
            Across::Right => (PAD, PAD + indent),
            Across::Center | Across::Span => (PAD, PAD),
            Across::Spread => (PAD + indent, PAD + indent),
            _ => (PAD + indent, PAD),
        };
        let upright = style.turn == 0 || style.turn == 255;
        let room = (at.width() - lp - rp).max(1.0);
        let wraps = (style.wrap || filled) && !number && style.turn != 255;
        // 斜着、竖着的字，一行能有多长看格子有多高。
        let along = {
            let a = f64::from(if style.turn > 90 {
                style.turn - 90
            } else {
                style.turn
            })
            .to_radians();
            let (sin, cos) = (a.sin().abs(), a.cos().abs());
            ((at.height() - 3.0) / sin.max(0.01)).min((at.width() - 2.0 * PAD) / cos.max(0.01))
        };

        // 双线、会计用的下划线自己画。
        let ruled = base.underline && base.rule > 0 && runs.is_empty() && upright;
        let spans = |k: f32, text: &str| -> Vec<(Range<usize>, Look)> {
            let mut whole = base.look(k);
            whole.underline &= !ruled;
            if runs.is_empty() || style.turn == 255 {
                return vec![(0..text.len(), whole)];
            }
            runs.iter()
                .filter(|(r, _)| r.start < text.len())
                .map(|(r, f)| {
                    (
                        r.start..r.end.min(text.len()),
                        f.as_ref().map_or_else(|| whole.clone(), |f| f.look(k)),
                    )
                })
                .collect()
        };
        let align = match across {
            Across::Center | Across::Span => Align::Center,
            Across::Spread if number => Align::Center,
            Across::Right => Align::Right,
            Across::Justify => Align::Justify,
            _ => Align::Left,
        };
        let lay = |set: &mut Type, k: f32, text: &str| -> Vec<Line> {
            let setting = Setting {
                // 换行的地方要和 Excel 一样：两边一共只留 3.75 磅。
                width: wraps.then_some(if upright {
                    (room + 2.0 * PAD - 3.75) as f32
                } else {
                    along.max(1.0) as f32
                }),
                align: if wraps && upright { align } else { Align::Left },
                ..Setting::default()
            };
            set.lines(text, &spans(k, text), &[], &setting)
        };
        let mut lines = lay(set, 1.0, &text);
        let widest = |v: &[Line]| v.iter().map(|l| f64::from(l.width)).fold(0.0, f64::max);
        let mut width = widest(&lines);
        if number && upright && width > room + 0.6 {
            // 放不下时常规格式少写几位小数，别的格式把字缩小一点，不写成一串井号。
            if (code.is_empty() || code.eq_ignore_ascii_case("general"))
                && let Value::Number(v) = value
            {
                let n = (room / (width / text.chars().count().max(1) as f64)) as usize;
                text = shorter(*v, n.max(1));
                lines = lay(set, 1.0, &text);
                width = widest(&lines);
            }
        }
        if (style.shrink || number) && !wraps && upright && width > room + 0.6 {
            let k = (room / width).max(0.35) as f32;
            lines = lay(set, k, &text);
            width = widest(&lines);
        }
        if lines.is_empty() {
            return;
        }
        if across == Across::Spread && wraps && upright {
            let whole = spans(1.0, &text);
            let room = room.min(room + 2.0 * PAD - 3.75);
            for l in &mut lines {
                let gap = (room - f64::from(l.width)) / 2.0;
                match spread(set, l, &text, &whole, room) {
                    Some(new) => *l = new,
                    // 只有一个字、一个词的居中。
                    None => {
                        let marks = std::mem::take(&mut l.marks);
                        l.marks = shifted(marks, gap as f32, 0.0).collect();
                    }
                }
            }
            width = widest(&lines);
        }
        // 会计格式：货币符号靠左，数字靠右，中间撑开。
        // 去掉过字的，记的位置就对不上了。
        let gap = shown.gap.filter(|_| text.len() == long);
        if let (Some((i, c)), 1, true) = (gap, lines.len(), upright && width <= room) {
            let (left, right) = (text[..i].to_owned(), text[i..].to_owned());
            let mut look = base.look(1.0);
            look.underline &= !ruled;
            let (a, z) = (set.plain(&left, &look), set.plain(&right, &look));
            let one = &lines[0];
            let high = f64::from(one.ascent + one.descent);
            let top = match style.down {
                Down::Top => at.y0 + 0.8,
                Down::Middle => at.center().y - high / 2.0,
                Down::Bottom => at.y1 - high - 0.8 - f64::from(base.size) * 0.08,
            };
            let y = (top + f64::from(one.ascent)) as f32;
            let (x0, x1) = (
                at.x0 + lp + f64::from(a.width),
                at.x1 - rp - f64::from(z.width),
            );
            if c != ' ' {
                let f = set.plain(&c.to_string(), &look);
                let n = ((x1 - x0) / f64::from(f.width).max(0.5))
                    .floor()
                    .clamp(0.0, 500.0) as usize;
                for k in 0..n {
                    self.marks.extend(shifted(
                        f.marks.clone(),
                        (x0 + f64::from(f.width) * k as f64) as f32,
                        y,
                    ));
                }
            }
            self.marks.extend(shifted(a.marks, (at.x0 + lp) as f32, y));
            self.marks.extend(shifted(z.marks, x1 as f32, y));
            if ruled {
                self.rule(&base, (at.x0 + lp, at.x1 - rp), f64::from(y));
            }
            return;
        }
        // 行距：字体自己的高度，加上 Excel 留的一点空。
        let mut step = lines
            .iter()
            .map(|l| f64::from(l.ascent + l.descent))
            .fold(0.0, f64::max)
            .max(0.0);
        let solid = step;
        step = base
            .pitch()
            .map_or(solid + f64::from(base.size) * 0.16, |p| p.max(solid));
        let n = lines.len() as f64;
        if n > 1.0 && upright && step * n > at.height() - 1.0 {
            step = ((at.height() - 1.0) / n).max(solid * 0.92);
        }

        if !upright {
            let edged = style.edges[0].is_some() || style.edges[2].is_some();
            self.turned(lines, width, step, at, across, &style, edged);
            return;
        }
        // 文字比格子宽：伸到旁边的空格子里去。
        let mut clip = at;
        let mut start = at.x0 + lp;
        let mut span = room;
        if across == Across::Span {
            // 跨列居中：后面连着的空格子也算进来。
            let mut end = c + 1;
            while end < self.xs.len() as u32 - 1
                && self.tab.cell(r, end).is_some_and(|x| blank(&x.value))
                && self.style(r, end).across == Across::Span
            {
                end += 1;
            }
            (clip.x0, clip.x1) = self.span(c, end);
            start = clip.x0 + lp;
            span = clip.x1 - clip.x0 - lp - rp;
        }
        if let Some((left, right)) = spill.filter(|_| !wraps && !number && width > span + 0.6) {
            let over = width - span;
            let (dl, dr) = match align {
                Align::Center => (over / 2.0, over / 2.0),
                Align::Right => (over, 0.0),
                _ => (0.0, over),
            };
            let (x0, x1) = self.span(left, right);
            let reach = Rect::new(x0.min(clip.x0), at.y0, x1.max(clip.x1), at.y1);
            let drawn = Rect::new(
                (clip.x0 - dl).max(reach.x0),
                at.y0,
                (clip.x1 + dr).min(reach.x1),
                at.y1,
            );
            // 压住的网格线不画。
            if self.tab.lines && seen.fill.is_none() && drawn.width() > clip.width() + 0.5 {
                let hide = Rect::new(drawn.x0 + 0.5, at.y0 + 0.5, drawn.x1 - 0.5, at.y1 - 0.5);
                self.marks.push(rect(hide, WHITE));
            }
            clip = drawn;
        }
        if align == Align::Center && !wraps {
            start = clip.x0 + lp;
            span = clip.width() - lp - rp;
            if clip.width() > at.width() + 0.5 && across != Across::Span {
                start = at.x0 + lp;
                span = room;
            }
        }
        let loose = (at.height() - 1.6 - solid) / (n - 1.0).max(1.0);
        let apart = style.spread && n > 1.0 && loose > step;
        if apart {
            step = loose;
        }
        let height = step * n;
        let top = match style.down {
            _ if apart => at.y0 + 0.8 - (step - solid) / 2.0,
            Down::Top => at.y0 + 0.8,
            Down::Middle => at.y0 + (at.height() - height) / 2.0,
            Down::Bottom => at.y1 - height - 0.8,
        };
        let tight = width > clip.width() - 1.0 || height > at.height() + 1.0 && !apart;
        if tight {
            self.marks.push(Mark::Op(Op::PushClip {
                path: clip.to_path(0.1),
                even_odd: false,
            }));
        }
        let repeat = if across == Across::Fill && width > 0.5 {
            (room / width) as usize
        } else {
            1
        };
        for (i, l) in lines.into_iter().enumerate() {
            let y = top
                + step * i as f64
                + (step - f64::from(l.ascent + l.descent)) / 2.0
                + f64::from(l.ascent);
            let x = match (wraps, align) {
                (true, _) | (_, Align::Left | Align::Justify) => start,
                (_, Align::Center) => start + (span - f64::from(l.width)) / 2.0,
                (_, Align::Right) => at.x1 - rp - f64::from(l.width),
            };
            if ruled {
                let own = (x, x + f64::from(l.width));
                let whole = (at.x0 + lp, at.x1 - rp);
                self.rule(&base, if base.rule > 1 { whole } else { own }, y);
            }
            for k in 1..repeat {
                self.marks.extend(shifted(
                    l.marks.clone(),
                    (x + width * k as f64) as f32,
                    y as f32,
                ));
            }
            self.marks.extend(shifted(l.marks, x as f32, y as f32));
        }
        if tight {
            self.marks.push(Mark::Op(Op::Pop));
        }
    }

    /// 双下划线、会计用的下划线：从哪儿到哪儿，字的基线在哪儿。
    fn rule(&mut self, face: &Face, x: (f64, f64), y: f64) {
        let size = f64::from(face.size);
        let thick = (size * 0.055).max(0.5);
        let mut at = y + size * if face.rule > 1 { 0.22 } else { 0.1 };
        for _ in 0..if face.rule == 2 { 1 } else { 2 } {
            self.marks
                .push(rect(Rect::new(x.0, at, x.1, at + thick), face.color));
            at += thick * 2.4;
        }
    }

    /// 复选框。
    fn tick(&mut self, on: bool, at: Rect, style: &Style, face: &Face) {
        let size = f64::from(face.size) * 0.95;
        let x = match style.across {
            Across::Left => at.x0 + PAD,
            Across::Right => at.x1 - PAD - size,
            _ => at.center().x - size / 2.0,
        };
        let y = match style.down {
            Down::Top => at.y0 + 1.5,
            Down::Middle => at.center().y - size / 2.0,
            Down::Bottom => at.y1 - 1.5 - size,
        };
        let b = Rect::new(x, y, x + size, y + size);
        let stroke = |path: BezPath, w: f64, color: Rgba| {
            Mark::Op(Op::Stroke {
                path,
                stroke: specular_drawpage::kurbo::Stroke::new(w),
                paint: Paint::Solid(color),
            })
        };
        let round = b.inset(-size * 0.05).to_rounded_rect(size * 0.15);
        if on {
            self.marks.push(Mark::Op(Op::Fill {
                path: round.to_path(0.05),
                even_odd: false,
                paint: Paint::Solid(face.color),
            }));
            let mut p = BezPath::new();
            p.move_to((x + size * 0.24, y + size * 0.52));
            p.line_to((x + size * 0.43, y + size * 0.71));
            p.line_to((x + size * 0.77, y + size * 0.31));
            self.marks.push(stroke(p, size * 0.11, WHITE));
        } else {
            self.marks
                .push(stroke(round.to_path(0.05), size * 0.08, face.color));
        }
    }

    /// 一个字一个字往下写的，分成几列：换行的地方另起一列，写不下的也是，从右往左排。
    /// 只有一列的不归这里管。
    fn stacked(
        &mut self,
        text: &str,
        face: &Face,
        at: Rect,
        across: Across,
        style: &Style,
        set: &mut Type,
    ) -> bool {
        let look = face.look(1.0);
        let step = f64::from(face.size) * 1.25;
        let most = if style.wrap {
            ((at.height() - 1.0) / step).floor().max(1.0) as usize
        } else {
            usize::MAX
        };
        let columns: Vec<Vec<char>> = text
            .split('\n')
            .flat_map(|l| {
                let v: Vec<char> = l.chars().filter(|c| !c.is_whitespace()).collect();
                v.chunks(most).map(<[char]>::to_vec).collect::<Vec<_>>()
            })
            .collect();
        if columns.len() < 2 {
            return false;
        }
        let wide = step * columns.len() as f64;
        let right = match across {
            Across::Left => at.x0 + PAD + wide,
            Across::Right => at.x1 - PAD,
            _ => at.center().x + wide / 2.0,
        };
        let long = columns.iter().map(Vec::len).max().unwrap_or(0) as f64 * step;
        self.marks.push(Mark::Op(Op::PushClip {
            path: at.to_path(0.1),
            even_odd: false,
        }));
        for (i, v) in columns.iter().enumerate() {
            let x = right - step * (i as f64 + 0.5);
            let top = match style.down {
                Down::Top => at.y0 + 0.8,
                Down::Middle => at.center().y - long / 2.0,
                Down::Bottom => at.y1 - 0.8 - long,
            };
            for (k, c) in v.iter().enumerate() {
                let l = set.plain(&c.to_string(), &look);
                let y = top + step * (k as f64 + 0.5) + f64::from(l.ascent - l.descent) / 2.0;
                let x = x - f64::from(l.width) / 2.0;
                self.marks.extend(shifted(l.marks, x as f32, y as f32));
            }
        }
        self.marks.push(Mark::Op(Op::Pop));
        true
    }

    /// 斜着、竖着的字。
    #[expect(clippy::too_many_arguments, reason = "画一格的收尾，只有一处用")]
    fn turned(
        &mut self,
        lines: Vec<Line>,
        width: f64,
        step: f64,
        at: Rect,
        across: Across,
        style: &Style,
        edged: bool,
    ) {
        let deg = if style.turn > 90 {
            f64::from(style.turn) - 90.0
        } else {
            -f64::from(style.turn)
        };
        let height = step * lines.len() as f64;
        // 几行长短不一的，往哪头靠看上下怎么对齐。
        let lean = match (style.down, deg > 0.0) {
            (Down::Middle, _) => 0.5,
            (Down::Top, true) | (Down::Bottom, false) => 0.0,
            _ => 1.0,
        };
        let mut marks = Vec::new();
        for (i, l) in lines.into_iter().enumerate() {
            let x = (width - f64::from(l.width)) * lean - width / 2.0;
            let y = step * i as f64 + (step + f64::from(l.ascent - l.descent)) / 2.0 - height / 2.0;
            marks.extend(shifted(l.marks, x as f32, y as f32));
        }
        let a = deg.to_radians();
        let (bw, bh) = (
            width * a.cos().abs() + height * a.sin().abs(),
            width * a.sin().abs() + height * a.cos().abs(),
        );
        let cx = match across {
            Across::Center | Across::Span => at.center().x,
            Across::Right => at.x1 - PAD - bw / 2.0,
            _ => at.x0 + PAD + bw / 2.0,
        };
        let cy = match style.down {
            Down::Top => at.y0 + 1.5 + bh / 2.0,
            Down::Middle => at.center().y,
            Down::Bottom => at.y1 - 1.5 - bh / 2.0,
        };
        // 边框跟着斜的，居中、靠右也要跟着边框。
        let cx = if edged && matches!(across, Across::Center | Across::Right | Across::Span) {
            cx - (at.y1 - cy) / a.tan()
        } else {
            cx
        };
        // 立着的不出格子；斜着的可以伸到左右两边，不能盖住上下两行。
        let steep = a.cos().abs() < 0.02;
        let over = bh > at.height() + 0.5 || steep && bw > at.width() + 0.5;
        if over {
            let clip = if steep {
                at
            } else {
                Rect::new(at.x0 - bh, at.y0, at.x1 + bh, at.y1)
            };
            self.marks.push(Mark::Op(Op::PushClip {
                path: clip.to_path(0.1),
                even_odd: false,
            }));
        }
        let m = Affine::translate((cx, cy)) * Affine::rotate(a);
        for mut op in marks_to_ops(marks) {
            match &mut op {
                Op::Fill { path, .. } | Op::Stroke { path, .. } => path.apply_affine(m),
                Op::Image { transform, .. } => *transform = m * *transform,
                _ => {}
            }
            self.marks.push(Mark::Op(op));
        }
        if over {
            self.marks.push(Mark::Op(Op::Pop));
        }
    }

    fn sparks(&mut self) {
        for s in &self.tab.sparks {
            let (r, c) = s.at;
            if self.rows.contains(&r) && self.cols.contains(&c) {
                let (x0, x1) = self.span(c, c + 1);
                let b = Rect::new(x0, self.y(r), x1, self.y(r + 1)).inset(-3.0);
                if b.width() > 0.0 && b.height() > 0.0 {
                    spark(s, b, &mut self.marks);
                }
            }
        }
    }
}

/// 把一行字均匀撑到 `room` 那么宽；只有一个字、一个词的撑不开。
fn spread(
    set: &mut Type,
    line: &Line,
    text: &str,
    spans: &[(Range<usize>, Look)],
    room: f64,
) -> Option<Line> {
    let raw = text.get(line.range.clone())?;
    let own = raw.trim();
    let from = line.range.start + (raw.len() - raw.trim_start().len());
    let east = |c: char| c as u32 >= 0x2E80;
    let mut chars = own.char_indices().peekable();
    // 每个字后面能不能撑开。
    let mut gaps = Vec::new();
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|n| n.1);
        let open = next.is_some_and(|n| c.is_whitespace() || east(c) || east(n));
        gaps.push((i..i + c.len_utf8(), open));
    }
    let n = gaps.iter().filter(|g| g.1).count();
    if n == 0 {
        return None;
    }
    let looks = |space: f32| {
        let mut out: Vec<(Range<usize>, Look)> = Vec::new();
        for (r, open) in &gaps {
            let at = from + r.start;
            let Some((_, l)) = spans.iter().find(|(s, _)| s.contains(&at)) else {
                continue;
            };
            let l = Look {
                spacing: if *open { space } else { 0.0 },
                ..l.clone()
            };
            match out.last_mut() {
                Some((o, was)) if o.end == r.start && *was == l => o.end = r.end,
                _ => out.push((r.clone(), l)),
            }
        }
        out
    };
    let mut lay = |space: f32| {
        let v = set.lines(own, &looks(space), &[], &Setting::default());
        v.into_iter().next()
    };
    let bare = f64::from(lay(0.0)?.width);
    let space = (room - bare) / n as f64;
    (space > 0.0).then(|| lay(space as f32)).flatten()
}

fn spark(s: &Spark, b: Rect, out: &mut Vec<Mark>) {
    let all = || s.values.iter().flatten().copied();
    let (Some(least), Some(most)) = (all().reduce(f64::min), all().reduce(f64::max)) else {
        return;
    };
    let (mut lo, mut hi) = (s.range.0.unwrap_or(least), s.range.1.unwrap_or(most));
    if s.kind == 1 {
        // 有正有负的从零画起；都是正的，最矮的那根也露一点。
        if least < 0.0 {
            hi = hi.max(0.0);
        }
        if most > 0.0 && least < 0.0 {
            lo = lo.min(0.0);
        }
        if s.range.0.is_none() && least >= 0.0 {
            lo -= (hi - lo).abs().max(hi.abs() * 1e-6) * 0.08;
        }
        if s.range.1.is_none() && most < 0.0 {
            hi += (hi - lo).abs().max(lo.abs() * 1e-6) * 0.08;
        }
    }
    let n = s.values.len().max(1) as f64;
    let flat = hi - lo <= 0.0;
    let y = |v: f64| {
        if flat {
            b.center().y
        } else {
            (b.y1 - (v - lo) / (hi - lo) * b.height()).clamp(b.y0, b.y1)
        }
    };
    let last = s.values.iter().rposition(Option::is_some);
    let first = s.values.iter().position(Option::is_some);
    // 这个点标成什么颜色：最高最低的盖过头尾的，再盖过负的。
    let mark = |i: usize, v: f64| {
        let [high, low, head, tail, minus, each] = s.marks;
        high.filter(|_| v >= most)
            .or(low.filter(|_| v <= least))
            .or(head.filter(|_| Some(i) == first))
            .or(tail.filter(|_| Some(i) == last))
            .or(minus.filter(|_| v < 0.0))
            .or(each)
    };
    let place = |x: f64| if s.turned { b.x0 + b.x1 - x } else { x };
    if let Some(color) = s.axis {
        let at = match s.kind {
            2 => Some(b.center().y),
            _ => (lo <= 0.0 && hi >= 0.0 && !flat).then(|| y(0.0)),
        };
        if let Some(at) = at {
            Edge::thin(color)
                .thick(0.75)
                .draw((b.x0, at), (b.x1, at), out);
        }
    }
    if s.kind == 0 {
        let step = b.width() / (n - 1.0).max(1.0);
        let at = |i: usize| {
            let x = if n < 2.0 {
                b.center().x
            } else {
                b.x0 + step * i as f64
            };
            place(x)
        };
        let mut p = BezPath::new();
        let (mut open, mut dots) = (false, Vec::new());
        let have = |i: usize| s.values.get(i).is_some_and(Option::is_some);
        for (i, v) in s.values.iter().enumerate() {
            let Some(v) = *v else {
                open &= s.empty == Empty::Span;
                continue;
            };
            let q = Point::new(at(i), y(v));
            if open {
                p.line_to(q)
            } else {
                p.move_to(q)
            }
            open = true;
            // 前后都空着的一个点连不成线，点出来。
            let alone = s.empty != Empty::Span && !(i > 0 && have(i - 1)) && !have(i + 1);
            if let Some(c) = mark(i, v).or(alone.then_some(s.color)) {
                dots.push((q, c));
            }
        }
        out.push(Mark::Op(Op::Stroke {
            path: p,
            stroke: specular_drawpage::kurbo::Stroke::new(s.weight),
            paint: Paint::Solid(s.color),
        }));
        for (q, color) in dots {
            let r = s.weight * 1.2 + 0.5;
            let dot = specular_drawpage::kurbo::Circle::new(q, r);
            out.push(Mark::Op(Op::Fill {
                path: dot.to_path(0.05),
                even_odd: false,
                paint: Paint::Solid(color),
            }));
        }
        return;
    }
    let w = b.width() / n;
    for (i, v) in s.values.iter().enumerate() {
        let Some(v) = v.filter(|v| *v != 0.0) else {
            continue;
        };
        let x = b.x0 + w * i as f64;
        let mid = b.center().y;
        let (a, z) = if s.kind == 2 {
            (mid, if v > 0.0 { b.y0 } else { b.y1 })
        } else if flat {
            (b.y1, b.y0)
        } else {
            (y(0.0), y(v))
        };
        let (l, r) = (place(x + w * 0.12), place(x + w * 0.88));
        let color = mark(i, v).unwrap_or(s.color);
        out.push(rect(
            Rect::new(l.min(r), a.min(z), l.max(r), a.max(z)),
            color,
        ));
    }
}

/// 头一个有方向的字是不是从右往左写的。
fn backwards(t: &str) -> bool {
    t.chars().find(|c| c.is_alphabetic()).is_some_and(
        |c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}'),
    )
}

fn blank(v: &Value) -> bool {
    match v {
        Value::Blank => true,
        Value::Text(t) => t.text.is_empty(),
        _ => false,
    }
}

/// 常规格式的数字，最多写 `n` 个字符。
fn shorter(v: f64, n: usize) -> String {
    let whole = format!("{:.0}", v.trunc()).len() + usize::from(v < 0.0 && v.trunc() == 0.0);
    if whole > n {
        let digits = n.saturating_sub(6 + usize::from(v < 0.0)).min(9);
        let s = format!("{v:.digits$E}");
        // Rust 写 1E9，Excel 写 1E+09。
        let s = match s.split_once('E') {
            Some((m, e)) => {
                let (sign, e) = e.strip_prefix('-').map_or(('+', e), |e| ('-', e));
                format!("{m}E{sign}{e:0>2}")
            }
            None => s,
        };
        // 写成指数也放不下，就写整数，后面再缩小。
        return if s.len() <= n { s } else { format!("{v:.0}") };
    }
    let places = n.saturating_sub(whole + 1).min(10);
    let s = format!("{v:.places$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

fn gradient(b: Rect, angle: Option<f64>, stops: &[(f32, Rgba)]) -> Mark {
    let stops: Vec<Stop> = stops
        .iter()
        .map(|(o, c)| Stop {
            offset: *o,
            color: *c,
        })
        .collect();
    let paint = match angle {
        Some(a) => {
            let a = a.to_radians();
            let d = Point::new(a.cos() * b.width() / 2.0, a.sin() * b.height() / 2.0);
            let c = b.center();
            Paint::Linear {
                start: Point::new(c.x - d.x, c.y - d.y),
                end: Point::new(c.x + d.x, c.y + d.y),
                stops,
            }
        }
        None => Paint::Radial {
            transform: Affine::translate((b.center().x, b.center().y))
                * Affine::scale_non_uniform(b.width() * 0.71, b.height() * 0.71),
            stops,
        },
    };
    Mark::Op(Op::Fill {
        path: b.to_path(0.1),
        even_odd: false,
        paint,
    })
}

/// 把一份改动盖到格子上。`done` 记着底色、字、边框是不是已经由更优先的规则定了。
fn put_on(d: &Diff, s: &Style, out: &mut Seen, done: &mut [bool; 3]) {
    if let (false, Some(f)) = (done[0], &d.fill) {
        out.fill = Some(f.clone());
        done[0] = true;
    }
    if !done[1]
        && (d.color.is_some()
            || d.bold.is_some()
            || d.italic.is_some()
            || d.strike.is_some()
            || d.underline.is_some())
    {
        let f = out.face.get_or_insert_with(|| (*s.face).clone());
        f.color = d.color.unwrap_or(f.color);
        f.bold = d.bold.unwrap_or(f.bold);
        f.italic = d.italic.unwrap_or(f.italic);
        f.strike = d.strike.unwrap_or(f.strike);
        f.underline = d.underline.unwrap_or(f.underline);
        done[1] = true;
    }
    if !done[2] && d.edges.iter().any(Option::is_some) {
        for (i, e) in d.edges.into_iter().enumerate() {
            if e.is_some() {
                (out.edges[i], out.ranks[i]) = (e, looks::OWN + 1);
            }
        }
        done[2] = true;
    }
    if out.code.is_none() {
        out.code = d.code.clone();
    }
}

/// 表格样式垫在格子自己的格式下面。
fn dress(t: &Table, r: u32, c: u32, s: &Style, out: &mut Seen) {
    let mut worn = Vec::new();
    match &t.pivot {
        Some(p) => {
            p.wear(&t.look, t.area, r, c, &mut worn);
            out.tucked = p.tucked(r - t.area.r0, c - t.area.c0);
        }
        None => t.wear(r, c, &mut worn),
    }
    // 越靠前越优先。
    let mut parts: Vec<(u8, &Diff, Area)> = worn
        .into_iter()
        .map(|(i, a)| (looks::rank(i, t.pivot.is_some()), &t.look.parts[i], a))
        .collect();
    parts.sort_by_key(|p| std::cmp::Reverse(p.0));
    for (rank, d, area) in &parts {
        if out.fill.is_none() {
            out.fill = d.fill.clone();
        }
        let sides = [
            if c == area.c0 { d.edges[0] } else { d.inner[1] },
            if r == area.r0 { d.edges[1] } else { d.inner[0] },
            if c == area.c1 { d.edges[2] } else { d.inner[1] },
            if r == area.r1 { d.edges[3] } else { d.inner[0] },
        ];
        for (i, e) in sides.into_iter().enumerate() {
            if out.edges[i].is_none() && e.is_some() {
                (out.edges[i], out.ranks[i]) = (e, *rank);
            }
        }
    }
    let first =
        |get: &dyn Fn(&Diff) -> Option<bool>| parts.iter().find_map(|p| get(p.1)).unwrap_or(false);
    let mut face = (*s.face).clone();
    if s.face.auto {
        face.color = parts.iter().find_map(|p| p.1.color).unwrap_or(face.color);
    }
    face.bold |= first(&|d| d.bold);
    face.italic |= first(&|d| d.italic);
    face.strike |= first(&|d| d.strike);
    face.underline |= first(&|d| d.underline);
    if face != *s.face {
        out.face = Some(face);
    }
}

impl Table {
    /// 这一格套样式的哪几个部位。
    fn wear(&self, r: u32, c: u32, out: &mut Worn) {
        let a = self.area;
        let head = self.header && r == a.r0;
        let foot = self.total && r == a.r1;
        let row = Area { r0: r, r1: r, ..a };
        if head || foot {
            let (line, corners) = if head {
                (looks::HEAD, looks::HEAD_CELLS)
            } else {
                (looks::TOTAL, looks::TOTAL_CELLS)
            };
            if self.last && c == a.c1 {
                out.push((corners + 1, Area::one(r, c)));
            }
            if self.first && c == a.c0 {
                out.push((corners, Area::one(r, c)));
            }
            out.push((line, row));
        }
        if self.first && c == a.c0 {
            out.push((looks::FIRST, Area { c1: c, ..a }));
        }
        if self.last && c == a.c1 {
            out.push((looks::LAST, Area { c0: c, ..a }));
        }
        if !head && !foot {
            let top = a.r0 + u32::from(self.header);
            let bottom = a.r1 - u32::from(self.total && a.r1 > a.r0);
            if self.row_bands {
                let (k, x) = self.look.band(looks::ROWS, r - top, bottom - top);
                let area = Area {
                    r0: top + x.start,
                    r1: top + x.end,
                    ..a
                };
                out.push((k, area));
            }
            if self.col_bands {
                let (k, x) = self.look.band(looks::COLS, c - a.c0, a.c1 - a.c0);
                let area = Area {
                    r0: top,
                    r1: bottom,
                    c0: a.c0 + x.start,
                    c1: a.c0 + x.end,
                };
                out.push((k, area));
            }
        }
        out.push((looks::WHOLE, a));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 图表工作表一格也没有；补出来的空格子不算写了东西的。
    #[test]
    fn counts_only_what_is_written() {
        let chart = Tab {
            chart: true,
            ..Tab::default()
        };
        let cell = |col, value| Cell {
            col,
            style: 0,
            value,
        };
        let text = || Value::Text(Arc::new(Phrase::plain("字")));
        let mut sheet = Tab {
            rows: vec![Row {
                n: 2,
                cells: vec![cell(1, text()), cell(6, Value::Blank)],
                ..Row::default()
            }],
            ..Tab::default()
        };
        sheet.lay_out(&[Style::default()], (10, 10), &[]);
        let g = Book::of(vec![chart, sheet]).into_pages();
        assert_eq!(g.plans[0].used, (0, 0));
        assert_eq!(g.plans[1].used, (3, 2));
    }

    #[test]
    fn addresses() {
        assert_eq!(
            Area::parse("B2:D5"),
            Some(Area {
                r0: 1,
                c0: 1,
                r1: 4,
                c1: 3
            })
        );
        assert_eq!(Area::parse("$AA$10"), Some(Area::one(9, 26)));
        assert_eq!(
            Area::parse("C:C"),
            Some(Area {
                r0: 0,
                c0: 2,
                r1: 1_048_575,
                c1: 2
            })
        );
        assert_eq!(Area::parse("Rate"), None);
        assert_eq!(
            [0, 25, 26, 701, 702].map(letters),
            ["A", "Z", "AA", "ZZ", "AAA"]
        );
    }

    #[test]
    fn pages_do_not_cut_charts() {
        let at: Vec<f64> = (0..=100).map(|i| f64::from(i) * 10.0).collect();
        assert_eq!(cuts(&at, 300.0, 0.0, Vec::new()).len(), 4);
        // 压在分页处的图挪到下一页。
        let v = cuts(&at, 300.0, 0.0, vec![(250.0, 400.0)]);
        assert_eq!(v[0], 0..25);
        // 冻结的行占掉一部分。
        assert_eq!(cuts(&at, 300.0, 100.0, Vec::new())[1], 30..50);
    }

    #[test]
    fn numbers_get_shorter() {
        assert_eq!(shorter(5.43219876, 6), "5.4322");
        assert_eq!(shorter(-0.5, 10), "-0.5");
        assert_eq!(shorter(123_456_789_012.0, 7), "1.2E+11");
        assert_eq!(shorter(1234.0, 4), "1234");
        assert_eq!(shorter(144.0, 2), "144");
    }
}
