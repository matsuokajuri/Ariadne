//! WordPerfect 的文档是一条字符流：字中间夹着“从这儿起加粗”“从这儿起左边距多少”这样的码，
//! 没有段落、节这些层次。这里记着眼下的各种设置，一段结束就写出一段，页面的设置变了就
//! 另起一节。
//!
//! 长度都是磅；位置从纸的左边量。

use std::fmt::Write;

use crate::office::prose::{
    Book, Cell, Edge, Edges, Layout, Line, Look, Rgb, Row, Runs, Sheet, Spot, Tab, field, run,
    table,
};

/// 开着的样子，一位一种；编号是 5 版和 6 版的。
pub mod on {
    pub const SUPER: u32 = 1 << 5;
    pub const SUB: u32 = 1 << 6;
    pub const OUTLINE: u32 = 1 << 7;
    pub const ITALIC: u32 = 1 << 8;
    pub const SHADOW: u32 = 1 << 9;
    pub const REDLINE: u32 = 1 << 10;
    pub const DOUBLE: u32 = 1 << 11;
    pub const BOLD: u32 = 1 << 12;
    pub const STRIKE: u32 = 1 << 13;
    pub const UNDER: u32 = 1 << 14;
    pub const SMALL: u32 = 1 << 15;
}

/// 特大、很大、大、小、极小，各是原来的几倍。
const SCALES: [f64; 5] = [2.0, 1.5, 1.2, 0.8, 0.6];

/// 首页、本页不显示的。
pub mod hide {
    pub const NUMBER: u8 = 1;
    /// 页码改到页脚正中。
    pub const CENTER: u8 = 2;
    pub const HEAD: [u8; 2] = [4, 8];
    pub const FOOT: [u8; 2] = [16, 32];
}

pub const ODD: u8 = 1;
pub const EVEN: u8 = 2;

/// 页眉页脚各有 A、B 两条，写着在哪些页上；页码另外写。
#[derive(Clone, Default, PartialEq)]
pub struct Bands {
    pub slots: [[(u8, String); 2]; 2],
    /// 页码的位置，1–10，0 是没有。
    pub number: u8,
}

/// 段落的各种设置；一段里写下第一个字的时候，按当时的算。
#[derive(Clone)]
struct Set {
    align: &'static str,
    /// 几倍行距。
    spacing: f64,
    after: f64,
    /// 左右页边距，从纸的两边量。
    margin: [f64; 2],
    /// 段落的左右边距另外加多少。
    adjust: [f64; 2],
    first: f64,
    /// 设好的制表位；`true` 是从左边距量。
    tabs: (Vec<Tab>, bool),
}

/// 一段里的东西。
#[derive(Default)]
struct Here {
    set: Option<Set>,
    /// 缩进码把左右边距推到哪儿。
    left: Option<f64>,
    right: f64,
    /// 第一行另外从哪儿起。
    first: Option<f64>,
    tabs: Vec<Tab>,
    /// 有的制表符不知道跳到哪儿，还得用设好的制表位。
    loose: bool,
    align: Option<&'static str>,
    /// 已经有字了。
    any: bool,
}

/// 正在写的表格。
#[derive(Default)]
struct Grid {
    widths: Vec<f64>,
    align: &'static str,
    indent: f64,
    pad: [f64; 2],
    /// 每列默认的对齐和样子。
    columns: Vec<(u8, u32)>,
    rows: Vec<Row>,
    cell: Option<Cell>,
    look: u32,
    just: Option<&'static str>,
    /// 每一列上还有几行被上面的格子占着，那一格有几列宽、画着什么线。
    over: Vec<(usize, usize, Edges)>,
    /// 表格外面写到哪儿了。
    outer: String,
    saved: u32,
}

/// 一列：多宽、默认怎么对齐、什么样子。
pub struct Column {
    pub width: f64,
    pub align: u8,
    pub on: u32,
}

/// 一格写着的东西。
pub struct Slot {
    pub cols: usize,
    pub rows: usize,
    /// 接着上面的一格。
    pub bound: bool,
    /// 哪几边没有线：左 1，右 2，上 4，下 8。
    pub open: u8,
    pub line: Rgb,
    pub back: Option<Rgb>,
    pub stand: u8,
    pub align: Option<u8>,
    pub on: Option<u32>,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            cols: 1,
            rows: 1,
            bound: false,
            open: 0,
            line: [0; 3],
            back: None,
            stand: 0,
            align: None,
            on: None,
        }
    }
}

