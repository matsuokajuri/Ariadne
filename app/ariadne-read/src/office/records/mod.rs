//! 数据文件：SQLite、Access、DBF、Parquet、Arrow、ORC、Avro，SPSS、Stata、SAS、R 的数据，还有抓包、
//! 事件日志、模型的权重、家谱和语音标注。一张表一张工作表，第一行是列名，和电子表格一样翻看、
//! 查找、复制。翻到哪儿读哪儿，几千万行也马上能看。

pub(crate) mod access;
pub(crate) mod anki;
mod avro;
mod base;
pub(crate) mod coded;
mod columns;
mod dbf;
mod dta;
mod events;
mod evt;
pub mod genes;
pub(crate) mod kin;
pub(crate) mod orc;
pub(crate) mod pairs;
pub(crate) mod pickle;
mod prism;
mod prism10;
mod rdata;
mod sas;
mod sav;
mod sqlite;
mod study;
pub mod traces;
pub(crate) mod weights;
mod words;

pub(super) use coded::{Charset, numbered};
pub(super) use dbf::guess;
pub(crate) use sqlite::wrong;

use std::ops::Range;
use std::sync::Arc;

use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, Format, Result, Session};
use specular_drawpage::kurbo::Rect;

use super::csv::{HIGH, WIDE, columns, rough};
use super::grid::{
    Across, Book, Cell, Down, Edge, Face, Fill, Grid, Phrase, Row, Style, Tab, Value,
};
use super::table::{Hits, Lines, Plan, Rows, Spot, Table, Tally, matches, name, paint, shown};
use crate::page::{Pages, Sheet, session};
use crate::pixels::Rgba;
use crate::words::Needle;

/// 补几行几列空的。
const SPARE: (u64, usize) = (50, 12);
/// 当一页纸看时画几行。
const PAGE: u64 = 50;
/// 一格最多画这么多字，再长也看不见。
const BRIEF: usize = 400;

/// 一格里的数据。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Datum {
    pub text: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Text,
    Number(f64),
    /// 不是内容，是说明：空值、二进制数据有多大。写得淡一些。
    Faint,
}

/// 数据表有多大，给人看的。
pub(super) fn extent(kind: &str, rows: impl std::fmt::Display, columns: usize) -> String {
    tf!(
        "{kind} 数据表，{rows} 行 × {columns} 列",
        kind,
        rows,
        columns
    )
}

impl Datum {
    pub fn text(s: impl Into<String>) -> Datum {
        Datum {
            text: s.into(),
            kind: Kind::Text,
        }
    }
    pub fn int(v: impl Into<i128>) -> Datum {
        let v = v.into();
        Datum {
            text: v.to_string(),
            kind: Kind::Number(v as f64),
        }
    }
    pub fn real(v: f64) -> Datum {
        Datum {
            text: format!("{v:?}"),
            kind: Kind::Number(v),
        }
    }
    pub fn yes(v: bool) -> Datum {
        Datum::text(if v { "true" } else { "false" })
    }
    pub fn faint(s: impl Into<String>) -> Datum {
        Datum {
            text: s.into(),
            kind: Kind::Faint,
        }
    }
    pub fn null() -> Datum {
        Datum::faint("NULL")
    }
    /// 二进制数据：认得出是什么的写明。
    pub fn bytes(head: &[u8], len: u64) -> Datum {
        let what = match head {
            [0x89, b'P', b'N', b'G', ..] => t!("PNG 图片"),
            [0xFF, 0xD8, 0xFF, ..] => t!("JPEG 图片"),
            [b'G', b'I', b'F', b'8', ..] => t!("GIF 图片"),
            [b'%', b'P', b'D', b'F', ..] => "PDF",
            [b'P', b'K', 3, 4, ..] => "ZIP",
            [0x1F, 0x8B, ..] => "GZIP",
            _ => t!("二进制数据"),
        };
        let size = crate::facts::bytes(len);
        Datum::faint(format!("[{}]", ariadne_lang::clauses(&[what, &size])))
    }

    /// 复制、点开时给的字：空值什么也没有。
    fn say(&self) -> &str {
        if self.kind == Kind::Faint && self.text == "NULL" {
            ""
        } else {
            &self.text
        }
    }
}

