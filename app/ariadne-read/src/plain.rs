//! 纯文本、日志、代码：先量出每行折成几行、一共多少页，翻到哪页才排哪页。

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use rayon::prelude::*;
use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, DecodeError, Format, Result, Session};
use specular_textdoc::{Charset, TextFile};

use crate::code::Paint;
use crate::coding;
use crate::page::{Mark, Pages, Rgba, Sheet, session};
use crate::terminal::{self, Pen};
use crate::typeset::{Line, Look, Setting, is_east, setter, shared};

/// 每多少行记一次位置。
const BLOCK: u64 = 256;
/// 高亮要从头分析，太大的文件只显示文字。
const MAX_HIGHLIGHT: usize = 4 << 20;

const NUMBER: Rgba = [150, 154, 162, 255];
/// 代码一行写多少个字母再折。
const CODE_COLUMNS: f32 = 120.0;

/// 小说和电子书照窗口的大小排版，单位是逻辑像素（1/96 英寸）；下一次打开时生效。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaf {
    pub size: (f32, f32),
    pub margin: f32,
    /// 字放大多少。
    pub letters: f32,
}

static LEAF: Mutex<Option<Leaf>> = Mutex::new(None);

pub fn set_leaf(l: Leaf) {
    specular_decode::set_book_page(l.size.0, l.size.1, l.margin, 16.0 * l.letters);
    *LEAF.lock().unwrap_or_else(PoisonError::into_inner) = Some(l);
}

/// 现在的开本；还没说过时是一本小开本的书。
pub(crate) fn leaf() -> Leaf {
    let set = *LEAF.lock().unwrap_or_else(PoisonError::into_inner);
    set.unwrap_or(Leaf {
        size: (560.0, 794.0),
        margin: 50.0,
        letters: 1.0,
    })
}

/// 书、小说、代码照自己的口味排；下一次打开时生效。
#[derive(Clone, Debug, PartialEq)]
pub struct Taste {
    /// 书的字体；空的就听书的。
    pub font: String,
    /// 行距是平常的几倍。
    pub line: f32,
    /// 代码里一个制表符占几格。
    pub tab: usize,
    /// 行号。
    pub numbers: bool,
    /// 太长的行折下来。
    pub wrap: bool,
    /// 高亮。
    pub color: bool,
}

impl Taste {
    pub const USUAL: Taste = Taste {
        font: String::new(),
        line: 1.0,
        tab: 4,
        numbers: true,
        wrap: true,
        color: true,
    };
}

static TASTE: Mutex<Taste> = Mutex::new(Taste::USUAL);

pub fn set_taste(t: Taste) {
    // 样式简单的电子书由内置引擎排。
    let font = Some(t.font.clone()).filter(|f| !f.is_empty());
    specular_decode::set_book_text(font, t.line);
    *TASTE.lock().unwrap_or_else(PoisonError::into_inner) = t;
}