/// 对齐的编号：左、两端、居中、右、每行都两端。
pub fn aligned(n: u8) -> &'static str {
    match n {
        1 | 4 => "both",
        2 => "center",
        3 => "right",
        _ => "left",
    }
}

pub struct Flow {
    pub book: Book,
    pub on: u32,
    pub font: String,
    pub size: f64,
    pub color: Option<Rgb>,
    pub back: Option<Rgb>,
    set: Set,
    here: Here,
    runs: Runs,
    out: String,
    /// 最后一段的属性写到哪儿：分节的记号要插进去。
    tail: Option<usize>,
    grid: Option<Grid>,
    sheet: Sheet,
    /// 纸和上下边距改成什么样，下一页起。
    next: Option<Sheet>,
    /// 这一节已经有内容。
    dirty: bool,
    /// 下一段从新的一页开始。
    fresh: bool,
    bands: Bands,
    /// 改过的页眉页脚，下一页起。
    late: Option<Bands>,
    hidden: u8,
    deep: usize,
    /// 正在写注文。
    noting: bool,
    /// 撤销掉的内容，不显示。
    pub mute: bool,
}

impl Flow {
    pub fn new() -> Flow {
        Flow {
            book: Book {
                base: Look {
                    size: 12.0,
                    font: "Times New Roman".to_owned(),
                    ..Look::default()
                },
                default_tab: 36.0,
                ..Book::default()
            },
            on: 0,
            font: "Times New Roman".to_owned(),
            size: 12.0,
            color: None,
            back: None,
            set: Set {
                align: "left",
                spacing: 1.0,
                after: 0.0,
                margin: [72.0; 2],
                adjust: [0.0; 2],
                first: 0.0,
                tabs: (Vec::new(), true),
            },
            here: Here::default(),
            runs: Runs::default(),
            out: String::new(),
            tail: None,
            grid: None,
            sheet: Sheet::default(),
            next: None,
            dirty: false,
            fresh: false,
            bands: Bands::default(),
            late: None,
            hidden: 0,
            deep: 0,
            noting: false,
            mute: false,
        }
    }

    /// 眼下的字是什么样子。
    fn look(&self) -> Look {
        let mut bits = self.on;
        if let Some(g) = &self.grid {
            bits |= g.look;
        }
        let has = |b: u32| bits & b != 0;
        let scale = (0..5)
            .find(|i| has(1 << i))
            .map_or(1.0, |i| SCALES[i as usize]);
        Look {
            bold: has(on::BOLD),
            italic: has(on::ITALIC),
            under: if has(on::DOUBLE) {
                2
            } else {
                u8::from(has(on::UNDER))
            },
            strike: has(on::STRIKE),
            small: has(on::SMALL),
            outline: has(on::OUTLINE),
            shadow: has(on::SHADOW),
            rise: if has(on::SUPER) {
                1
            } else if has(on::SUB) {
                -1
            } else {
                0
            },
            size: (self.size * scale).clamp(1.0, 1000.0),
            font: self.font.clone(),
            color: if has(on::REDLINE) {
                Some([0xC0, 0, 0])
            } else {
                self.color
            },
            back: self.back,
            ..Look::default()
        }
    }

    pub fn in_note(&self) -> bool {
        self.noting
    }

    // ---- 设置 ----

    pub fn turn(&mut self, bit: u32, on: bool) {
        if self.mute {
            return;
        }
        if on {
            self.on |= bit;
        } else {
            self.on &= !bit;
        }
    }

    /// 荧光笔。
    pub fn high(&mut self, c: Option<Rgb>) {
        if !self.mute {
            self.back = c;
        }
    }

    pub fn justify(&mut self, how: &'static str) {
        if !self.mute {
            self.set.align = how;
        }
    }

    /// 几倍行距。
    pub fn lines(&mut self, times: f64) {
        if !self.mute && (0.05..=100.0).contains(&times) {
            self.set.spacing = times;
        }
    }

    /// 段后空几倍的一行，再加几磅。
    pub fn gap(&mut self, times: f64, more: f64) {
        if !self.mute && (0.0..100.0).contains(&times) && (0.0..2000.0).contains(&more) {
            self.set.after = (times - 1.0).max(0.0) * self.size * 1.2 + more;
        }
    }