/// 一张表的数据从哪儿来。行号从零起，不算列名那一行。
pub trait Records: Send + Sync {
    fn heads(&self) -> &[String];
    fn count(&self) -> u64;
    /// 跳到很后面去读快不快。
    fn quick(&self) -> bool {
        true
    }
    /// 从第 `from` 行起 `n` 行里的这几列；`brief` 是只要看个样子，很长的字可以不给全。
    fn read(&self, from: u64, n: usize, cols: Range<usize>, brief: bool) -> Vec<Vec<Datum>>;
}

struct Leaf {
    records: Box<dyn Records>,
    widths: Vec<f64>,
}

struct Ledger {
    leaves: Vec<Leaf>,
    plans: Vec<Plan>,
    what: String,
    torn: Vec<String>,
}

/// 认得的数据文件。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let bytes = source.bytes();
    let stem = source
        .path()
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let made = if bytes.starts_with(sqlite::MAGIC) {
        sqlite::open(source)
    } else if access::sniff(bytes) {
        access::open(source)
    } else if columns::is_parquet(bytes) {
        columns::parquet(source, stem)
    } else if columns::is_arrow(bytes) {
        columns::arrow(source, stem)
    } else if avro::is_avro(bytes) {
        avro::open(source, stem)
    } else if orc::is_orc(bytes) || orc::is_cut(bytes) && crate::extension(source.path()) == "orc" {
        orc::open(source, stem)
    } else if sav::is_sav(bytes) {
        sav::open(source, stem)
    } else if dta::is_dta(bytes) {
        dta::open(source, stem)
    } else if sas::is_table(bytes) {
        sas::open(source, stem)
    } else if sas::is_transport(bytes) {
        sas::open_transport(source)
    } else if events::is_log(bytes) {
        events::open(source, stem)
    } else if evt::is_log(bytes) {
        evt::open(source, stem)
    } else if traces::is_capture(bytes) {
        traces::open(source, stem)
    } else if crate::extension(source.path()) == "dbf" {
        dbf::open(source, stem)
    } else if crate::extension(source.path()) == "por" && sav::is_por(bytes) {
        sav::open_por(source, stem)
    } else if matches!(
        crate::extension(source.path()).as_str(),
        "rds" | "rda" | "rdata" | "rdb"
    ) && rdata::is_r(bytes)
    {
        rdata::open(source, stem)
    } else if matches!(
        crate::extension(source.path()).as_str(),
        "db" | "db3" | "s3db" | "sl3" | "sqlite" | "sqlite3"
    ) && sqlite::locked(bytes)
    {
        Err(crate::told(t!("数据库可能已加密，或不是 SQLite 数据库")))
    } else if pairs::is(&crate::extension(source.path())) || pairs::is_qt(bytes) {
        pairs::open(source, stem)?
    } else if pickle::is(&crate::extension(source.path())) {
        pickle::open(source, stem)?
    } else if weights::is(&crate::extension(source.path())) {
        weights::open(source, stem)?
    } else if genes::is(&crate::extension(source.path()), bytes) {
        genes::open(source, stem)
    } else if crate::extension(source.path()) == "raw" {
        genes::points(bytes)?
    } else if crate::extension(source.path()) == "pzfx" {
        prism::open(source, &stem)?
    } else if crate::extension(source.path()) == "prism" {
        prism10::open(source, &stem)?
    } else if crate::extension(source.path()) == "mks" {
        words::open(source)?
    } else if crate::extension(source.path()) == "odb" {
        base::open(source)?
    } else if kin::is(&crate::extension(source.path())) {
        kin::open(source, stem)?
    } else {
        return None;
    };
    Some(made.and_then(|whole| given(source, whole)))
}

fn given(source: &Arc<Source>, (what, list, torn): Whole) -> Result<Arc<dyn Session>> {
    let ledger = Ledger::new(what, list, torn);
    session(Arc::new(ledger), Arc::clone(source), Format::Csv)
}

/// 是什么、每张表的名字和数据、哪些读不了。
type Whole = (String, Vec<(String, Box<dyn Records>)>, Vec<String>);
type Made = Result<Whole>;

fn styles() -> Vec<Style> {
    let base = Style {
        down: Down::Middle,
        ..Style::default()
    };
    let ink = |bold, color| {
        Arc::new(Face {
            bold,
            color,
            auto: false,
            ..Face::default()
        })
    };
    let mut head = base.clone();
    head.face = ink(true, [0, 0, 0, 255]);
    head.fill = Some(Fill::Solid([234, 238, 245, 255]));
    head.edges = [None, None, None, Some(Edge::thin([170, 178, 190, 255]))];
    let faint = Style {
        face: ink(false, [160, 166, 176, 255]),
        ..base.clone()
    };
    let number = Style {
        across: Across::Right,
        ..base.clone()
    };
    vec![base, number, head, faint]
}