pub(crate) fn taste() -> Taste {
    TASTE.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// 版面。
#[derive(Clone, Debug)]
struct Shape {
    page: (f32, f32),
    margin: f32,
    /// 上下的边。
    top: f32,
    look: Look,
    /// 行高（点）。
    step: f32,
    rows: u64,
    /// 正文前留给行号的宽度。
    gutter: f32,
    tab: usize,
    /// 折行；字符画不折。
    wrap: bool,
}

impl Shape {
    /// 小说、说明文字：小开本，行距宽。
    fn prose(taste: &Taste) -> Shape {
        let leaf = *LEAF.lock().unwrap_or_else(PoisonError::into_inner);
        let (page, margin, k) = leaf.map_or(((420.0, 595.0), 38.0, 1.0), |l| {
            let pt = |px: f32| px * 72.0 / 96.0;
            ((pt(l.size.0), pt(l.size.1)), pt(l.margin), l.letters)
        });
        let look = Look::new(12.0 * k).family(&taste.font);
        Shape::new(page, (margin, margin), look, 20.5 * k * taste.line, 8)
    }

    /// 代码和日志：等宽字体。上下不留边，一页页接起来就是一整篇。
    fn code(taste: &Taste) -> Shape {
        const STEP: f32 = 14.0;
        let page = (0.0, STEP * 56.0);
        Shape {
            wrap: taste.wrap,
            ..Shape::new(page, (24.0, 0.0), Look::mono(9.5), STEP, taste.tab)
        }
    }

    fn new(
        page: (f32, f32),
        (margin, top): (f32, f32),
        look: Look,
        step: f32,
        tab: usize,
    ) -> Shape {
        // 除出来差一点点的也算整行。
        let rows = ((page.1 - 2.0 * top) / step + 0.01) as u64;
        Shape {
            page,
            margin,
            top,
            look,
            step,
            rows,
            gutter: 0.0,
            tab,
            wrap: true,
        }
    }

    fn width(&self) -> f32 {
        self.page.0 - 2.0 * self.margin - self.gutter
    }
}

/// 每个字多宽。汉字都一样宽，别的量一次就记住。
struct Meter {
    look: Look,
    ascii: [f32; 128],
    /// 中西文共用的标点夹在汉字里时更宽，分开记。
    others: Mutex<HashMap<(char, bool), f32>>,
}

impl Meter {
    fn new(look: &Look) -> Meter {
        let mut ascii = [0.0; 128];
        let mut set = setter();
        for (i, w) in ascii.iter_mut().enumerate().skip(0x21) {
            *w = set
                .plain(char::from(i as u8).encode_utf8(&mut [0; 4]), look)
                .width;
        }
        // 单独一个空格会被当成行尾的空白。
        ascii[0x20] = set.plain("a a", look).width - 2.0 * ascii[0x61];
        Meter {
            look: look.clone(),
            ascii,
            others: Mutex::default(),
        }
    }

    /// `near`：旁边是汉字。
    fn width(&self, c: char, near: bool) -> f32 {
        match u32::from(c) {
            n @ 0..=127 => self.ascii[n as usize],
            0x3000..=0x3002 | 0x4E00..=0x9FFF | 0xFF01..=0xFF60 => self.look.size,
            _ => {
                let key = (c, near && shared(c));
                if let Some(w) = self.others.lock().ok().and_then(|m| m.get(&key).copied()) {
                    return w;
                }
                let w = if key.1 {
                    setter().plain(&format!("中{c}中"), &self.look).width - 2.0 * self.look.size
                } else {
                    setter().plain(c.encode_utf8(&mut [0; 4]), &self.look).width
                };
                if let Ok(mut m) = self.others.lock() {
                    m.insert(key, w);
                }
                w
            }
        }
    }
}

/// 不能放在行首的标点。
fn no_start(c: char) -> bool {
    "，。、；：？！）》」』】〉〕”’…—·‰℃,.;:?!)]}>%".contains(c)
}

/// 不能放在行尾的标点。
fn no_end(c: char) -> bool {
    "（《「『【〈〔“‘([{<".contains(c)
}

/// 折出来的一行：在原文里的范围，和是不是到此为止（不是，就在下一行接着写）。
type Row = (Range<usize>, bool);

/// `s` 在 `width` 宽里折行，至少一行；里面的 `\n` 一定要换行。
fn rows(s: &str, meter: &Meter, width: f32) -> Vec<Row> {
    let mut out = Vec::new();
    let mut at = 0;
    for part in s.split('\n') {
        let all = wrap(part, meter, width);
        let n = all.len();
        out.extend(
            all.into_iter()
                .enumerate()
                .map(|(i, r)| (r.start + at..r.end + at, i + 1 == n)),
        );
        at += part.len() + 1;
    }
    out
}

/// `s` 在 `width` 宽里折行，返回每行的范围；至少一行。
fn wrap(s: &str, meter: &Meter, width: f32) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let (mut start, mut w) = (0, 0.0);
    // 最近一处可以断开的地方，和断开后剩下的宽度从哪算起。
    let mut chance: Option<(usize, f32)> = None;
    let mut prev = ' ';
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let near = is_east(prev) || it.peek().is_some_and(|n| is_east(n.1));
        let cw = meter.width(c, near);
        let open = prev == ' ' || prev == '-' || is_east(c) || is_east(prev);
        if i > start && open && c != ' ' && !no_start(c) && !no_end(prev) {
            chance = Some((i, w));
        }
        if w + cw > width && c != ' ' && i > start {
            let (at, before) = chance.take().unwrap_or((i, w));
            out.push(start..at);
            start = at;
            w -= before;
        }
        w += cw;
        prev = c;
    }
    out.push(start..s.len());
    out
}

/// 展开制表符，去掉终端颜色和别的控制符。
fn clean(s: &str, tab: usize) -> String {
    if terminal::is_simple(s) {
        return s.to_owned();
    }
    terminal::read(s, tab, &mut Pen::default()).0
}

/// 一行里的哪几段用什么笔写。
type Tint = Vec<(Range<usize>, Pen)>;

/// 连着的几行，和每行折成的样子。
type Block = Vec<(String, Vec<Row>)>;

/// 排好的几块留着：一页一页往下读，或者一页一页地找，用的都是同一块。整个文件只有一行的，
/// 每一页都要从头折一遍，几兆字要等上十几秒。
#[derive(Default)]
struct Kept(Mutex<VecDeque<(u64, Arc<Block>)>>);

impl Kept {
    /// 几个线程可能在看不同的地方。
    const MOST: usize = 8;