    pub fn adjust(&mut self, side: usize, by: f64) {
        if !self.mute && by.abs() < 2000.0 {
            self.set.adjust[side] = by;
        }
    }

    pub fn first(&mut self, by: f64) {
        if !self.mute && by.abs() < 2000.0 {
            self.set.first = by;
        }
    }

    pub fn tab_stops(&mut self, list: Vec<Tab>, relative: bool) {
        if !self.mute {
            self.set.tabs = (list, relative);
        }
    }

    /// 这一段从这儿开始写字。
    fn begin(&mut self) {
        self.here.any = true;
        if self.here.set.is_none() {
            self.here.set = Some(self.set.clone());
        }
    }

    fn now(&self) -> &Set {
        self.here.set.as_ref().unwrap_or(&self.set)
    }

    // ---- 字 ----

    pub fn text(&mut self, s: &str) {
        if self.mute || s.is_empty() {
            return;
        }
        let look = self.look();
        self.runs.text(&look, s);
        self.begin();
    }

    pub fn letter(&mut self, c: char) {
        self.text(c.encode_utf8(&mut [0; 4]));
    }

    /// 页码、总页数。
    pub fn number(&mut self, what: &str) {
        if self.mute {
            return;
        }
        let look = self.look();
        self.runs.raw(&field(&look, what, "1"));
        self.begin();
    }

    /// 注文开头的编号。
    pub fn mark(&mut self, end: bool) {
        let look = self.look();
        let tag = if end {
            "<endnoteRef/>"
        } else {
            "<footnoteRef/>"
        };
        self.runs.raw(&run(&look, tag));
        self.begin();
    }

    // ---- 位置 ----

    /// 页面上的位置换成从版心（或者栏）左边量。
    fn inside(&self, at: f64) -> f64 {
        let mut x = at - self.sheet.margins[1];
        if self.grid.is_some() {
            return x;
        }
        for (w, gap) in &self.sheet.columns {
            if x < w + gap {
                break;
            }
            x -= w + gap;
        }
        x
    }

    /// 段落左边从哪儿起。
    fn left(&self) -> f64 {
        let set = self.now();
        if self.grid.is_some() || self.deep > 0 {
            return set.adjust[0];
        }
        set.margin[0] - self.sheet.margins[1] + set.adjust[0]
    }

    /// 制表符：`at` 是跳到页面的哪儿，不知道就用设好的制表位。
    pub fn tab(&mut self, kind: &'static str, at: Option<f64>) {
        if self.mute {
            return;
        }
        // 格子里的位置说不准从哪儿量。
        if let Some(at) = at.filter(|_| self.grid.is_none()) {
            let x = self.inside(at);
            let lead = self
                .stops()
                .iter()
                .find(|t| (t.at - x).abs() < 2.0)
                .map_or("none", |t| t.lead);
            if x > 0.0 && self.here.tabs.iter().all(|t| (t.at - x).abs() > 0.5) {
                self.here.tabs.push(Tab { at: x, kind, lead });
            }
        } else {
            self.here.loose = true;
        }
        self.text("\t");
        if kind == "bar" {
            self.text("|");
        }
    }

    /// 设好的制表位，从版心左边量。
    fn stops(&self) -> Vec<Tab> {
        let (list, relative) = &self.now().tabs;
        let shift = if *relative {
            self.left()
        } else if self.grid.is_some() || self.deep > 0 {
            0.0
        } else {
            -self.sheet.margins[1]
        };
        list.iter()
            .map(|t| Tab {
                at: t.at + shift,
                ..t.clone()
            })
            .filter(|t| t.at > 0.0)
            .collect()
    }

    /// 居中：在两边的边距中间。
    pub fn center(&mut self) {
        self.side("center");
    }

    /// 靠右边距。
    pub fn flush(&mut self) {
        self.side("right");
    }

    fn side(&mut self, how: &'static str) {
        if self.mute {
            return;
        }
        if !self.here.any && self.here.align.is_none() {
            self.here.align = Some(how);
            return;
        }
        // 一行里又有居中又有靠右的：全部换成制表位。
        let wide = self.wide();
        let mid = wide / 2.0;
        if let Some(old) = self.here.align.take() {
            let at = if old == "center" { mid } else { wide };
            self.here.tabs.push(Tab {
                at,
                kind: old,
                lead: "none",
            });
            let before = self.runs.take();
            let look = self.look();
            self.runs.text(&look, "\t");
            self.runs.raw(&before);
        }
        let at = if how == "center" { mid } else { wide };
        if self.here.tabs.iter().all(|t| (t.at - at).abs() > 0.5) {
            self.here.tabs.push(Tab {
                at,
                kind: how,
                lead: "none",
            });
        }
        self.text("\t");
    }

