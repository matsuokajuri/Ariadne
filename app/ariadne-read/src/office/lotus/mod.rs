//! Lotus 1-2-3、Quattro Pro、Microsoft Works 的电子表格：Excel 之前和同时代的那几家。
//!
//! 都是一条接一条的记录：种类、长度、内容。差别在格子怎么写位置、数字怎么压缩、样子存在
//! 哪儿，所以按格式分开读，读出来都是同一种 [`Board`]，最后一起摆成表格。
//! 算好的结果都存着，公式只用来给人看；没存结果的才自己算。

mod nine;
mod records;
mod three;
mod tokens;
mod words;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use specular_cfb::Cfb;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::csv::{HIGH, WIDE, rough};
use super::formula::Formula;
use super::grid::{
    Across, Area, Book, Cell, Column, Dash, Down, Edge, Face, Fill, Note, Phrase, Row, Style, Tab,
    Value, Written,
};
use super::old::u16_at;
use super::records::extent;
use crate::page::session;

/// 最多多少列、多少行、多少格，写坏了的行号列号不能把内存占满。
const MOST: (u32, u32) = (16_384, 1_048_576);
const MOST_CELLS: usize = 4_000_000;
const MOST_SHEETS: usize = 4096;

/// 一条条记录：种类和内容。末尾缺了一截的，最后一条不要。
struct Records<'a> {
    b: &'a [u8],
    at: usize,
    /// 第 15 位是记号：长度有四个字节（Quattro Pro 9 起）。
    long: bool,
    /// 最后一条没有写完。
    cut: bool,
}