    fn get(&self, n: u64, make: impl FnOnce() -> Block) -> Arc<Block> {
        let lock = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, b)) = lock().iter().find(|b| b.0 == n) {
            return Arc::clone(b);
        }
        let new = Arc::new(make());
        let mut all = lock();
        all.push_front((n, Arc::clone(&new)));
        all.truncate(Kept::MOST);
        new
    }
}

/// 折出来的一行怎样结尾。
struct End {
    /// 是一段的末行。
    last: bool,
    /// 一个长词排不下，硬从中间断开，不是断在空格上。
    cut: bool,
    /// 段首的行号。
    number: Option<u64>,
}

struct Plain {
    file: TextFile,
    shape: Shape,
    meter: Meter,
    /// 每 `BLOCK` 行开头是第几行（折行后）。
    starts: Vec<u64>,
    total: u64,
    paint: Option<Paint>,
    /// 里面有终端的颜色时，每一块开头用的笔；没有时是空的。
    pens: Vec<Pen>,
    kept: Kept,
    contents: Vec<ContentsEntry>,
}

impl Plain {
    fn new(
        file: TextFile,
        mut shape: Shape,
        paint: Option<Paint>,
        numbers: bool,
        chapters: bool,
    ) -> Plain {
        let meter = Meter::new(&shape.look);
        let count = file.index.len();
        if numbers {
            let digits = count.max(1).ilog10() + 1;
            shape.gutter = (digits.max(3) as f32 + 2.0) * meter.ascii[usize::from(b'0')];
        }
        if shape.page.0 == 0.0 {
            let width = if shape.wrap {
                CODE_COLUMNS * meter.ascii[usize::from(b'0')]
            } else {
                // 多一点点，免得正好那么宽的一行因为除不尽折了。
                Plain::widest(&file, &meter, &shape) + 1.0
            };
            shape.page.0 = 2.0 * shape.margin + shape.gutter + width;
        }
        let mut p = Plain {
            file,
            shape,
            meter,
            starts: Vec::new(),
            total: 0,
            paint,
            pens: Vec::new(),
            kept: Kept::default(),
            contents: Vec::new(),
        };
        let tinted = memchr::memchr(0x1b, p.file.bytes()).is_some();
        let blocks: Vec<(u64, Vec<_>, Pen)> = (0..count.div_ceil(BLOCK))
            .into_par_iter()
            .map(|b| {
                let mut rows = 0;
                let mut titles = Vec::new();
                for (l, r) in p.block(b).iter() {
                    if chapters && is_chapter(l) {
                        titles.push((rows, l.trim().to_owned()));
                    }
                    rows += r.len() as u64;
                }
                let mut pen = Pen::default();
                if tinted {
                    p.tints(b * BLOCK, BLOCK, &mut pen);
                }
                (rows, titles, pen)
            })
            .collect();
        let mut pen = Pen::default();
        for (rows, titles, next) in blocks {
            if tinted {
                p.pens.push(pen);
                pen = pen.then(next);
            }
            for (at, title) in titles {
                p.contents.push(ContentsEntry {
                    title: title.into(),
                    depth: 0,
                    page: u32::try_from((p.total + at) / p.shape.rows).ok(),
                });
            }
            p.starts.push(p.total);
            p.total += rows;
        }
        p
    }

    fn widest(file: &TextFile, meter: &Meter, shape: &Shape) -> f32 {
        raw_lines(file, 0, 5000, shape.tab)
            .iter()
            .map(|l| l.chars().map(|c| meter.width(c, false)).sum::<f32>())
            .fold(80.0 * meter.ascii[usize::from(b'0')], f32::max)
            .min(4000.0)
    }

    fn some(&self, first: u64, n: u64) -> Vec<String> {
        raw_lines(&self.file, first, n, self.shape.tab)
    }

    /// 第 `n` 块，折好的。
    fn block(&self, n: u64) -> Arc<Block> {
        self.kept.get(n, || {
            let all = self.some(n * BLOCK, BLOCK).into_iter();
            all.map(|l| {
                let r = rows(&l, &self.meter, self.shape.width());
                (l, r)
            })
            .collect()
        })
    }

    /// 从 `first` 起的 `n` 行，每行的哪几段用什么笔写；`pen` 是开头的那支，读完换成末尾的。
    fn tints(&self, first: u64, n: u64, pen: &mut Pen) -> Vec<Tint> {
        let lines = self.file.index.lines(self.file.bytes(), first, n as usize);
        lines
            .into_iter()
            .map(|b| terminal::read(&self.file.text(b), self.shape.tab, pen).1)
            .collect()
    }