    /// 能写字的宽度。
    fn wide(&self) -> f64 {
        if let Some(g) = &self.grid {
            let at = g
                .rows
                .last()
                .map_or(0, |r| r.cells.iter().map(|c| c.cols.max(1)).sum::<usize>());
            return g.widths.get(at).copied().unwrap_or(72.0) - g.pad[0] - g.pad[1];
        }
        self.sheet
            .columns
            .first()
            .map_or(self.sheet.room(), |c| c.0)
            .max(18.0)
    }

    /// 缩进：这一段余下的都从 `at` 起；`both` 是右边也让出同样多。
    pub fn indent(&mut self, at: Option<f64>, both: bool) {
        if self.mute {
            return;
        }
        let now = self.here.left.unwrap_or(self.left());
        let to = match at.filter(|_| self.grid.is_none()) {
            Some(v) => self.inside(v),
            None => self
                .stops()
                .iter()
                .map(|t| t.at)
                .find(|t| *t > now + 0.5)
                .unwrap_or(((now / 36.0).floor() + 1.0) * 36.0),
        };
        if to <= now - 0.5 || to > 2000.0 {
            return;
        }
        if both {
            self.here.right += to - now;
        }
        if self.here.any {
            // 前面已经有字：第一行还在原来的地方，字后面跳到新的左边。
            if self.here.first.is_none() {
                self.here.first = Some(now + self.now().first);
            }
            self.here.left = Some(to);
            self.text("\t");
        } else {
            self.here.left = Some(to);
        }
    }

    /// 往左退一格。
    pub fn back(&mut self, at: Option<f64>) {
        if self.mute || self.here.any {
            return;
        }
        let now = self.here.left.unwrap_or(self.left());
        self.here.first = Some(match at.filter(|_| self.grid.is_none()) {
            Some(v) => self.inside(v),
            None => now - 36.0,
        });
    }

    // ---- 段落 ----

    fn layout(&mut self) -> Layout {
        let stops = self.stops();
        let left = self.here.left.unwrap_or(self.left());
        let mut here = std::mem::take(&mut self.here);
        let set = here.set.take().unwrap_or_else(|| self.set.clone());
        let first = match here.first {
            Some(v) => v - left,
            None if here.left.is_some() => 0.0,
            None => set.first,
        };
        let right = if self.grid.is_some() || self.deep > 0 {
            set.adjust[1]
        } else {
            set.margin[1] - self.sheet.margins[3] + set.adjust[1]
        };
        let mut tabs = here.tabs;
        if tabs.is_empty() || here.loose {
            for t in stops {
                if tabs.iter().all(|o| (o.at - t.at).abs() > 0.5) {
                    tabs.push(t);
                }
            }
        }
        tabs.sort_by(|a, b| a.at.total_cmp(&b.at));
        let cell = self.grid.as_ref().and_then(|g| g.just);
        Layout {
            align: here.align.or(cell).unwrap_or(set.align),
            left,
            right: right + here.right,
            first,
            after: set.after,
            line: if set.spacing == 1.0 {
                Line::Plain
            } else {
                Line::Times(set.spacing.clamp(0.1, 20.0))
            },
            tabs,
            ..Layout::default()
        }
    }

    /// 一段结束。
    pub fn end(&mut self) {
        if self.mute {
            return;
        }
        let mut layout = self.layout();
        layout.fresh = std::mem::take(&mut self.fresh);
        let mut inner = self.runs.take();
        if inner.is_empty() {
            inner = run(&self.look(), "");
        }
        let head = layout.xml();
        self.tail = Some(self.out.len() + "<p>".len() + head.len() - "</pPr>".len());
        let _ = write!(self.out, "<p>{head}{inner}</p>");
        self.dirty = true;
    }

    /// 还有没写出去的，才结束这一段。
    fn close(&mut self) {
        if !self.runs.is_empty() || self.here.any {
            self.end();
        }
    }

    // ---- 页面 ----