fn row(n: u32, cells: impl Iterator<Item = (u32, u32, String)>) -> Row {
    let cells = cells
        .map(|(col, style, text)| Cell {
            col,
            style,
            value: if text.is_empty() {
                Value::Blank
            } else {
                // 只画一行，换行的地方接着写。
                let text = text.replace(['\r', '\n', '\t'], " ");
                Value::Text(Arc::new(Phrase::plain(&text)))
            },
        })
        .collect();
    Row {
        n,
        cells,
        height: Some(HIGH as f32),
        ..Row::default()
    }
}

impl Ledger {
    fn new(what: String, list: Vec<(String, Box<dyn Records>)>, torn: Vec<String>) -> Ledger {
        let mut leaves = Vec::new();
        let mut plans = Vec::new();
        for (name, records) in list {
            let widths = widths(&*records);
            let mut at = 0.0;
            let mut xs = vec![0.0];
            for w in widths.iter().copied().chain([54.0; SPARE.1]) {
                at += w;
                xs.push(at);
            }
            let rows = records.count() + 1;
            plans.push(Plan {
                name,
                named: true,
                rtl: false,
                columns: Lines::Each(xs.into()),
                rows: Lines::Even(rows + SPARE.0, HIGH),
                frozen: (1, 0),
                chart: None,
                used: (rows, widths.len() as u64),
                ..Plan::default()
            });
            leaves.push(Leaf { records, widths });
        }
        Ledger {
            leaves,
            plans,
            what,
            torn,
        }
    }

    /// 第 `first` 行（列名算第零行）起 `count` 行、`cols` 这几列，做成一小块表格。
    fn block(&self, tab: usize, first: u64, count: u64, cols: Range<usize>) -> Option<Grid> {
        let leaf = self.leaves.get(tab)?;
        let mut widths = leaf.widths.clone();
        let wide = widths.len();
        widths.resize(wide + SPARE.1, 54.0);
        let cols = cols.start.min(wide)..cols.end.min(wide);
        let mut rows = Vec::new();
        if first == 0 {
            let heads = leaf.records.heads();
            let cells = cols.clone().filter_map(|c| {
                let h = heads.get(c)?;
                Some((c as u32, 2, h.clone()))
            });
            rows.push(row(0, cells));
        }
        let head = u64::from(first == 0);
        let read = leaf.records.read(
            first + head - 1,
            count.saturating_sub(head) as usize,
            cols.clone(),
            true,
        );
        for (i, r) in read.into_iter().enumerate() {
            let cells = r.into_iter().zip(cols.clone()).map(|(d, c)| {
                let style = match d.kind {
                    Kind::Text => 0,
                    Kind::Number(_) => 1,
                    Kind::Faint => 3,
                };
                let text = match d.kind {
                    Kind::Number(_) => fit(d.text, widths[c]),
                    _ => match d.text.char_indices().nth(BRIEF) {
                        Some((at, _)) => d.text[..at].to_owned(),
                        None => d.text,
                    },
                };
                (c as u32, style, text)
            });
            rows.push(row(i as u32 + head as u32, cells));
        }
        let mut t = Tab {
            rows,
            columns: columns(&widths),
            default_width: 54.0,
            default_height: HIGH,
            lines: true,
            zeros: true,
            jump: (0, first),
            ..Tab::default()
        };
        let styles = styles();
        t.lay_out(&styles, (count as u32, widths.len() as u32), &[]);
        let mut book = Book::of(vec![t]);
        book.styles = styles;
        Some(book.into_one(0..count as u32, 0..widths.len() as u32))
    }