    /// 第 `n` 页上的每一行（折过的），交给 `f`：第几行、原文、折出来的这一段、是不是开头、
    /// 是不是末尾。
    fn walk(
        &self,
        n: u32,
        cancel: &CancelToken,
        mut f: impl FnMut(u64, &str, Range<usize>, bool, bool),
    ) -> Result<()> {
        let rows = self.shape.rows;
        let first = u64::from(n) * rows;
        let block = self
            .starts
            .partition_point(|&s| s <= first)
            .saturating_sub(1);
        let mut row = self.starts.get(block).copied().unwrap_or(0);
        let mut at = block as u64 * BLOCK;
        while at < self.file.index.len() {
            if cancel.is_cancelled() {
                return Err(DecodeError::Cancelled);
            }
            for (i, (l, parts)) in self.block(at / BLOCK).iter().enumerate() {
                let k = parts.len() as u64;
                if row + k <= first {
                    row += k;
                    continue;
                }
                let skip = first.saturating_sub(row);
                row += skip;
                for (j, (r, last)) in parts.iter().enumerate().skip(skip as usize) {
                    if row >= first + rows {
                        return Ok(());
                    }
                    f(at + i as u64, l, r.clone(), j == 0, *last);
                    row += 1;
                }
            }
            at += BLOCK;
        }
        Ok(())
    }
}

/// 从 `first` 起的 `n` 行，解成文字；多长的行都不截断。
fn raw_lines(file: &TextFile, first: u64, n: u64, tab: usize) -> Vec<String> {
    file.index
        .lines(file.bytes(), first, n as usize)
        .into_iter()
        .map(|b| clean(&file.text(b), tab))
        .collect()
}

/// 小说的章节标题：“第十二章 风雪”“Chapter 3”。
fn is_chapter(s: &str) -> bool {
    let s = s.trim();
    if s.chars().count() > 40 {
        return false;
    }
    if let Some(rest) = s.strip_prefix('第') {
        let rest = rest.trim_start_matches(|c: char| {
            c.is_ascii_digit() || "〇零一二三四五六七八九十百千两 ".contains(c)
        });
        return rest.len() + 3 < s.len()
            && rest.starts_with(['章', '节', '回', '卷', '集', '部', '篇']);
    }
    s.strip_prefix("Chapter ")
        .or_else(|| s.strip_prefix("CHAPTER "))
        .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit() || "IVXLC".contains(c)))
        || matches!(
            s,
            "楔子" | "序章" | "序言" | "引子" | "尾声" | "后记" | "番外"
        )
}

/// 有汉字的行两端对齐：差的一点空白摊到字与字之间。
fn justify(l: &mut Line, width: f32, em: f32) {
    let slack = width - l.width;
    if !l.east || slack <= 0.0 || slack > 2.5 * em {
        return;
    }
    let count: usize = l
        .marks
        .iter()
        .map(|m| {
            if let Mark::Glyphs(g) = m {
                g.at.len()
            } else {
                0
            }
        })
        .sum();
    let each = slack / (count.max(2) - 1) as f32;
    let mut i = 0;
    for m in &mut l.marks {
        if let Mark::Glyphs(g) = m {
            for p in &mut g.at {
                p.1 += each * i as f32;
                i += 1;
            }
        }
        if let Mark::Text(t) = m {
            // 几乎总是一个字一个字形；连写的差一点也看不出来。
            let k = slack / (t.chars.len().max(2) - 1) as f32;
            for (i, c) in t.chars.iter_mut().enumerate() {
                c.1 += k * i as f32;
                c.2 += k * (i + 1) as f32;
            }
        }
    }
}