impl<'a> Records<'a> {
    fn new(b: &'a [u8], long: bool) -> Records<'a> {
        Records {
            b,
            at: 0,
            long,
            cut: false,
        }
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<(u16, &'a [u8])> {
        let kind = u16_at(self.b, self.at)?;
        let big = self.long && kind & 0x8000 != 0;
        let (len, head) = if big {
            (super::old::u32_at(self.b, self.at + 2)? as usize, 6)
        } else {
            (usize::from(u16_at(self.b, self.at + 2)?), 4)
        };
        let from = self.at + head;
        let Some(body) = self.b.get(from..from.checked_add(len)?) else {
            self.cut = true;
            self.at = self.b.len();
            return None;
        };
        self.at = from + len;
        Some((if self.long { kind & 0x7FFF } else { kind }, body))
    }
}

/// 一格的样子。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Look {
    /// 数字格式，空的是常规。
    code: String,
    across: Side,
    /// 0 靠下，1 居中，2 靠上。
    down: u8,
    wrap: bool,
    turn: i16,
    font: Arc<str>,
    /// 半点；0 是没写。
    size: u16,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    ink: Option<[u8; 3]>,
    fill: Option<[u8; 3]>,
    /// 左、上、右、下的线。
    edges: [Line; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Side {
    #[default]
    General,
    Left,
    Center,
    Right,
    Fill,
    Justify,
    Span,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Line {
    #[default]
    None,
    Thin,
    Thick,
    Double,
    Dotted,
    Dashed,
}

impl Look {
    fn style(&self) -> Style {
        let usual = Face::default();
        let face = Face {
            name: match &*self.font {
                "" => "Arial".into(),
                _ => Arc::clone(&self.font),
            },
            size: match self.size {
                0 => 10.0,
                n => (f32::from(n) / 2.0).clamp(1.0, 409.0),
            },
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strike: self.strike,
            color: self.ink.map_or(usual.color, |[r, g, b]| [r, g, b, 255]),
            auto: self.ink.is_none(),
            ..usual
        };
        let edge = |l: Line| {
            let thin = Edge::thin([0, 0, 0, 255]);
            Some(match l {
                Line::None => return None,
                Line::Thin => thin,
                Line::Thick => thin.thick(1.5),
                Line::Double => Edge {
                    dash: Dash::Double,
                    ..thin
                },
                Line::Dotted => Edge {
                    dash: Dash::Dotted,
                    ..thin
                },
                Line::Dashed => Edge {
                    dash: Dash::Dashed,
                    ..thin
                },
            })
        };
        Style {
            face: Arc::new(face),
            fill: self.fill.map(|[r, g, b]| Fill::Solid([r, g, b, 255])),
            edges: self.edges.map(edge),
            code: match self.code.as_str() {
                "" => "General".into(),
                c => c.into(),
            },
            across: match self.across {
                Side::General => Across::General,
                Side::Left => Across::Left,
                Side::Center => Across::Center,
                Side::Right => Across::Right,
                Side::Fill => Across::Fill,
                Side::Justify => Across::Justify,
                Side::Span => Across::Span,
            },
            down: match self.down {
                1 => Down::Middle,
                2 => Down::Top,
                _ => Down::Bottom,
            },
            wrap: self.wrap,
            turn: self.turn,
            ..Style::default()
        }
    }
}

/// 一张表。
#[derive(Default)]
struct Board {
    name: String,
    /// 行、列在前。
    cells: BTreeMap<(u32, u32), (Look, Value)>,
    formulas: BTreeMap<(u32, u32), String>,
    /// 点；0 是藏起来的。
    widths: BTreeMap<u32, f64>,
    heights: BTreeMap<u32, f64>,
    width: Option<f64>,
    height: Option<f64>,
    merges: Vec<Area>,
    notes: BTreeMap<(u32, u32), String>,
    /// 0 不显示。
    hide_zeros: bool,
    /// 第一行是各列的名字。
    head: bool,
}

impl Board {
    fn put(&mut self, at: (u32, u32), look: Look, value: Value) {
        if at.0 < MOST.1 && at.1 < MOST.0 && self.cells.len() < MOST_CELLS {
            self.cells.insert(at, (look, value));
        }
    }

    /// 一格算出来是一段字：结果写在后一条记录里。
    fn answer(&mut self, at: (u32, u32), text: &str) {
        match self.cells.get_mut(&at) {
            Some(c) => c.1 = phrase(text),
            None => self.put(at, Look::default(), phrase(text)),
        }
    }

    /// 公式算出来的数；不是数的是出了错，或者结果是一段字、写在后面。
    fn formula(&mut self, at: (u32, u32), look: Look, result: Option<f64>, text: Option<String>) {
        let value = match (result.filter(|v| v.is_finite()), &text) {
            (Some(v), _) => Value::Number(v),
            (None, Some(t)) => Value::Formula(Arc::new(Formula::new(t, at))),
            (None, None) => Value::Error("#N/A".into()),
        };
        self.put(at, look, value);
        if let Some(t) = text {
            self.formulas.insert(at, t);
        }
    }

    fn finish(mut self, styles: &mut Styles) -> Tab {
        let mut widths = std::mem::take(&mut self.widths);
        let size = f64::from(Look::default().style().face.size);
        // 没写列宽、字又多的，撑开一些。
        if self.width.is_none() {
            for ((_, c), (_, v)) in &self.cells {
                let long = match v {
                    Value::Text(t) => (t.text.lines())
                        .map(|l| l.chars().take(300).map(rough).sum::<f64>())
                        .fold(0.0, f64::max),
                    _ => continue,
                };
                let need = (long * size + 9.0).min(WIDE);
                if need > 54.0 && !widths.contains_key(c) {
                    widths.insert(*c, need);
                }
            }
        }
        let mut formulas = Vec::new();
        for (at, text) in std::mem::take(&mut self.formulas) {
            formulas.push(Written {
                at,
                text: text.into(),
                home: at,
            });
        }
        let heights = &self.heights;
        let start = |n: u32| Row {
            n,
            height: heights.get(&n).map(|h| *h as f32),
            hidden: heights.get(&n) == Some(&0.0),
            ..Row::default()
        };
        let mut rows: Vec<Row> = Vec::new();
        for ((r, c), (look, value)) in std::mem::take(&mut self.cells) {
            if rows.last().is_none_or(|x| x.n != r) {
                rows.push(start(r));
            }
            if let Some(x) = rows.last_mut() {
                x.cells.push(Cell {
                    col: c,
                    style: styles.number(look),
                    value,
                });
            }
        }
        // 只写了高度、夹在中间的空行。
        let last = rows.last().map_or(0, |r| r.n);
        for n in heights.keys().filter(|n| **n < last) {
            if let Err(i) = rows.binary_search_by_key(n, |r| r.n) {
                rows.insert(i, start(*n));
            }
        }
        Tab {
            name: self.name,
            rows,
            columns: (widths.iter())
                .map(|(c, w)| Column {
                    first: *c,
                    last: *c,
                    width: Some(*w),
                    hidden: *w <= 0.0,
                    style: None,
                })
                .collect(),
            default_width: self.width.filter(|w| *w > 0.0).unwrap_or(54.0),
            default_height: self.height.filter(|h| *h > 0.0).unwrap_or(HIGH),
            merges: self.merges,
            notes: (self.notes.into_iter())
                .filter(|n| !n.1.trim().is_empty())
                .map(|(at, text)| Note { at, text })
                .collect(),
            lines: true,
            zeros: !self.hide_zeros,
            formulas,
            frozen: (u32::from(self.head), 0),
            ..Tab::default()
        }
    }
}

/// 用过的样子，一种只存一份。
#[derive(Default)]
struct Styles {
    all: Vec<Style>,
    known: HashMap<Look, u32>,
}

impl Styles {
    fn number(&mut self, look: Look) -> u32 {
        let all = &mut self.all;
        *self.known.entry(look).or_insert_with_key(|l| {
            all.push(l.style());
            all.len() as u32 - 1
        })
    }
}

/// 读出来的一本。
#[derive(Default)]
struct Read {
    /// 说给用户听的格式名。
    kind: &'static str,
    boards: Vec<Board>,
    /// 没读全的地方。
    lacks: Vec<String>,
    cut: bool,
}

fn phrase(s: &str) -> Value {
    if s.is_empty() {
        Value::Blank
    } else {
        Value::Text(Arc::new(Phrase::plain(s)))
    }
}

/// 几个字宽是多少点：这几家都按打字机的字算，一英寸十个。
fn chars_wide(n: f64) -> f64 {
    if n <= 0.0 { 0.0 } else { n * 7.2 + 1.5 }
}

/// 几位小数的尾巴：`.00`。
fn tail(digits: u8) -> String {
    match digits {
        0 => String::new(),
        n => format!(".{}", "0".repeat(usize::from(n))),
    }
}

/// 数字格式的一个字节：高半边是种类，低半边是几位小数。1-2-3 的写法，Works 早期也用它。
fn code_of(b: u8, usual: u8) -> String {
    let n = b & 0xF;
    let t = tail(n);
    match (b >> 4) & 7 {
        0 => format!("0{t}"),
        1 => format!("0{t}E+00"),
        2 => format!("\"$\"#,##0{t}_);(\"$\"#,##0{t})"),
        3 => format!("0{t}%"),
        4 => format!("#,##0{t}_);(#,##0{t})"),
        7 => match n {
            2 => "dd-mmm-yy",
            3 => "dd-mmm",
            4 => "mmm-yy",
            6 => ";;;",
            7 => "hh:mm:ss AM/PM",
            8 => "hh:mm AM/PM",
            9 => "mm/dd/yy",
            10 => "mm/dd",
            11 => "hh:mm:ss",
            12 => "hh:mm",
            // 照整张表的来；整张表的也写着“照整张表的”，就是常规。
            15 if usual & 0x7F != 0x7F => return code_of(usual, 0x7F),
            _ => "",
        }
        .to_owned(),
        _ => String::new(),
    }
}

/// 字前面的记号：怎么对齐。`|` 起头的只给打印机看，不显示。
fn prefix(b: u8) -> Option<Side> {
    Some(match b {
        b'\'' => Side::Left,
        b'"' => Side::Right,
        b'^' => Side::Center,
        b'\\' => Side::Fill,
        b'|' => return None,
        _ => Side::General,
    })
}

/// 像不像这几家的文件。
pub fn sniff(b: &[u8]) -> bool {
    let Some((kind, len)) = u16_at(b, 0).zip(u16_at(b, 2)) else {
        return false;
    };
    let version = u16_at(b, 4).unwrap_or(0);
    match (kind, len) {
        (0, 2) => matches!(
            version,
            0x0404..=0x0406 | 0x5120 | 0x5121 | 0x1001 | 0x1002 | 0x1007
        ),
        (0, 14..=64) => matches!(version, 0x1000..=0x100F),
        // Works 3、4。
        (0xFF, 2) => version == 0x0404,
        // Works 的数据库，DOS 版和 Windows 版的。
        (0x5420 | 0x54FF, 2) => version == 0,
        (1, 14) => b.get(4..8) == Some(b"QPW9"),
        _ => false,
    }
}

/// 复合文档里装着的 Quattro Pro 表格和 Works 的表格、数据库。
fn inside(b: &[u8]) -> Option<Vec<u8>> {
    let file = specular_cfb::sniff(b)
        .then(|| Cfb::open(b).ok())
        .flatten()?;
    ["NativeContent_MAIN", "PerfectOffice_MAIN", "MN0"]
        .iter()
        .find_map(|n| file.read(n).ok())
        .map(|d| d.into_owned())
        .filter(|d| sniff(d))
}

/// 内容是这几家的表格才打开。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if sniff(b) {
        return Some(show(source, b));
    }
    let own = inside(b)?;
    Some(show(source, &own))
}

fn show(source: &Arc<Source>, b: &[u8]) -> Result<Arc<dyn Session>> {
    let book = Arc::new(book(source, b)?.into_pages());
    session(book, Arc::clone(source), Format::Csv)
}

fn book(source: &Arc<Source>, b: &[u8]) -> Result<Book> {
    let read = match (u16_at(b, 0), u16_at(b, 2)) {
        (Some(1), _) => nine::read(source, b),
        (Some(0), Some(14..)) => three::read(source, b),
        _ => records::read(source, b),
    };
    let mut read = read.map_err(crate::told)?;
    // 第 3 版以前，字体、颜色和线另存在同名的文件里。
    let beside = |e: &&str| source.path().with_extension(e).is_file();
    if ["fm3", "fmt", "all"].iter().any(beside) && read.kind.starts_with("Lotus") {
        let why = t!("字体、颜色和边框保存在同名的格式文件中，未显示");
        read.lacks.push(why.into());
    }
    read.boards.retain(|b| !b.cells.is_empty());
    if read.boards.is_empty() {
        return Err(crate::told(t!("表格为空")));
    }
    let one = read.boards.len() == 1;
    let mut styles = Styles::default();
    styles.number(Look::default());
    let mut tabs = Vec::new();
    for (i, mut b) in read.boards.into_iter().enumerate() {
        if b.name.trim().is_empty() {
            b.name = match source.path().file_stem() {
                Some(n) if one => n.to_string_lossy().into_owned(),
                _ => super::grid::letters(i as u32),
            };
        }
        tabs.push(b.finish(&mut styles));
    }
    let rows = tabs[0].rows.last().map_or(0, |r| r.n + 1);
    let last = |t: &Tab| {
        (t.rows.iter())
            .filter_map(|r| r.cells.last())
            .map(|c| c.col as usize + 1)
            .max()
    };
    let columns = last(&tabs[0]).unwrap_or(0);
    for t in &mut tabs {
        t.lay_out(&styles.all, (0, 0), &[]);
    }
    let mut book = Book::of(tabs);
    book.styles = styles.all;
    book.about = extent(read.kind, rows, columns);
    book.torn = read.lacks;
    if read.cut {
        book.torn.push(t!("文件不完整，末尾数据缺失").into());
    }
    Ok(book)
}

#[cfg(test)]
mod tests;