    pub fn page_break(&mut self) {
        if self.mute {
            return;
        }
        if self.deep > 0 || self.grid.is_some() {
            return;
        }
        self.close();
        if self.next.is_some() || self.late.is_some() || self.hidden != 0 {
            self.section("nextPage");
            return;
        }
        if self.fresh {
            self.end();
        }
        self.fresh = true;
    }

    pub fn column_break(&mut self) {
        if !self.mute && self.deep == 0 && self.grid.is_none() {
            if self.sheet.columns.is_empty() {
                self.close();
            } else {
                self.text("\u{0E}");
            }
        }
    }

    /// 改纸或者边距。已经写了东西的，从下一页起。
    pub fn page(&mut self, change: impl FnOnce(&mut Sheet)) {
        if self.deep > 0 || self.mute {
            return;
        }
        let mut s = self.next.clone().unwrap_or_else(|| self.sheet.clone());
        change(&mut s);
        if s.w - s.margins[1] - s.margins[3] < 18.0 || s.h - s.margins[0] - s.margins[2] < 18.0 {
            return;
        }
        if !self.dirty && self.runs.is_empty() {
            self.sheet = s;
        } else if s != self.sheet {
            self.next = Some(s);
            if self.fresh && self.runs.is_empty() {
                // 刚换过页，直接从这一页起。
                self.fresh = false;
                self.section("nextPage");
            }
        }
    }

    /// 左右边距，从纸边量。
    pub fn margins(&mut self, left: Option<f64>, right: Option<f64>) {
        if self.mute || self.deep > 0 {
            return;
        }
        let ok = |v: &f64| (0.0..2000.0).contains(v);
        if let Some(v) = left.filter(ok) {
            self.set.margin[0] = v;
        }
        if let Some(v) = right.filter(ok) {
            self.set.margin[1] = v;
        }
        let [l, r] = self.set.margin;
        if !self.dirty && self.runs.is_empty() && self.sheet.w - l - r > 18.0 {
            self.sheet.margins[1] = l;
            self.sheet.margins[3] = r;
        }
    }

    pub fn start_at(&mut self, n: u32) {
        if self.deep > 0 || self.mute {
            return;
        }
        if !self.dirty && self.runs.is_empty() {
            self.sheet.start = Some(n);
        } else {
            let mut s = self.next.clone().unwrap_or_else(|| self.sheet.clone());
            s.start = Some(n);
            self.next = Some(s);
            if self.fresh && self.runs.is_empty() {
                self.fresh = false;
                self.section("nextPage");
            }
        }
    }

    /// 分栏：每一栏的宽和后面的空当；空的是不分。
    pub fn columns(&mut self, columns: Vec<(f64, f64)>) {
        if self.mute || self.deep > 0 || self.grid.is_some() {
            return;
        }
        let columns = if columns.len() > 1 {
            columns
        } else {
            Vec::new()
        };
        if self.sheet.columns == columns {
            return;
        }
        self.close();
        if self.dirty {
            let kind = if std::mem::take(&mut self.fresh) {
                "nextPage"
            } else {
                "continuous"
            };
            self.section(kind);
        }
        self.sheet.columns = columns;
        if let Some(s) = &mut self.next {
            s.columns.clone_from(&self.sheet.columns);
        }
    }

    /// 能分栏的宽度。
    pub fn room(&self) -> f64 {
        let [l, r] = self.set.margin;
        (self.sheet.w - l - r).max(18.0)
    }

    /// 页眉（0）、页脚（1）的 A、B 条：`pages` 说在哪些页上，零是取消。
    pub fn band(&mut self, which: usize, slot: usize, pages: u8, body: String) {
        self.change(|b| b.slots[which][slot] = (pages, body));
    }

    pub fn number_at(&mut self, place: u8) {
        self.change(|b| b.number = if place <= 10 { place } else { 0 });
    }

    fn change(&mut self, f: impl FnOnce(&mut Bands)) {
        if self.deep > 0 || self.mute {
            return;
        }
        if !self.dirty && self.runs.is_empty() {
            f(&mut self.bands);
            return;
        }
        let mut b = self.late.take().unwrap_or_else(|| self.bands.clone());
        f(&mut b);
        if b == self.bands {
            return;
        }
        self.late = Some(b);
        if self.fresh && self.runs.is_empty() {
            self.fresh = false;
            self.section("nextPage");
        }
    }