impl Pages for Plain {
    fn count(&self) -> u32 {
        u32::try_from(self.total.max(1).div_ceil(self.shape.rows)).unwrap_or(u32::MAX)
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let (w, h) = self.shape.page;
        // 连成一片的（代码、日志）最后一页有几行就多高，按 End 不会停在一片空白上。
        let left = self.total.saturating_sub(u64::from(n) * self.shape.rows);
        if self.shape.top > 0.0 || n == 0 || left >= self.shape.rows {
            return (w, h);
        }
        (w, left.max(1) as f32 * self.shape.step)
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let shape = &self.shape;
        let mut sheet = Sheet::new(self.size(n));
        // 整页一起排：每行一个换行符。
        let mut text = String::new();
        let mut spans: Vec<(Range<usize>, Look)> = Vec::new();
        let mut ends: Vec<End> = Vec::new();
        let mut colors = None;
        let mut painted = None;
        // 终端的颜色：这一块里每行的，从块的开头读起。
        let mut tints: Option<(u64, Vec<Tint>)> = None;
        self.walk(n, cancel, |line, l, r, first, last| {
            if painted != Some(line) {
                painted = Some(line);
                colors = self
                    .paint
                    .as_ref()
                    .map(|p| p.line(line, |a, n| self.some(a, n)));
            }
            let block = line / BLOCK;
            if let Some(pen) = self.pens.get(block as usize)
                && tints.as_ref().is_none_or(|t| t.0 != block)
            {
                let mut pen = *pen;
                let all = self.tints(block * BLOCK, BLOCK, &mut pen);
                tints = Some((block, all));
            }
            let tint = tints
                .as_ref()
                .and_then(|t| t.1.get((line % BLOCK) as usize))
                .filter(|t| !t.is_empty());
            let start = text.len();
            let whole = &l[r.clone()];
            text.push_str(whole.trim_end());
            let len = text.len() - start;
            match &colors {
                _ if tint.is_some() => {
                    let end = r.start + len;
                    let mut at = r.start;
                    let shift = |a: usize, b: usize| a - r.start + start..b - r.start + start;
                    for (s, pen) in tint.into_iter().flatten() {
                        let (a, b) = (s.start.clamp(at, end), s.end.clamp(at, end));
                        if at < a {
                            spans.push((shift(at, a), shape.look.clone()));
                        }
                        if a < b {
                            spans.push((shift(a, b), pen.dress(&shape.look)));
                        }
                        at = b.max(at);
                    }
                    if at < end {
                        spans.push((shift(at, end), shape.look.clone()));
                    }
                }
                Some(c) => {
                    for (s, color, italic, bold) in c {
                        let a = s.start.clamp(r.start, r.start + len) - r.start + start;
                        let b = s.end.clamp(r.start, r.start + len) - r.start + start;
                        if a < b {
                            let look = Look {
                                color: *color,
                                italic: *italic,
                                weight: if *bold { 700.0 } else { 400.0 },
                                ..shape.look.clone()
                            };
                            spans.push((a..b, look));
                        }
                    }
                }
                None => spans.push((start..text.len(), shape.look.clone())),
            }
            text.push('\n');
            ends.push(End {
                last,
                cut: !last && len == whole.len(),
                number: first.then_some(line + 1),
            });
        })?;
        text.pop();
        if spans.is_empty() {
            return Ok(sheet);
        }
        let mut set = setter();
        let x = shape.margin + shape.gutter;
        let width = shape.width();
        let how = Setting {
            letters: true,
            ..Setting::default()
        };
        let lines = set.lines(&text, &spans, &[], &how);
        for (i, (mut l, end)) in lines.into_iter().zip(ends).enumerate() {
            // 基线放在行高里偏下的地方，每行一样，混排时不会跳动。
            let y = shape.top + i as f32 * shape.step + shape.step * 0.5 + shape.look.size * 0.36;
            if !end.last && shape.top > 0.0 {
                justify(&mut l, width, shape.look.size);
            }
            for m in &mut l.marks {
                if let Mark::Text(t) = m {
                    t.wraps = !end.last;
                    if let Some(&(_, _, x)) = t.chars.last().filter(|_| end.cut) {
                        t.chars.push((crate::words::CUT, x, x));
                    }
                    // 选中的底色一行挨着一行。
                    (t.top, t.bottom) = (-0.5 * shape.step - 0.36 * shape.look.size, 0.0);
                    t.bottom = t.top + shape.step;
                }
            }
            sheet.marks.extend(crate::page::shifted(l.marks, x, y));
            if let Some(n) = end.number.filter(|_| shape.gutter > 0.0) {
                let l = set.plain(&n.to_string(), &shape.look.clone().color(NUMBER));
                let nx = x - self.meter.ascii[usize::from(b'0')] * 2.0 - l.width;
                sheet.marks.extend(crate::page::shifted(l.marks, nx, y));
            }
        }
        Ok(sheet)
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        self.contents.clone()
    }

    fn has_text(&self) -> bool {
        true
    }

    fn raw(&self, n: u32) -> Option<String> {
        let mut text = String::new();
        self.walk(n, &CancelToken::new(), |_, l, r, _, last| {
            text.push_str(&l[r]);
            if last {
                text.push('\n');
            }
        })
        .ok()?;
        Some(text)
    }

    fn lines(&self) -> Option<u64> {
        (self.shape.top == 0.0).then(|| self.file.index.len())
    }

    fn rows(&self, n: u32) -> Vec<u64> {
        let mut rows = Vec::new();
        if self.shape.top == 0.0 {
            let _ = self.walk(n, &CancelToken::new(), |line, _, _, _, _| rows.push(line));
        }
        rows
    }

    fn line(&self, n: u64) -> Option<(u32, f32, f32)> {
        let n = n.min(self.file.index.len().checked_sub(1)?);
        let block = self.block(n / BLOCK);
        let before = block.iter().take((n % BLOCK) as usize);
        let before: u64 = before.map(|l| l.1.len() as u64).sum();
        let row = self.starts.get((n / BLOCK) as usize)? + before;
        let page = u32::try_from(row / self.shape.rows).ok()?;
        let at = (row % self.shape.rows) as f32 * self.shape.step + self.shape.top;
        let tall = self.size(page).1.max(1.0);
        Some((page, at / tall, (at + self.shape.step) / tall))
    }

