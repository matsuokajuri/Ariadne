//! CSV 和 TSV：和电子表格画成一个样子。内容照文件里写的显示，不把 `007` 变成 `7`。

use std::ops::Range;
use std::sync::Arc;

use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, Format, Result, Session};
use specular_drawpage::kurbo::Rect;
use specular_textdoc::TableFile;

use super::grid::{
    Across, Book, Cell, Column, Down, Edge, Face, Fill, Grid, Phrase, Row, Style, Tab, Value, cuts,
};
use super::table::{Hits, Lines, Plan, Rows, Spot, Table, Tally, matches, name, paint, shown};
use crate::coding;
use crate::page::{Pages, Sheet, session};
use crate::pixels::Rgba;
use crate::plain::{refused, second};
use crate::words::Needle;

/// 格子不超过这么多的，整个读进来，长文字可以换行；再大的按页读。
const SMALL: u64 = 300_000;
/// 大文件每页几行。
const PER_PAGE: u64 = 50;
pub(super) const HIGH: f64 = 15.0;
/// 最多认多少列。
const MOST: usize = 1_000_000;
const ALL: Range<usize> = 0..MOST;
/// 一列最宽，点。
pub(super) const WIDE: f64 = 240.0;

pub fn open(source: Arc<Source>, format: Format) -> Result<Arc<dyn Session>> {
    let tab = (format == Format::Tsv).then_some(b'\t');
    let bytes = || crate::plain::bytes(&source);
    let picked = coding::picked(&source);
    let read = |d| match picked {
        Some(c) => TableFile::open_as(bytes(), c, d, &|| false).map_err(refused),
        None => TableFile::open_with(bytes(), d, second, &|| false).map_err(refused),
    };
    let mut file = read(tab)?;
    coding::note(&source, &source, file.charset.name());
    // Excel 认的第一行：`sep=;`，写明用什么分隔。
    let first = file.rows(0, 1).pop().unwrap_or_default();
    let sep = first
        .first()
        .and_then(|f| f.strip_prefix("sep="))
        .and_then(|r| {
            r.bytes()
                .next()
                .or_else(|| (first.len() > 1).then_some(file.table.delimiter))
        });
    let mut skip = 0;
    if let Some(d) = sep.filter(|_| first.len() <= 2) {
        file = read(Some(d))?;
        skip = 1;
    }
    if file.table.is_empty() {
        return Err(crate::told(t!("表格为空")));
    }
    let name = source
        .path()
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let what = tf!(
        "{encoding}，{rows} 行 × {columns} 列，分隔符 {mark}",
        encoding = file.charset.name(),
        rows = file.table.len() - skip,
        columns = file.table.columns,
        mark = file.delimiter_symbol()
    );
    let small = file
        .table
        .len()
        .saturating_mul(file.table.columns.max(1) as u64)
        <= SMALL;
    let pages: Arc<dyn Pages> = if small {
        Arc::new(whole(&file, skip, name, what))
    } else {
        Arc::new(Long::new(file, skip, name, what))
    };
    session(pages, source, format)
}

fn styles() -> Vec<Style> {
    let base = Style {
        wrap: true,
        down: Down::Middle,
        ..Style::default()
    };
    let mut head = base.clone();
    head.face = Arc::new(Face {
        bold: true,
        ..Face::default()
    });
    head.fill = Some(Fill::Solid([234, 238, 245, 255]));
    head.edges = [None, None, None, Some(Edge::thin([170, 178, 190, 255]))];
    vec![
        base.clone(),
        Style {
            across: Across::Right,
            ..base
        },
        head,
    ]
}

fn numeric(s: &str) -> bool {
    let t = s
        .trim()
        .trim_start_matches(['+', '-', '$', '¥', '￥', '€', '£'])
        .trim_end_matches('%');
    t.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && t.replace(',', "").parse::<f64>().is_ok()
}

/// 一行。`one` 是只画一行高的：里面的换行写成记号；`keep` 是要画的几列。
fn row(n: u32, fields: &[String], header: bool, one: bool, keep: Range<usize>) -> Row {
    let from = keep.start.min(fields.len());
    let cells = fields[from..keep.end.clamp(from, fields.len())]
        .iter()
        .enumerate()
        .take(MOST)
        .map(|(c, f)| {
            let c = c + from;
            let f = f.trim_end_matches(['\r', '\n']);
            let value = if f.is_empty() {
                Value::Blank
            } else if one && f.contains(['\n', '\r']) {
                let f = f.replace("\r\n", "\n").replace(['\r', '\n'], " ↵ ");
                Value::Text(Arc::new(Phrase::plain(&f)))
            } else {
                Value::Text(Arc::new(Phrase::plain(f)))
            };
            Cell {
                col: c as u32,
                style: if header { 2 } else { u32::from(numeric(f)) },
                value,
            }
        })
        .collect();
    Row {
        n,
        cells,
        ..Row::default()
    }
}