    /// 这一页上不显示页眉、页脚、页码里的哪些。
    pub fn suppress(&mut self, bits: u8) {
        if self.deep > 0 || self.mute {
            return;
        }
        if self.fresh && self.runs.is_empty() {
            self.fresh = false;
            self.section("nextPage");
        }
        self.hidden |= bits;
    }

    /// 某一页上的页眉或者页脚。
    fn banner(&self, b: &Bands, which: usize, page: u8, hidden: u8) -> String {
        let marks = if which == 0 { hide::HEAD } else { hide::FOOT };
        let mut out = String::new();
        for (slot, mark) in b.slots[which].iter().zip(marks) {
            if slot.0 & page != 0 && hidden & mark == 0 {
                out += &slot.1;
            }
        }
        let top = matches!(b.number, 1..=4 | 9);
        let moved = hidden & hide::CENTER != 0 && b.number != 0;
        let here = if moved {
            which == 1
        } else {
            b.number != 0 && top == (which == 0) && hidden & hide::NUMBER == 0
        };
        if here {
            let align = match (if moved { 6 } else { b.number }, page) {
                (2 | 6, _) => "center",
                (3 | 7, _) | (4 | 8, ODD) | (9 | 10, EVEN) => "right",
                _ => "left",
            };
            let layout = Layout {
                align,
                ..Layout::default()
            };
            let look = self.book.base.clone();
            let _ = write!(out, "<p>{}{}</p>", layout.xml(), field(&look, "PAGE", "1"));
        }
        out
    }

    fn refs(&mut self, sheet: &mut Sheet, first: Option<(&Bands, u8)>) {
        let bands = self.bands.clone();
        for which in 0..2 {
            let odd = self.banner(&bands, which, ODD, 0);
            let even = self.banner(&bands, which, EVEN, 0);
            self.book.even |= odd != even;
            for (kind, body) in [("default", &odd), ("even", &even)] {
                let path = self.book.band(which);
                sheet.refs += &self.book.hang(which, &path, kind, body);
            }
            if let Some((b, hidden)) = first {
                let body = self.banner(b, which, ODD, hidden);
                let path = self.book.band(which);
                sheet.refs += &self.book.hang(which, &path, "first", &body);
                sheet.title = true;
            }
        }
    }

    /// 写出到这儿为止的一节，下一节照 `kind` 开始。
    fn section(&mut self, kind: &'static str) {
        self.close();
        let mut sheet = self.sheet.clone();
        let hidden = std::mem::take(&mut self.hidden);
        let bands = self.bands.clone();
        self.refs(&mut sheet, (hidden != 0).then_some((&bands, hidden)));
        let sect = sheet.xml();
        match self.tail.take() {
            Some(at) => self.out.insert_str(at, &sect),
            None => {
                let _ = write!(self.out, "<p><pPr>{sect}</pPr></p>");
            }
        }
        let columns = std::mem::take(&mut self.sheet.columns);
        if let Some(s) = self.next.take() {
            self.sheet = s;
        } else {
            self.sheet.start = None;
        }
        self.sheet.columns = columns;
        self.sheet.kind = kind;
        let [l, r] = self.set.margin;
        if self.sheet.w - l - r > 18.0 {
            self.sheet.margins[1] = l;
            self.sheet.margins[3] = r;
        }
        if let Some(b) = self.late.take() {
            self.bands = b;
        }
        self.dirty = false;
    }

    pub fn finish(mut self) -> crate::office::xml::Package {
        self.close();
        self.end_table();
        let mut sheet = self.sheet.clone();
        let hidden = self.hidden;
        match self.late.take() {
            // 第一页写了一半才出现的页眉，从第二页起。
            Some(b) => {
                let old = std::mem::replace(&mut self.bands, b);
                self.refs(&mut sheet, Some((&old, hidden)));
            }
            None => {
                let bands = self.bands.clone();
                self.refs(&mut sheet, (hidden != 0).then_some((&bands, hidden)));
            }
        }
        let body = std::mem::take(&mut self.out) + &sheet.xml();
        self.book.finish(&body)
    }

    // ---- 套在里面的 ----