    fn shape(&self) -> crate::Shape {
        if self.shape.top > 0.0 {
            crate::Shape::Book
        } else {
            crate::Shape::Text
        }
    }

    fn describe(&self) -> String {
        format!(
            "{} text, {} lines",
            self.file.charset.name(),
            self.file.index.len()
        )
    }
}

/// 源文件的字节，不复制。
struct Bytes(Arc<Source>);

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        self.0.bytes()
    }
}

/// 文本怎样显示。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 小说、说明。
    Prose,
    /// 日志：等宽，不高亮，带行号。
    Log,
    /// 代码：按扩展名高亮，带行号。
    Code,
    /// 字符画（.nfo）。
    Art,
}

pub fn bytes(source: &Arc<Source>) -> specular_textdoc::Bytes {
    Arc::new(Bytes(Arc::clone(source)))
}

/// 当不了文字、表格的原因。
pub fn refused(e: specular_textdoc::Error) -> DecodeError {
    match e {
        specular_textdoc::Error::Binary => {
            DecodeError::Unsupported("the file holds binary data, not text".into())
        }
        e => DecodeError::Unsupported(e.to_string()),
    }
}

pub fn text_file(bytes: specular_textdoc::Bytes, dos: bool) -> Result<TextFile> {
    TextFile::open_with(bytes, dos, second, &|| false).map_err(refused)
}

/// 猜出来的老编码对不对，最后由它定。
pub fn second(
    guess: &'static encoding_rs::Encoding,
    body: &[u8],
) -> &'static encoding_rs::Encoding {
    if chinese_first(Charset::Legacy(guess), body) {
        encoding_rs::GBK
    } else {
        guess
    }
}

/// 很短的国标文件会被猜成繁体、日文、韩文。绝大多数是常用汉字的，其实是国标；
/// 猜的正是界面那种语言的编码时，听它的。
pub fn chinese_first(guess: Charset, body: &[u8]) -> bool {
    let Charset::Legacy(e) = guess else {
        return false;
    };
    if [
        encoding_rs::GBK,
        encoding_rs::GB18030,
        crate::home::home().charset,
    ]
    .contains(&e)
    {
        return false;
    }
    let (mut common, mut all, mut first) = (0u32, 0u32, 0u32);
    let mut b = body[..body.len().min(1 << 16)].iter().copied();
    while let Some(lead) = b.next() {
        if lead < 0x81 {
            continue;
        }
        let trail = b.next().unwrap_or(0);
        // 全角标点不算，哪一国的都有。
        if (0xA1..=0xA3).contains(&lead) && trail >= 0xA1 {
            continue;
        }
        all += 1;
        common += u32::from((0xB0..=0xD7).contains(&lead) && trail >= 0xA1);
        first += u32::from((0xB0..=0xC8).contains(&lead) && trail >= 0xA1);
    }
    // 韩文也落在这一段，字数够多时猜得准，听它的。韩文字母都在这一段的前一半，
    // 八个以上的汉字很难碰巧全在那里。
    let korean = e == encoding_rs::EUC_KR && (all >= 60 || all >= 8 && first == all);
    common >= 2 && common * 100 >= all * 85 && !korean
}

/// 用户指定过编码的，照指定的读。
pub fn source_file(source: &Arc<Source>, dos: bool) -> Result<TextFile> {
    let file = match coding::picked(source) {
        Some(c) => TextFile::open_as(bytes(source), c, &|| false).map_err(refused)?,
        None => text_file(bytes(source), dos)?,
    };
    coding::note(source, source, file.charset.name());
    Ok(file)
}

pub fn open(source: Arc<Source>, kind: Kind, format: Format) -> Result<Arc<dyn Session>> {
    let file = source_file(&source, kind == Kind::Art)?;
    let name = source
        .path()
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    show(file, &name, kind, source, format)
}