/// 一个字大概多宽，按字号算。
pub fn rough(c: char) -> f64 {
    match c {
        'A'..='Z' | '@' | '%' | '&' | 'm' | 'w' => 0.68,
        '0'..='9' => 0.55,
        ' ' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | 'i' | 'j' | 'l' | 'f' | 't' | 'r'
        | '(' | ')' | '-' => 0.36,
        c if c.is_ascii() => 0.54,
        _ => 1.0,
    }
}

/// 每列多宽，按抽出来的行估计。
fn widths(rows: &[Vec<String>], header: bool, count: usize) -> Vec<f64> {
    let mut out = vec![36.0f64; count.min(MOST)];
    let size = f64::from(Style::default().face.size);
    for (i, r) in rows.iter().enumerate() {
        let k = if header && i == 0 { 1.08 } else { 1.0 };
        for (w, f) in out.iter_mut().zip(r) {
            let long = f
                .lines()
                .map(|l| l.chars().take(300).map(rough).sum::<f64>())
                .fold(0.0, f64::max);
            *w = w.max((long * size * k + 9.0).min(WIDE));
        }
    }
    out
}

pub(super) fn columns(widths: &[f64]) -> Vec<Column> {
    widths
        .iter()
        .enumerate()
        .map(|(i, w)| Column {
            first: i as u32,
            last: i as u32,
            width: Some(*w),
            hidden: false,
            style: None,
        })
        .collect()
}

fn whole(file: &TableFile, skip: u64, name: String, what: String) -> Grid {
    let rows = file.rows(skip, file.table.len() as usize);
    let header = file.table.header || skip > 0;
    let widths = widths(&rows[..rows.len().min(5000)], header, file.table.columns);
    let mut tab = Tab {
        name,
        rows: rows
            .iter()
            .enumerate()
            .map(|(i, r)| row(i as u32, r, header && i == 0, false, ALL))
            .collect(),
        columns: columns(&widths),
        default_width: 54.0,
        default_height: HIGH,
        frozen: (u32::from(header), 0),
        lines: true,
        zeros: true,
        ..Tab::default()
    };
    let styles = styles();
    tab.lay_out(&styles, (0, 0), &[]);
    let mut book = Book::of(vec![tab]);
    book.styles = styles;
    book.about = what;
    book.into_pages()
}

/// 这几列，和两边长文字够得着的几列。
fn near(r: &Range<usize>) -> Range<usize> {
    r.start.saturating_sub(64)..r.end + 64
}

/// 很大的表格：翻到哪页读哪页。
struct Long {
    file: TableFile,
    header: Option<Row>,
    /// 数据从第几行起。
    from: u64,
    skip: u64,
    widths: Vec<f64>,
    cols: Vec<Range<u32>>,
    size: (f32, f32),
    name: String,
    what: String,
    plan: Vec<Plan>,
}

impl Long {
    fn new(file: TableFile, skip: u64, name: String, what: String) -> Long {
        let header = file.table.header || skip > 0;
        let mut sample = file.rows(skip, 1000);
        // 前面的行未必有代表性，后面也抽几段看看。
        for i in 1..8 {
            sample.extend(file.rows(file.table.len() / 8 * i, 100));
        }
        let widths = widths(&sample, header, file.table.columns);
        let mut at = 0.0;
        let xs: Vec<f64> = std::iter::once(0.0)
            .chain(widths.iter().map(|w| {
                at += w;
                at
            }))
            .collect();
        let cols = cuts(&xs, super::grid::WIDEST, 0.0, Vec::new());
        let header = header.then(|| row(0, &sample[0], true, true, ALL));
        let mut wide = xs.clone();
        for _ in 0..SPARE.1 {
            wide.push(wide.last().copied().unwrap_or_default() + 54.0);
        }
        let count = file.table.len() - skip;
        let plan = Plan {
            name: name.clone(),
            named: false,
            rtl: false,
            columns: Lines::Each(wide.into()),
            rows: Lines::Even(count + SPARE.0, HIGH),
            frozen: (u64::from(header.is_some()), 0),
            chart: None,
            used: (count, widths.len() as u64),
            ..Plan::default()
        };
        let mut l = Long {
            plan: vec![plan],
            from: skip + u64::from(header.is_some()),
            skip,
            file,
            header,
            widths,
            cols,
            size: (1.0, 1.0),
            name,
            what,
        };
        let mut size = (0.0f32, 0.0f32);
        // 每段都一样高，最宽的那段定纸有多宽。
        let wide = |r: &Range<u32>| {
            l.widths[r.start as usize..r.end as usize]
                .iter()
                .sum::<f64>()
        };
        let widest =
            (0..l.cols.len()).max_by(|a, b| wide(&l.cols[*a]).total_cmp(&wide(&l.cols[*b])));
        if let Some(i) = widest {
            size = l.leaf(i as u32).size(0);
        }
        l.size = size;
        l
    }