    /// 另外的一段流：页眉、注文、文本框。样子从头开始，写完了恢复。
    /// `part` 是写进哪个零件，不说就还在原来的。
    pub fn sub(&mut self, part: Option<&str>, f: impl FnOnce(&mut Flow)) -> String {
        if self.deep > 8 || self.mute {
            return String::new();
        }
        let old_part = part.map(|p| std::mem::replace(&mut self.book.part, p.to_owned()));
        let mut inner = Flow::new();
        inner.book = std::mem::take(&mut self.book);
        inner.deep = self.deep + 1;
        inner.sheet = self.sheet.clone();
        inner.set.margin = self.set.margin;
        inner.font = inner.book.base.font.clone();
        inner.size = inner.book.base.size;
        f(&mut inner);
        inner.mute = false;
        inner.close();
        inner.end_table();
        if inner.out.is_empty() {
            inner.end();
        }
        self.book = inner.book;
        if let Some(p) = old_part {
            self.book.part = p;
        }
        inner.out
    }

    /// 脚注、尾注。
    pub fn note(&mut self, end: bool, f: impl FnOnce(&mut Flow)) {
        if self.mute {
            return;
        }
        let which = usize::from(end);
        let body = self.sub(Some(Book::note_part(which)), |n| {
            n.noting = true;
            f(n);
        });
        let look = self.look();
        let mark = self.book.note(which, &body, &look, None);
        self.runs.raw(&mark);
        self.begin();
    }

    /// 批注：写的人和内容。
    pub fn remark(&mut self, f: impl FnOnce(&mut Flow)) {
        if self.mute || self.deep > 0 {
            return;
        }
        let body = self.sub(Some("word/comments.xml"), f);
        let xml = self.book.comment(&body);
        self.runs.raw(&xml);
    }

    /// 一张图。
    pub fn image(&mut self, b: &[u8], size: (f64, f64), spot: Option<Spot>) {
        if self.mute {
            return;
        }
        let xml = self.book.image(b, size, spot, "");
        self.hold(&xml, spot);
    }

    /// 一个文本框。
    pub fn text_box(
        &mut self,
        size: (f64, f64),
        spot: Option<Spot>,
        edge: Option<&Edge>,
        f: impl FnOnce(&mut Flow),
    ) {
        if self.mute {
            return;
        }
        let body = self.sub(None, f);
        let xml = self.book.frame(&body, size, spot, edge, None, 4.0);
        self.hold(&xml, spot);
    }

    fn hold(&mut self, xml: &str, spot: Option<Spot>) {
        self.runs.raw(xml);
        if spot.is_none() {
            self.begin();
        }
    }

    /// 纸和边距：宽、高，上、左、下、右。
    pub fn paper(&self) -> (f64, f64, [f64; 4]) {
        (self.sheet.w, self.sheet.h, self.sheet.margins)
    }

    // ---- 表格 ----

    /// `place`：0 靠左，1 靠右，2 居中，3 撑满，4 从纸边量 `offset`。
    pub fn table(&mut self, columns: &[Column], place: u8, offset: f64, pad: [f64; 2]) {
        if self.mute || columns.is_empty() {
            return;
        }
        self.end_table();
        self.close();
        let mut widths: Vec<f64> = columns.iter().map(|c| c.width.max(2.0)).collect();
        let whole = self.wide();
        let sum: f64 = widths.iter().sum();
        if place == 3 && sum > 1.0 {
            for w in &mut widths {
                *w *= whole / sum;
            }
        }
        let left = self.left();
        self.grid = Some(Grid {
            widths,
            align: match place {
                1 => "right",
                2 => "center",
                _ => "left",
            },
            indent: match place {
                4 => offset - self.sheet.margins[1],
                1 | 2 => 0.0,
                _ => left,
            },
            pad: pad.map(|v| v.clamp(0.0, 36.0)),
            columns: columns.iter().map(|c| (c.align, c.on)).collect(),
            over: vec![(0, 0, Edges::default()); columns.len()],
            outer: std::mem::take(&mut self.out),
            saved: self.on,
            ..Grid::default()
        });
        self.on = 0;
    }

    /// 刚写完的一格放进表里。
    fn shut_cell(&mut self) {
        let Some(mut cell) = self.grid.as_mut().and_then(|g| g.cell.take()) else {
            return;
        };
        // 一格的内容放在 `out` 里，表格前面的已经挪走了。
        if self.out.is_empty() || !self.runs.is_empty() || self.here.any {
            self.end();
        }
        cell.body = std::mem::take(&mut self.out);
        self.tail = None;
        self.here = Here::default();
        if let Some(g) = &mut self.grid {
            if g.rows.is_empty() {
                g.rows.push(Row::default());
            }
            if let Some(r) = g.rows.last_mut() {
                r.cells.push(cell);
            }
        }
    }