/// 显示 `file` 里的文字；`name` 用来认语言。
pub fn show(
    file: TextFile,
    name: &str,
    kind: Kind,
    source: Arc<Source>,
    format: Format,
) -> Result<Arc<dyn Session>> {
    let taste = taste();
    let mut shape = match kind {
        Kind::Prose => Shape::prose(&taste),
        Kind::Log | Kind::Code => Shape::code(&taste),
        Kind::Art => {
            // 行距等于字高，上下的方块才接得起来。
            let look = Look::mono(9.0);
            let l = setter().plain("█", &look);
            let step = l.ascent + l.descent;
            Shape {
                wrap: false,
                ..Shape::new((0.0, step * 64.0), (24.0, 0.0), look, step, 8)
            }
        }
    };
    let numbers = taste.numbers && matches!(kind, Kind::Log | Kind::Code);
    let paint = (taste.color && kind == Kind::Code && file.bytes().len() <= MAX_HIGHLIGHT)
        .then(|| Paint::of(name, &file))
        .flatten();
    // 全是空行也要有一页。
    shape.rows = shape.rows.max(1);
    let pages = Plain::new(file, shape, paint, numbers, kind == Kind::Prose);
    session(Arc::new(pages), source, format)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_chinese_files() {
        let read = |b: &[u8]| {
            text_file(Arc::new(b.to_vec()), false)
                .unwrap()
                .head_text(99)
        };
        let gbk = |s: &str| encoding_rs::GBK.encode(s).0.into_owned();
        for s in ["第三首\n歌\\3.wav\n", "你好\n", "价格：九块九\n"] {
            assert_eq!(read(&gbk(s)), s);
        }
        let big5 = encoding_rs::BIG5
            .encode("歡迎光臨，這裡是臺北車站")
            .0
            .into_owned();
        assert_eq!(read(&big5), "歡迎光臨，這裡是臺北車站");
        let latin = encoding_rs::WINDOWS_1252
            .encode("café crème brûlée")
            .0
            .into_owned();
        assert_eq!(read(&latin), "café crème brûlée");
    }

    #[test]
    fn a_log_two_programs_wrote() {
        let gbk = |s: &str| encoding_rs::GBK.encode(s).0.into_owned();
        // 前面很长一段全是英文，后面才有国标的汉字。
        let mut late = "2024-01-01 INFO started\n".repeat(4000).into_bytes();
        late.extend(gbk("错误：找不到文件\n"));
        // 一个程序写 UTF-8，另一个写国标。
        let mut mixed = "服务已经启动，等待连接\n".repeat(9).into_bytes();
        mixed.extend(gbk("连接超时，正在重试\n"));
        for (b, end) in [(late, "错误：找不到文件"), (mixed, "连接超时，正在重试")]
        {
            let file = text_file(Arc::new(b), false).unwrap();
            let last = raw_lines(&file, file.index.len() - 1, 1, 4);
            assert_eq!(last, [end]);
        }
    }

    fn plain(text: &str, shape: Shape) -> Plain {
        let file = text_file(Arc::new(text.as_bytes().to_vec()), false).unwrap();
        Plain::new(file, shape, None, false, true)
    }

    #[test]
    fn wraps_like_a_book() {
        let look = Look::new(10.0);
        let m = Meter::new(&look);
        let cut = |s: &str, w: f32| -> Vec<String> {
            wrap(s, &m, w)
                .into_iter()
                .map(|r| s[r].to_owned())
                .collect()
        };
        assert_eq!(cut("一二三四五六七", 30.0), ["一二三", "四五六", "七"]);
        // 句号不放行首，左括号不放行尾。
        assert_eq!(cut("一二三。四", 30.0), ["一二", "三。四"]);
        assert_eq!(cut("一二（三四", 30.0), ["一二", "（三四"]);
        assert_eq!(cut("", 30.0), [""]);
        let words = cut("hello brave new world", 60.0);
        assert!(words.iter().all(|w| !w.starts_with(' ')), "{words:?}");
        assert_eq!(words.concat(), "hello brave new world");
        // 没有空格的长串也要折。
        assert!(cut(&"x".repeat(100), 60.0).len() > 5);
    }

    #[test]
    fn the_last_page_of_a_log_is_as_tall_as_its_lines() {
        let p = plain(&"x\n".repeat(60), Shape::code(&Taste::USUAL));
        let (n, rows) = (p.count() - 1, p.shape.rows);
        assert_eq!(p.size(0).1, rows as f32 * p.shape.step);
        let left = p.total - u64::from(n) * rows;
        assert!(left < rows);
        assert_eq!(p.size(n).1, left as f32 * p.shape.step);
        assert_eq!(p.draw(n, &CancelToken::new()).unwrap().size, p.size(n));
        // 只有一页的，和书一样分页的，照旧。
        let one = plain("x\n", Shape::code(&Taste::USUAL));
        assert_eq!(one.size(0), one.shape.page);
        let book = plain(&"x\n".repeat(60), Shape::prose(&Taste::USUAL));
        assert_eq!(book.size(book.count() - 1), book.shape.page);
    }

    #[test]
    fn code_to_taste() {
        let text = format!("a\tb\n{}\n", "x".repeat(400));
        let page = |t: &Taste| plain(&text, Shape::code(t));
        let p = page(&Taste::USUAL);
        assert_eq!((p.some(0, 1)[0].as_str(), p.total > 2), ("a   b", true));
        let p = page(&Taste {
            wrap: false,
            tab: 2,
            ..Taste::USUAL
        });
        assert_eq!((p.some(0, 1)[0].as_str(), p.total), ("a b", 2));
        // 再长也有个头，过了头的还是看得到。
        let long = "x".repeat(20_000);
        let p = plain(
            &long,
            Shape::code(&Taste {
                wrap: false,
                ..Taste::USUAL
            }),
        );
        assert!(p.total > 1);
    }

    #[test]
    fn every_line_is_on_some_page() {
        let text: String = (0..3000)
            .map(|i| format!("第{i}行，{}\n", "字".repeat(i % 90)))
            .collect();
        let p = plain(&text, Shape::prose(&Taste::USUAL));
        let rows: u64 = p
            .some(0, 5000)
            .iter()
            .map(|l| super::rows(l, &p.meter, p.shape.width()).len() as u64)
            .sum();
        assert_eq!(p.total, rows);
        assert_eq!(u64::from(p.count()), rows.div_ceil(p.shape.rows));
        let last = p.draw(p.count() - 1, &CancelToken::new()).unwrap();
        assert!(!last.marks.is_empty());
        let mid = p.draw(p.count() / 2, &CancelToken::new()).unwrap();
        let glyphs = |s: &Sheet| {
            s.marks
                .iter()
                .filter(|m| matches!(m, Mark::Glyphs(_)))
                .count()
        };
        assert!(glyphs(&mid) >= p.shape.rows as usize);
    }

    #[test]
    fn a_line_is_found_on_its_page() {
        let text: String = (0..9000)
            .map(|i| format!("{i} {}\n", "x".repeat(i % 7 * 60)))
            .collect();
        let p = plain(&text, Shape::code(&Taste::USUAL));
        assert_eq!(Pages::lines(&p), Some(9000));
        for n in [0, 1, 200, 4097, 8999, 20_000] {
            let (page, top, bottom) = p.line(n).unwrap();
            let mut at = None;
            let mut row = 0;
            p.walk(page, &CancelToken::new(), |line, _, _, first, _| {
                if line == n.min(8999) && first {
                    at = Some(row);
                }
                row += 1;
            })
            .unwrap();
            assert_eq!(p.rows(page)[at.unwrap() as usize], n.min(8999));
            let tall = p.size(page).1;
            let row = (top * tall - p.shape.top) / p.shape.step;
            assert_eq!(at, Some(row.round() as i32), "{n}");
            assert!((bottom - top - p.shape.step / tall).abs() < 1e-4);
        }
    }

    #[test]
    fn chapters() {
        for s in ["第十二章 风雪", "第3回", "  第 100 章", "Chapter 7", "楔子"] {
            assert!(is_chapter(s), "{s}");
        }
        for s in ["第二天，他走了", "第章", "Chapter and verse", "正文"] {
            assert!(!is_chapter(s), "{s}");
        }
    }

    #[test]
    fn cleans_controls() {
        assert_eq!(clean("a\tb\u{1b}[31mred\u{1b}[0m", 4), "a   bred");
        assert_eq!(clean("汉\tx", 4), "汉  x");
        assert_eq!(clean("一\r二", 4), "一\n二");
    }

    /// 带颜色的日志：颜色接着往下用，进度条每次刷新的各占一行。
    #[test]
    fn a_log_from_a_terminal() {
        let mut text = "\u{1b}[31m红\n".to_owned();
        text += &"还是红\n".repeat(300);
        text += "\u{1b}[0m好了 10%\r好了 100%\n";
        let p = plain(&text, Shape::code(&Taste::USUAL));
        assert_eq!((p.file.index.len(), p.total), (302, 303));
        let colour = |n: u64| {
            let (page, top, _) = p.line(n).unwrap();
            let sheet = p.draw(page, &CancelToken::new()).unwrap();
            let y = top * p.size(page).1 + p.shape.step * 0.5;
            let near = |g: &&crate::page::Glyphs| {
                g.at.first()
                    .is_some_and(|a| (a.2 - y).abs() < p.shape.step * 0.5)
            };
            let all = sheet.marks.iter().filter_map(|m| match m {
                Mark::Glyphs(g) => Some(g),
                _ => None,
            });
            all.filter(near).map(|g| g.color).next().unwrap()
        };
        assert_eq!(colour(0), colour(299));
        assert_ne!(colour(0), colour(301));
        let last = p.raw(p.count() - 1).unwrap();
        assert!(last.ends_with("好了 10%\n好了 100%\n"), "{last}");
    }

    /// 几兆字都在一行里，翻页也要快。
    #[test]
    fn one_very_long_line() {
        let p = plain(&"word ".repeat(200_000), Shape::code(&Taste::USUAL));
        let from = std::time::Instant::now();
        let n = p.count();
        let all: usize = (0..n).map(|i| p.raw(i).unwrap().trim_end().len()).sum();
        assert!(n > 100 && all > 900_000, "{n} {all}");
        // 每一页都从头折的话，要好几十秒。
        assert!(from.elapsed().as_secs() < 10);
    }
}