    /// 数据里的一片：列名那一行也算。
    fn each(
        &self,
        tab: usize,
        [r0, c0, r1, c1]: [u64; 4],
        cancel: &CancelToken,
        mut f: impl FnMut(u64, &[Datum]) -> bool,
    ) -> bool {
        const STEP: u64 = 1000;
        let Some(leaf) = self.leaves.get(tab) else {
            return false;
        };
        let cols = c0 as usize..(c1 as usize + 1).min(leaf.widths.len());
        if cols.is_empty() {
            return true;
        }
        if r0 == 0 {
            let heads: Vec<Datum> = leaf.records.heads()[cols.clone()]
                .iter()
                .map(Datum::text)
                .collect();
            if !f(0, &heads) {
                return false;
            }
        }
        let end = r1.min(leaf.records.count());
        let mut at = r0.max(1);
        while at <= end {
            if cancel.is_cancelled() {
                return false;
            }
            let n = STEP.min(end - at + 1);
            for (i, r) in (at..).zip(leaf.records.read(at - 1, n as usize, cols.clone(), false)) {
                if !f(i, &r) {
                    return false;
                }
            }
            at += n;
        }
        true
    }
}

/// 数字靠右写，太长时前几位会被切掉，看着像另一个数：改成从头写，写不下的用省略号。
fn fit(s: String, wide: f64) -> String {
    let most = wide - 4.0;
    let size = f64::from(Style::default().face.size);
    let all: f64 = s.chars().map(rough).sum::<f64>() * size;
    if all <= most {
        return s;
    }
    let mut left = most - size;
    let mut out: String = s
        .chars()
        .take_while(|c| {
            left -= rough(*c) * size;
            left >= 0.0
        })
        .collect();
    out.push('…');
    out
}

/// 每列多宽：看开头的两百行，中间和末尾再各看一些。
fn widths(r: &dyn Records) -> Vec<f64> {
    let heads = r.heads();
    let size = f64::from(Style::default().face.size);
    let wide = |s: &str| s.chars().take(200).map(rough).sum::<f64>() * size;
    let mut out: Vec<f64> = heads
        .iter()
        .map(|h| (wide(h) * 1.08 + 9.0).clamp(36.0, WIDE))
        .collect();
    let len = r.count();
    let mut some = vec![(0, 200)];
    if len > 200 && r.quick() {
        some.extend([(len / 2, 50), (len.saturating_sub(100).max(200), 100)]);
    }
    for (from, n) in some {
        for row in r.read(from, n, 0..heads.len(), true) {
            for (w, d) in out.iter_mut().zip(&row) {
                *w = w.max((wide(&d.text) + 9.0).min(WIDE));
            }
        }
    }
    out
}

impl Pages for Ledger {
    fn count(&self) -> u32 {
        self.leaves.len() as u32
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let p = &self.plans[n as usize];
        let wide = p.columns.at(p.used.1).clamp(320.0, super::grid::WIDEST);
        (wide as f32, (p.used.0.clamp(10, PAGE) as f64 * HIGH) as f32)
    }

    fn draw(&self, n: u32, _: &CancelToken) -> Result<Sheet> {
        let (w, h) = self.size(n);
        let (w, h) = (f64::from(w), f64::from(h));
        let to = self.plans[n as usize].columns.find(w) as usize + 1;
        let sheet = self
            .block(n as usize, 0, PAGE, 0..to)
            .and_then(|g| g.block(0, Rect::new(0.0, 0.0, w, h), None));
        Ok(sheet.unwrap_or_else(|| Sheet::new((w as f32, h as f32))))
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        Vec::new()
    }

    fn describe(&self) -> String {
        self.what.clone()
    }

    fn torn(&self) -> Vec<String> {
        self.torn.clone()
    }

    fn shape(&self) -> crate::Shape {
        crate::Shape::Table
    }

    fn table(self: Arc<Self>) -> Option<Arc<dyn Table>> {
        Some(self)
    }
}