    /// 写到第几列了。
    fn column(&self) -> usize {
        self.grid
            .as_ref()
            .and_then(|g| g.rows.last())
            .map_or(0, |r| r.cells.iter().map(|c| c.cols.max(1)).sum())
    }

    /// 眼下这一列被上面的格子占着，就补上接着它的一格。
    fn cover(&mut self) -> bool {
        let at = self.column();
        let Some(g) = &mut self.grid else {
            return false;
        };
        let (Some(o), Some(r)) = (g.over.get_mut(at), g.rows.last_mut()) else {
            return false;
        };
        if o.0 == 0 {
            return false;
        }
        o.0 -= 1;
        r.cells.push(Cell {
            body: "<p/>".to_owned(),
            cols: o.1,
            merge: 2,
            edges: o.2.clone(),
            ..Cell::default()
        });
        true
    }

    fn shut_row(&mut self) {
        self.shut_cell();
        while self.cover() {}
    }

    pub fn row(&mut self, tall: Option<(f64, bool)>, head: bool) {
        if self.mute || self.grid.is_none() {
            return;
        }
        self.shut_row();
        if let Some(g) = &mut self.grid {
            g.rows.push(Row {
                tall,
                head,
                ..Row::default()
            });
        }
    }

    pub fn cell(&mut self, s: &Slot) {
        if self.mute || self.grid.is_none() {
            return;
        }
        self.shut_cell();
        self.on = 0;
        if let Some(g) = &mut self.grid
            && g.rows.is_empty()
        {
            g.rows.push(Row::default());
        }
        if s.bound && self.cover() {
            return;
        }
        while self.cover() {}
        let at = self.column();
        let Some(g) = &mut self.grid else { return };
        if at >= g.widths.len() {
            return;
        }
        let cols = s.cols.clamp(1, g.widths.len() - at);
        let own = g.columns.get(at).copied().unwrap_or((0, 0));
        g.look = s.on.unwrap_or(own.1);
        g.just = Some(aligned(s.align.unwrap_or(own.0)));
        let line = |bit: u8| {
            (s.open & bit == 0).then_some(Edge {
                kind: "single",
                width: 0.5,
                color: s.line,
            })
        };
        let edges: Edges = [line(4), line(1), line(8), line(2)];
        g.over[at] = (s.rows.clamp(1, 1000) - 1, cols, edges.clone());
        g.cell = Some(Cell {
            body: String::new(),
            cols,
            merge: u8::from(s.rows > 1),
            edges,
            back: s.back,
            stand: ["top", "center", "bottom", "top"][usize::from(s.stand & 3)],
            upright: false,
        });
    }

    /// 已经开始写的一格，占几行几列、什么底色这时才说。
    pub fn reshape(&mut self, f: impl FnOnce(&mut Slot)) {
        let at = self.column();
        let Some(g) = &mut self.grid else { return };
        let (Some(c), Some(over)) = (&mut g.cell, g.over.get_mut(at)) else {
            return;
        };
        let mut s = Slot {
            cols: c.cols,
            rows: over.0 + 1,
            back: c.back,
            ..Slot::default()
        };
        f(&mut s);
        c.cols = s.cols.clamp(1, g.widths.len() - at);
        c.back = s.back;
        c.merge = u8::from(s.rows > 1);
        (over.0, over.1) = (s.rows.clamp(1, 1000) - 1, c.cols);
    }

    pub fn end_table(&mut self) {
        if self.grid.is_none() {
            return;
        }
        self.shut_row();
        let Some(g) = self.grid.take() else { return };
        self.on = g.saved;
        // 没写进格子里的，放在表格后面。
        let rest = std::mem::replace(&mut self.out, g.outer);
        self.tail = None;
        self.dirty = true;
        if g.rows.iter().all(|r| r.cells.is_empty()) {
            self.out += &rest;
            return;
        }
        let rows: Vec<Row> = g.rows.into_iter().filter(|r| !r.cells.is_empty()).collect();
        if std::mem::take(&mut self.fresh) {
            // 表格自己不能换页，前面放一个很矮的段落。
            self.out += "<p><pPr><pageBreakBefore/><spacing before=\"0\" after=\"0\" line=\"20\" lineRule=\"exact\"/></pPr></p>";
        }
        self.out += &table(&g.widths, &rows, g.align, g.indent, g.pad);
        self.out += &rest;
    }
}