    fn leaf(&self, n: u32) -> Grid {
        let wide = self.cols.len() as u32;
        let first = self.from + u64::from(n / wide) * PER_PAGE;
        let rows = self.file.rows(first, PER_PAGE as usize);
        let head = u32::from(self.header.is_some());
        let own = &self.cols[(n % wide) as usize];
        let keep = near(&(own.start as usize..own.end as usize));
        let mut tab = Tab {
            name: self.name.clone(),
            rows: self
                .header
                .iter()
                .map(|h| Row {
                    n: h.n,
                    cells: (h.cells.iter())
                        .filter(|c| keep.contains(&(c.col as usize)))
                        .cloned()
                        .collect(),
                    ..Row::default()
                })
                .chain(
                    rows.iter()
                        .enumerate()
                        .map(|(i, r)| row(i as u32 + head, r, false, true, keep.clone())),
                )
                .collect(),
            columns: columns(&self.widths),
            default_width: 54.0,
            default_height: HIGH,
            frozen: (head, 0),
            lines: true,
            zeros: true,
            jump: (head, first - self.skip - u64::from(head)),
            ..Tab::default()
        };
        for r in &mut tab.rows {
            r.height = Some(HIGH as f32);
        }
        let styles: Vec<Style> = styles()
            .into_iter()
            .map(|s| Style { wrap: false, ..s })
            .collect();
        tab.lay_out(&styles, (PER_PAGE as u32 + head, 0), &[]);
        // 行号的位置按最大的留，每页一样宽。
        tab.gutter = f64::from(self.file.table.len().max(10).ilog10() + 1) * 5.0 + 9.0;
        let mut book = Book::of(vec![tab]);
        book.styles = styles;
        book.into_one(
            0..PER_PAGE as u32 + head,
            self.cols[(n % wide) as usize].clone(),
        )
    }
}

impl Pages for Long {
    fn count(&self) -> u32 {
        let rows = (self.file.table.len() - self.from)
            .div_ceil(PER_PAGE)
            .max(1);
        u32::try_from(rows.saturating_mul(self.cols.len() as u64)).unwrap_or(u32::MAX)
    }

    fn size(&self, _: u32) -> (f32, f32) {
        self.size
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let mut s = self.leaf(n).draw(0, cancel)?;
        s.size = self.size;
        Ok(s)
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        Vec::new()
    }

    fn describe(&self) -> String {
        self.what.clone()
    }

    fn shape(&self) -> crate::Shape {
        crate::Shape::Table
    }

    fn table(self: Arc<Self>) -> Option<Arc<dyn Table>> {
        Some(self)
    }
}

/// 大表格补几行几列空的。
const SPARE: (u64, usize) = (50, 12);

impl Table for Long {
    fn tabs(&self) -> &[Plan] {
        &self.plan
    }

    fn piece(
        &self,
        _: usize,
        at: (f64, f64),
        k: f64,
        size: (u32, u32),
        new: Option<&[f64]>,
        cancel: &CancelToken,
    ) -> Option<Rgba> {
        let (w, h) = (f64::from(size.0) / k, f64::from(size.1) / k);
        let first = (at.1 / HIGH).max(0.0) as u64;
        let count = (h / HIGH).ceil() as u64 + 2;
        let read = self.file.rows(self.skip + first, count as usize);
        let head = first == 0 && self.header.is_some();
        let mut widths = self.widths.clone();
        widths.resize(widths.len() + SPARE.1, 54.0);
        let Lines::Each(xs) = &self.plan[0].columns else {
            return None;
        };
        let xs = new.unwrap_or(xs);
        let keep = near(
            &(xs.partition_point(|x| *x <= at.0).saturating_sub(1)
                ..xs.partition_point(|x| *x < at.0 + w)),
        );
        let mut tab = Tab {
            rows: read
                .iter()
                .enumerate()
                .map(|(i, r)| row(i as u32, r, head && i == 0, true, keep.clone()))
                .collect(),
            columns: columns(&widths),
            default_width: 54.0,
            default_height: HIGH,
            lines: true,
            zeros: true,
            ..Tab::default()
        };
        for r in &mut tab.rows {
            r.height = Some(HIGH as f32);
        }
        let styles: Vec<Style> = styles()
            .into_iter()
            .map(|s| Style { wrap: false, ..s })
            .collect();
        tab.lay_out(&styles, (count as u32, widths.len() as u32), &[]);
        let mut book = Book::of(vec![tab]);
        book.styles = styles;
        let grid = book.into_one(0..count as u32, 0..widths.len() as u32);
        let y = at.1 - first as f64 * HIGH;
        paint(
            grid.block(0, Rect::new(at.0, y, at.0 + w, y + h), new)?,
            k,
            size,
            cancel,
        )
    }