impl Table for Ledger {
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
        let first = (at.1 / HIGH).max(0.0) as u64;
        let count = (h / HIGH).ceil() as u64 + 2;
        let columns = match xs {
            Some(v) => &Lines::Each(v.into()),
            None => &self.plans.get(tab)?.columns,
        };
        let cols = columns.find(at.0) as usize..columns.find(at.0 + w) as usize + 1;
        let grid = self.block(tab, first, count, cols)?;
        let y = at.1 - first as f64 * HIGH;
        paint(
            grid.block(0, Rect::new(at.0, y, at.0 + w, y + h), xs)?,
            k,
            size,
            cancel,
        )
    }

    fn spot(&self, tab: usize, row: u64, column: u64) -> Spot {
        let mut text = String::new();
        let one = [row, column, row, column];
        self.each(tab, one, &CancelToken::default(), |_, r| {
            text = r.first().map_or("", Datum::say).to_owned();
            true
        });
        Spot {
            name: name(row, column),
            text,
            area: one,
            ..Spot::default()
        }
    }

    fn tally(&self, tab: usize, area: [u64; 4], cancel: &CancelToken) -> Tally {
        let mut out = Tally::default();
        self.each(tab, area, cancel, |_, r| {
            for d in r.iter().filter(|d| !d.say().is_empty()) {
                out.add(match d.kind {
                    Kind::Number(v) => Some(v),
                    _ => None,
                });
            }
            true
        });
        out
    }

    fn text(&self, tab: usize, area: [u64; 4], cancel: &CancelToken) -> Option<String> {
        let p = self.plans.get(tab)?;
        let mut out = Rows::new(area[0] != area[2] || area[1] != area[3]);
        let last = area[3].min(p.used.1.saturating_sub(1).max(area[1]));
        let wide = shown(&p.columns, area[1], last).count();
        let area = [area[0], area[1], area[2].min(p.used.0), last];
        let done = self.each(tab, area, cancel, |_, r| {
            out.row((0..wide).map(|i| r.get(i).map_or("", Datum::say)));
            !out.full()
        });
        if done { out.done() } else { None }
    }

    fn find(
        &self,
        tab: usize,
        rows: Range<u64>,
        what: &Needle,
        cancel: &CancelToken,
    ) -> Option<Hits> {
        if rows.is_empty() {
            return Some((Vec::new(), false));
        }
        let (mut hits, mut letters) = (Vec::new(), false);
        let area = [rows.start, 0, rows.end - 1, u64::from(u16::MAX)];
        let done = self.each(tab, area, cancel, |at, r| {
            for (c, d) in r.iter().enumerate() {
                let s = d.say();
                letters |= !s.is_empty();
                if matches(what, s) {
                    hits.push((at, c as u64));
                }
            }
            true
        });
        done.then_some((hits, letters))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一张只有数字的表。
    struct Count(Vec<String>);

    impl Records for Count {
        fn heads(&self) -> &[String] {
            &self.0
        }
        fn count(&self) -> u64 {
            1_000_000
        }
        fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
            (from..self.count().min(from + n as u64))
                .map(|r| {
                    let all = [
                        Datum::int(r as i64),
                        Datum::null(),
                        Datum::text(format!("第 {r} 行")),
                    ];
                    all[cols.clone()].to_vec()
                })
                .collect()
        }
    }

    fn ledger() -> Ledger {
        let heads = ["编号", "空", "名字"].map(str::to_owned).to_vec();
        Ledger::new(
            String::new(),
            vec![("表".into(), Box::new(Count(heads)))],
            Vec::new(),
        )
    }

    #[test]
    fn reads_like_a_sheet() {
        let l = ledger();
        let p = &l.tabs()[0];
        assert_eq!((p.used, p.frozen), ((1_000_001, 3), (1, 0)));
        assert_eq!(p.extent(), "1000000 行 × 3 列");
        let c = CancelToken::default();
        // 第一行是列名，空值复制出来是空的。
        let text = l.text(0, [0, 0, 2, 9], &c).unwrap();
        assert_eq!(text, "编号\t空\t名字\n0\t\t第 0 行\n1\t\t第 1 行\n");
        assert_eq!(l.spot(0, 1_000_000, 2).text, "第 999999 行");
        assert_eq!(l.spot(0, 5, 1).text, "");
        let t = l.tally(0, [1, 0, 4, 2], &c);
        assert_eq!((t.filled, t.numbers, t.sum), (8, 4, 6.0));
    }

    #[test]
    fn numbers_never_lose_their_first_digits() {
        // 末尾的数比开头的长，列宽要够。
        let w = widths(&Count(vec!["编号".into(), "空".into(), "名字".into()]));
        assert_eq!(fit("999999".into(), w[0]), "999999");
        assert_eq!(fit("12".into(), 36.0), "12");
        let cut = fit("1234567890123".into(), 36.0);
        assert!(cut.starts_with("12") && cut.ends_with('…'), "{cut}");
    }

    #[test]
    fn says_what_a_blob_is() {
        assert_eq!(
            Datum::bytes(b"\x89PNG\r\n", 12_345).text,
            "[PNG 图片，12.1 KB]"
        );
        assert_eq!(Datum::bytes(&[0, 1], 2).text, "[二进制数据，2 B]");
    }
}