    fn spot(&self, _: usize, row: u64, column: u64) -> Spot {
        let read = self.file.rows(self.skip + row, 1);
        let text = read.first().and_then(|r| r.get(column as usize));
        Spot {
            name: name(row, column),
            text: text.cloned().unwrap_or_default(),
            area: [row, column, row, column],
            ..Spot::default()
        }
    }

    fn tally(&self, _: usize, [r0, c0, r1, c1]: [u64; 4], cancel: &CancelToken) -> Tally {
        const STEP: u64 = 5000;
        let mut out = Tally::default();
        let end = (r1 + 1).min(self.file.table.len().saturating_sub(self.skip));
        let mut at = r0;
        while at < end && !cancel.is_cancelled() {
            let n = STEP.min(end - at);
            for r in self.file.rows(self.skip + at, n as usize) {
                for f in r.iter().take(c1 as usize + 1).skip(c0 as usize) {
                    if !f.is_empty() {
                        out.add(amount(f));
                    }
                }
            }
            at += n;
        }
        out
    }

    fn text(&self, tab: usize, [r0, c0, r1, c1]: [u64; 4], cancel: &CancelToken) -> Option<String> {
        const STEP: u64 = 2000;
        let p = self.plan.get(tab)?;
        let mut out = Rows::new(r0 != r1 || c0 != c1);
        let end = (r1 + 1).min(p.used.0.max(r0 + 1));
        let c1 = c1.min(p.used.1.saturating_sub(1).max(c0));
        let columns: Vec<usize> = shown(&p.columns, c0, c1).map(|c| c as usize).collect();
        let mut at = r0;
        while at < end {
            if cancel.is_cancelled() || out.full() {
                return None;
            }
            let n = STEP.min(end - at);
            let mut read = self.file.rows(self.skip + at, n as usize);
            read.resize_with(n as usize, Vec::new);
            for r in &read {
                out.row(columns.iter().map(|c| r.get(*c).map_or("", String::as_str)));
            }
            at += n;
        }
        out.done()
    }

    fn find(
        &self,
        _: usize,
        rows: Range<u64>,
        what: &Needle,
        cancel: &CancelToken,
    ) -> Option<Hits> {
        const STEP: u64 = 500;
        let (mut hits, mut letters) = (Vec::new(), false);
        let mut at = rows.start;
        while at < rows.end {
            if cancel.is_cancelled() {
                return None;
            }
            let n = STEP.min(rows.end - at);
            // 整行先看一眼，有可能的才拆成格子。
            let raw = self.file.raw_rows(self.skip + at, n as usize);
            letters |= raw.iter().any(|r| !r.trim().is_empty());
            let maybe = |r: &String| {
                let r = r.replace("\"\"", "\"");
                what.within(&r) || what.within(&r.replace(',', ""))
            };
            if raw.iter().any(maybe) {
                for (i, r) in self
                    .file
                    .rows(self.skip + at, n as usize)
                    .iter()
                    .enumerate()
                {
                    let on = r.iter().enumerate().filter(|(_, f)| matches(what, f));
                    hits.extend(on.map(|(c, _)| (at + i as u64, c as u64)));
                }
            }
            at += n;
        }
        Some((hits, letters))
    }
}

/// 写成 `1,234.5`、`¥12`、`8%` 的数。
fn amount(s: &str) -> Option<f64> {
    if !numeric(s) {
        return None;
    }
    let bare: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | 'e' | 'E'))
        .collect();
    let v: f64 = bare.parse().ok()?;
    Some(if s.trim_end().ends_with('%') {
        v / 100.0
    } else {
        v
    })
}
