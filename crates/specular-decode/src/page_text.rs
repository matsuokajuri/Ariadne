//! The text of a page with the place of every character, for selecting, copying, searching and
//! following links.
//!
//! Formats that know their lines (books, plain text) add them with [`PageText::push_line`].
//! Formats that only place glyphs (PDF, XPS) give them in drawing order to [`assemble`], which
//! finds the lines, the spaces nobody drew and the line ends that are only wrapping.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// Ends a line that ends a paragraph.
pub const BREAK: char = '\n';
/// Ends a line whose paragraph goes on in the next line.
pub const WRAP: char = '\r';

/// Which way a line is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    #[default]
    Right,
    /// Hebrew, Arabic.
    Left,
    Down,
    Up,
}

/// A box on a page as fractions of its width and height: left, top, right, bottom.
pub type Area = [f32; 4];

/// A line: its characters (without the one that ends it) and where they are.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    pub chars: Range<usize>,
    pub area: Area,
    pub flow: Flow,
}

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A page of the same document (0-based) and how far down it, in thousandths.
    Page(u32, Option<u16>),
    /// An address as the document gives it.
    Web(Arc<str>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageLink {
    pub areas: Vec<Area>,
    pub to: LinkTarget,
}

/// The text of a page in reading order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageText {
    /// Every character; each line is followed by a [`BREAK`] or a [`WRAP`].
    pub chars: Vec<char>,
    /// The place of each of `chars`; a line's end has none (all zeros).
    pub areas: Vec<Area>,
    pub lines: Vec<TextLine>,
    pub links: Vec<PageLink>,
    /// The boxes of the page's pictures.
    pub pictures: Vec<Area>,
    /// What the document says its pictures show, and where each is; empty for one that is only
    /// there to look nice.
    pub told: Vec<(Area, Arc<str>)>,
    /// What the document says are headings: where, and the level from 1.
    pub heads: Vec<(Area, u8)>,
}

fn union(a: Area, b: Area) -> Area {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

impl PageText {
    /// Adds a line. `wraps`: its paragraph goes on in the next one.
    pub fn push_line(
        &mut self,
        flow: Flow,
        wraps: bool,
        chars: impl IntoIterator<Item = (char, Area)>,
    ) {
        let start = self.chars.len();
        let mut area: Option<Area> = None;
        for (c, a) in chars {
            self.chars.push(c);
            self.areas.push(a);
            area = Some(area.map_or(a, |b| union(a, b)));
        }
        let Some(area) = area else {
            // Nothing to say, such as a picture alone, but the paragraph ends here.
            if let Some(end @ &mut WRAP) = self.chars.last_mut().filter(|_| !wraps) {
                *end = BREAK;
            }
            return;
        };
        self.lines.push(TextLine {
            chars: start..self.chars.len(),
            area,
            flow,
        });
        self.chars.push(if wraps { WRAP } else { BREAK });
        self.areas.push([0.0; 4]);
    }

    /// [`PageText::push_line`] for a horizontal line of letters with the left and right end of
    /// each, `top` to `bottom` down a page of `size`.
    pub fn push_row(
        &mut self,
        rtl: bool,
        wraps: bool,
        (top, bottom): (f32, f32),
        letters: impl IntoIterator<Item = (char, f32, f32)>,
        size: (f32, f32),
    ) {
        let flow = if rtl { Flow::Left } else { Flow::Right };
        let (top, bottom) = (top / size.1, bottom / size.1);
        let chars = letters
            .into_iter()
            .map(|(c, a, b)| (c, [a / size.0, top, b / size.0, bottom]));
        self.push_line(flow, wraps, chars);
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }
}

/// A glyph as drawn, in any unit that is the same both ways, y down.
#[derive(Clone, Debug)]
pub struct PlacedGlyph {
    /// What it stands for: usually one character, several for a ligature.
    pub text: Box<str>,
    /// The start of its cell on the baseline.
    pub at: [f32; 2],
    /// From there to the end of its cell on the baseline.
    pub along: [f32; 2],
    /// One em up from the baseline.
    pub up: [f32; 2],
    /// Set in vertical writing.
    pub vertical: bool,
}

/// How far a cell reaches below and above the baseline, in ems.
const BELOW: f32 = 0.2;
const ABOVE: f32 = 0.86;

/// Ideographs, kana, hangul and the punctuation set full width with them.
pub fn is_wide(c: char) -> bool {
    matches!(u32::from(c),
        0x1100..=0x11FF | 0x2E80..=0x2FFF | 0x3000..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF
        | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Never set at the start of a line: goes to the next one with the character before it.
fn clings(c: char) -> bool {
    "、。，．・：；？！）］｝」』】〕〉》〟’”ー々ぁぃぅぇぉっゃゅょァィゥェォッャュョ".contains(c)
}

/// Letters written from right to left.
pub fn is_rtl(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC)
}

/// Letters and digits read from left to right even inside a right-to-left line.
fn is_ltr(c: char) -> bool {
    c.is_alphanumeric() && !is_rtl(c)
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn unit(v: [f32; 2]) -> Option<[f32; 2]> {
    let n = v[0].hypot(v[1]);
    (n.is_finite() && n > 1e-6).then(|| [v[0] / n, v[1] / n])
}

/// A glyph measured along its line.
struct Cell {
    text: Box<str>,
    /// Start and end in reading direction.
    from: f32,
    to: f32,
    /// Place across the line.
    across: f32,
    em: f32,
    /// The box as drawn.
    area: Area,
    /// The direction of reading and the axis across it.
    dir: [f32; 2],
}

impl Cell {
    fn new(g: PlacedGlyph) -> Option<Cell> {
        let up = unit(g.up)?;
        let em = g.up[0].hypot(g.up[1]);
        let end = [g.at[0] + g.along[0], g.at[1] + g.along[1]];
        if !(end[0].is_finite() && end[1].is_finite()) {
            return None;
        }
        let (dir, from, to, across);
        if g.vertical {
            dir = [-up[0], -up[1]];
            let side = [-up[1], up[0]];
            let base = dot(g.at, dir);
            (from, to) = (base - 0.88 * em, base + 0.12 * em);
            across = (dot(g.at, side) + dot(end, side)) / 2.0;
        } else {
            // Without a width (a combining accent), at right angles to its height.
            dir = unit(g.along).unwrap_or([-up[1], up[0]]);
            from = dot(g.at, dir);
            to = dot(end, dir);
            // At right angles to the line: the letters of a slanted font lean over.
            let mut over = [dir[1], -dir[0]];
            if dot(over, up) < 0.0 {
                over = [-over[0], -over[1]];
            }
            // Lines read downwards follow each other to the left, as in vertical writing.
            let down = dir[1] > 0.7;
            across = if down { 1.0 } else { -1.0 } * dot(g.at, over);
        }
        let mut area = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (p, k) in [(g.at, -BELOW), (g.at, ABOVE), (end, -BELOW), (end, ABOVE)] {
            let q = [p[0] + g.up[0] * k, p[1] + g.up[1] * k];
            area = union(area, [q[0], q[1], q[0], q[1]]);
        }
        Some(Cell {
            text: g.text,
            from,
            to,
            across,
            em,
            area,
            dir,
        })
    }

    fn rtl(&self) -> bool {
        self.text.chars().any(is_rtl)
    }
}

/// Whether `b` goes on `line`.
fn same_line(line: &[Cell], b: &Cell) -> bool {
    let Some(a) = line.last() else { return false };
    let em = a.em.max(b.em);
    if dot(a.dir, b.dir) < 0.98 || (a.across - b.across).abs() > 0.55 * em {
        return false;
    }
    let ahead = b.from - a.to;
    // Set in reading order, right-to-left text walks backwards: from the leftmost letter so
    // far, over the length of a word that is itself written from left to right.
    let written = |c: &&Cell| c.text.chars().any(char::is_alphanumeric);
    let backwards = b.rtl() || line.iter().rev().take(64).filter(written).any(Cell::rtl);
    if backwards && ahead < 0.0 {
        let edge = line.iter().map(|c| c.from).fold(f32::MAX, f32::min);
        let room = if b.rtl() { 3.0 } else { 15.0 };
        return b.from >= a.from || (edge - b.to).abs() < room * em;
    }
    ahead > -0.6 * em || b.from >= a.from - 0.05 * em
}

/// Glyphs that stand upright one below the other, each a line of its own to [`same_line`]:
/// vertical writing as programs draw it that place every glyph themselves.
fn stack(lines: Vec<Vec<Cell>>) -> Vec<Vec<Cell>> {
    fn bounds(line: &[Cell]) -> Area {
        let all = line.iter().map(|c| c.area).reduce(union);
        all.unwrap_or_default()
    }
    /// One ideograph wide: a character, or two digits side by side.
    fn stub(line: &[Cell]) -> bool {
        let (Some(a), Some(b)) = (line.first(), line.last()) else {
            return false;
        };
        a.dir[0] > 0.98 && line.len() <= 4 && b.to - a.from <= 1.35 * a.em
    }
    let below = |run: &[Vec<Cell>], b: &[Cell]| {
        let Some(a) = run.last() else { return false };
        let (ea, eb) = (a[0].em, b[0].em);
        let em = ea.max(eb);
        let (p, q) = (bounds(a), bounds(b));
        let off = ((p[0] + p[2]) - (q[0] + q[2])).abs() / 2.0;
        let turned = |l: &[Cell]| l[0].dir[1] > 0.98;
        if em > 1.34 * ea.min(eb) || off > 0.4 * em {
            return false;
        }
        match (stub(a), stub(b)) {
            (true, true) => {
                let step = ((q[1] + q[3]) - (p[1] + p[3])) / 2.0;
                // A long reading beside it pushes the characters of a word apart.
                let close = run.len() > 2 && {
                    let o = bounds(&run[run.len() - 2]);
                    p[1] - o[1] <= 1.12 * em
                };
                let most = if close { 2.1 } else { LOOSE };
                (0.6 * em..=most * em).contains(&step)
            }
            // Letters lying on their side between them.
            (true, false) if turned(b) => (-0.5 * em..=0.6 * em).contains(&(q[1] - p[3])),
            (false, true) if turned(a) => (-0.5 * em..=0.6 * em).contains(&(q[1] - p[3])),
            _ => false,
        }
    };
    // How many lines there are at each height.
    let mut rows: HashMap<i32, u32> = HashMap::new();
    for l in lines.iter().filter(|l| l[0].dir[0] > 0.98) {
        *rows.entry(l[0].across.round() as i32).or_default() += 1;
    }
    let level = |rows: &HashMap<i32, u32>, y: f32| -> u32 {
        let y = y.round() as i32;
        (y - 1..=y + 1).filter_map(|y| rows.get(&y)).sum()
    };
    let mut out: Vec<Vec<Cell>> = Vec::new();
    let mut finish = |mut run: Vec<Vec<Cell>>, notes: Vec<Vec<Cell>>| {
        let wide = run
            .iter()
            .filter(|l| stub(l) && l.iter().any(|c| c.text.chars().any(is_wide)))
            .count();
        // How far apart most of them are.
        let mut steps: Vec<f32> = run
            .windows(2)
            .map(|w| (bounds(&w[1])[1] - bounds(&w[0])[1]) / w[0][0].em)
            .collect();
        steps.sort_unstable_by(f32::total_cmp);
        let column = match steps.get(steps.len() / 2) {
            Some(s) if *s <= 1.12 => true,
            // Lines of one character each, unless they are the rows of a table.
            Some(_) => {
                run.len() > 3 && {
                    let beside =
                        |l: &&Vec<Cell>| l[0].dir[0] > 0.98 && level(&rows, l[0].across) > 1;
                    run.iter().filter(beside).count() * 2 < run.len()
                }
            }
            None => false,
        };
        if wide < 2 || !column {
            out.append(&mut run);
            out.extend(notes);
            return;
        }
        let mut one: Vec<Cell> = Vec::new();
        for l in run {
            if !stub(&l) {
                let across = one.last().map_or(l[0].across, |c| c.across);
                one.extend(l.into_iter().map(|c| Cell { across, ..c }));
                continue;
            }
            let (b, em) = (bounds(&l), l[0].em);
            let (x, y) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
            one.push(Cell {
                text: l.iter().map(|c| &*c.text).collect::<String>().into(),
                from: y - em / 2.0,
                to: y + em / 2.0,
                across: x,
                em,
                area: [x - em / 2.0, y - em / 2.0, x + em / 2.0, y + em / 2.0],
                dir: [0.0, 1.0],
            });
        }
        out.push(one);
        out.extend(if notes.is_empty() {
            notes
        } else {
            stack(notes)
        });
    };
    let mut run: Vec<Vec<Cell>> = Vec::new();
    // Readings and marks beside the column, told once the column is over.
    let mut notes: Vec<Vec<Cell>> = Vec::new();
    for l in lines {
        if let Some(a) = run.last() {
            if stub(a) && small(&l, a[0].em) && notes.len() < MAX_NOTES {
                notes.push(l);
                continue;
            }
            if !below(&run, &l) {
                finish(std::mem::take(&mut run), std::mem::take(&mut notes));
            }
        }
        run.push(l);
    }
    if !run.is_empty() {
        finish(run, notes);
    }
    out
}

/// The most a column of single characters is spaced, from one to the next, in ems.
const LOOSE: f32 = 1.7;

/// Most lines of small print a line of text goes on after.
const MAX_NOTES: usize = 200;

/// Set much smaller than text of `em`: the reading over a word, a mark beside it.
fn small(line: &[Cell], em: f32) -> bool {
    line.iter().all(|c| c.em <= 0.62 * em)
}

/// The line that goes on with `c` after the small print over or beside it.
fn resumed(lines: &[Vec<Cell>], c: &Cell) -> Option<usize> {
    let back = lines.iter().rev().take(4);
    let notes = back.take_while(|l| small(l, c.em)).count();
    let k = lines.len().checked_sub(notes + 1).filter(|_| notes > 0)?;
    let a = lines[k].last()?;
    let ahead = (c.from - a.to) / c.em;
    (same_line(&lines[k], c) && (-0.3..1.2).contains(&ahead)).then_some(k)
}

/// The lines of glyphs drawn in this order on a page of `size`.
pub fn assemble(glyphs: impl IntoIterator<Item = PlacedGlyph>, size: (f32, f32)) -> PageText {
    let page = |a: &Area| {
        [
            (a[0] / size.0).clamp(0.0, 1.0),
            (a[1] / size.1).clamp(0.0, 1.0),
            (a[2] / size.0).clamp(0.0, 1.0),
            (a[3] / size.1).clamp(0.0, 1.0),
        ]
    };
    let mut lines: Vec<Vec<Cell>> = Vec::new();
    let mut seen = Seen::default();
    for g in glyphs {
        if g.text.chars().all(|c| c.is_control()) {
            continue;
        }
        let Some(c) = Cell::new(g) else { continue };
        // Off the page: marks for the printer, text parked aside.
        let mid = [(c.area[0] + c.area[2]) / 2.0, (c.area[1] + c.area[3]) / 2.0];
        if !(0.0..=size.0).contains(&mid[0]) || !(0.0..=size.1).contains(&mid[1]) || seen.again(&c)
        {
            continue;
        }
        match lines.last_mut() {
            Some(l) if same_line(l, &c) => l.push(c),
            _ => match resumed(&lines, &c) {
                Some(k) => lines[k].push(c),
                None => lines.push(vec![c]),
            },
        }
    }
    let lines: Vec<Row> = stack(lines).into_iter().filter_map(Row::new).collect();
    let wraps = wrapping(&lines, size.0);
    let mut out = PageText::default();
    for (row, wraps) in lines.iter().zip(wraps) {
        out.push_line(
            row.flow,
            wraps,
            row.chars.iter().map(|(c, a)| (*c, page(a))),
        );
    }
    out
}

/// [`assemble`] for lines that are known already, as drawn on a page of `size`: only which of
/// them wrap is found out.
pub fn paragraphs(
    lines: impl IntoIterator<Item = (Flow, Vec<(char, Area)>)>,
    size: (f32, f32),
) -> PageText {
    let rows: Vec<Row> = lines
        .into_iter()
        .filter_map(|(flow, chars)| Row::known(flow, chars))
        .collect();
    let wraps = wrapping(&rows, size.0);
    let mut out = PageText::default();
    for (row, wraps) in rows.into_iter().zip(wraps) {
        let chars = row.chars.into_iter().map(|(c, a)| {
            let (w, h) = size;
            (c, [a[0] / w, a[1] / h, a[2] / w, a[3] / h])
        });
        out.push_line(row.flow, wraps, chars);
    }
    out
}

/// Glyphs near one spot: what they are and where exactly.
type Near = Vec<(Box<str>, [f32; 2])>;

/// Finds the glyphs drawn twice at the same spot: made bold, or filled and outlined.
#[derive(Default)]
struct Seen(HashMap<(i32, i32), Near>);

impl Seen {
    fn again(&mut self, c: &Cell) -> bool {
        const GRID: f32 = 2.0;
        if c.text.trim().is_empty() {
            return false;
        }
        let p = [c.area[0], c.area[1]];
        let near = 0.1 * c.em;
        let key = |v: f32| (v / GRID).floor() as i32;
        for x in key(p[0] - near)..=key(p[0] + near) {
            for y in key(p[1] - near)..=key(p[1] + near) {
                if self.0.get(&(x, y)).is_some_and(|v| {
                    v.iter().any(|(t, q)| {
                        *t == c.text && (p[0] - q[0]).abs() < near && (p[1] - q[1]).abs() < near
                    })
                }) {
                    return true;
                }
            }
        }
        self.0
            .entry((key(p[0]), key(p[1])))
            .or_default()
            .push((c.text.clone(), p));
        false
    }
}

/// A finished line and what is needed to tell whether it wraps.
struct Row {
    flow: Flow,
    chars: Vec<(char, Area)>,
    dir: [f32; 2],
    from: f32,
    to: f32,
    across: f32,
    em: f32,
    /// Width of the first word.
    word: f32,
}

impl Row {
    fn known(flow: Flow, chars: Vec<(char, Area)>) -> Option<Row> {
        let area = chars.iter().map(|c| c.1).reduce(union)?;
        // Along the line and across it, as [`Cell`] measures them.
        let (dir, from, to, across, em) = match flow {
            Flow::Right | Flow::Left => ([1.0, 0.0], area[0], area[2], area[3], area[3] - area[1]),
            Flow::Down => ([0.0, 1.0], area[1], area[3], area[0], area[2] - area[0]),
            Flow::Up => ([0.0, -1.0], -area[3], -area[1], area[2], area[2] - area[0]),
        };
        let long = |a: Area| {
            if dir[0] > 0.0 {
                a[2] - a[0]
            } else {
                a[3] - a[1]
            }
        };
        let word = chars
            .iter()
            .enumerate()
            .take_while(|(i, c)| *i == 0 || !(c.0.is_whitespace() || is_wide(c.0)) || clings(c.0))
            .map(|(_, c)| long(c.1))
            .sum();
        Some(Row {
            flow,
            chars,
            dir,
            from,
            to,
            across,
            em: em.max(1e-3),
            word,
        })
    }

    fn new(mut cells: Vec<Cell>) -> Option<Row> {
        let rtl = cells.iter().filter(|c| c.rtl()).count();
        let ltr = cells
            .iter()
            .filter(|c| c.text.chars().any(|c| c.is_alphabetic() && !is_rtl(c)))
            .count();
        let backwards = rtl > ltr;
        if rtl > 0 {
            order(&mut cells, backwards);
        }
        let gap = |a: &Cell, b: &Cell| (b.from - a.to).max(a.from - b.to);
        // Letters may be spaced out on purpose: measure from what is usual on this line.
        let mut gaps: Vec<f32> = cells
            .windows(2)
            .map(|w| gap(&w[0], &w[1]) / w[0].em.max(w[1].em))
            .collect();
        gaps.sort_unstable_by(f32::total_cmp);
        let usual = gaps.get(gaps.len() / 2).copied().unwrap_or(0.0).max(0.0);
        let even = gaps
            .iter()
            .filter(|g| (*g - usual).abs() < 0.35 * usual)
            .count();
        // Further apart than this, they are the numbers along an axis.
        let usual = if usual < 0.8 && gaps.len() >= 5 && even * 3 >= gaps.len() * 2 {
            usual
        } else {
            0.0
        };

        let mut chars: Vec<(char, Area)> = Vec::new();
        for (i, c) in cells.iter().enumerate() {
            if let Some(a) = i.checked_sub(1).map(|i| &cells[i])
                && let (Some(x), Some(y)) = (a.text.chars().next_back(), c.text.chars().next())
                && !x.is_whitespace()
                && !y.is_whitespace()
            {
                let em = a.em.max(c.em);
                let apart = gap(a, c) / em;
                let least = match (is_wide(x), is_wide(y)) {
                    (true, true) => 0.6,
                    (false, false) => 0.17,
                    _ => 0.35,
                };
                if apart > 1.5 + usual {
                    chars.push(('\t', between(&a.area, &c.area)));
                } else if apart > least + usual {
                    chars.push((' ', between(&a.area, &c.area)));
                }
            }
            split(c, &mut chars);
        }
        while chars.last().is_some_and(|c| c.0.is_whitespace()) {
            chars.pop();
        }
        let blank = chars.iter().take_while(|c| c.0.is_whitespace()).count();
        chars.drain(..blank);
        if chars.is_empty() {
            return None;
        }

        let inked = || cells.iter().filter(|c| !c.text.trim().is_empty());
        let from = inked().map(|c| c.from).fold(f32::MAX, f32::min);
        let to = inked().map(|c| c.to).fold(f32::MIN, f32::max);
        let first: Vec<&Cell> = cells
            .iter()
            .skip_while(|c| c.text.trim().is_empty())
            .collect();
        let mut end = first.first()?;
        for c in &first[1..] {
            let (x, y) = (end.text.chars().next_back()?, c.text.chars().next()?);
            let apart = (is_wide(x) || is_wide(y)) && !clings(y);
            if y.is_whitespace() || apart || gap(end, c) > 0.17 * c.em {
                break;
            }
            end = c;
        }
        let word = (end.to - first[0].from).max(first[0].to - end.from);
        let big = cells
            .iter()
            .max_by(|a, b| a.em.total_cmp(&b.em))
            .unwrap_or(first[0]);
        let dir = big.dir;
        let flow = if dir[1].abs() > dir[0].abs() {
            if dir[1] > 0.0 { Flow::Down } else { Flow::Up }
        } else if backwards != (dir[0] < 0.0) {
            Flow::Left
        } else {
            Flow::Right
        };
        Some(Row {
            flow,
            chars,
            dir,
            from,
            to,
            across: big.across,
            em: big.em,
            word,
        })
    }
}

/// Puts a line with right-to-left letters that was drawn from left to right in the order it is
/// read.
fn order(cells: &mut [Cell], backwards: bool) {
    let ahead = cells.windows(2).filter(|w| w[1].from > w[0].from).count();
    if ahead * 2 < cells.len() {
        // Already in reading order.
        return;
    }
    let turn = |cells: &mut [Cell], which: fn(&Cell) -> bool| {
        let mut i = 0;
        while i < cells.len() {
            if !which(&cells[i]) {
                i += 1;
                continue;
            }
            // Through the spaces and punctuation between two such words.
            let mut end = i + 1;
            for (k, c) in cells.iter().enumerate().skip(i + 1) {
                if which(c) {
                    end = k + 1;
                } else if c.text.chars().any(char::is_alphanumeric) {
                    break;
                }
            }
            cells[i..end].reverse();
            i = end;
        }
    };
    if backwards {
        cells.reverse();
        turn(cells, |c| c.text.chars().any(is_ltr));
    } else {
        turn(cells, Cell::rtl);
    }
}

/// The room between two neighbours.
pub(crate) fn between(a: &Area, b: &Area) -> Area {
    if a[2] <= b[0] {
        [a[2], a[1].max(b[1]), b[0], a[3].min(b[3])]
    } else if b[2] <= a[0] {
        [b[2], a[1].max(b[1]), a[0], a[3].min(b[3])]
    } else if a[3] <= b[1] {
        [a[0].max(b[0]), a[3], a[2].min(b[2]), b[1]]
    } else if b[3] <= a[1] {
        [a[0].max(b[0]), b[3], a[2].min(b[2]), a[1]]
    } else {
        [a[2], a[1], a[2], a[3]]
    }
}

/// The characters of a cell, each with its share of it.
fn split(c: &Cell, out: &mut Vec<(char, Area)>) {
    let mut one = |ch: char, a: Area| {
        // Ligatures drawn as one letter are read as several.
        let parts: &[char] = match ch {
            'ﬀ' => &['f', 'f'],
            'ﬁ' => &['f', 'i'],
            'ﬂ' => &['f', 'l'],
            'ﬃ' => &['f', 'f', 'i'],
            'ﬄ' => &['f', 'f', 'l'],
            'ﬅ' | 'ﬆ' => &['s', 't'],
            '\u{a0}' | '\u{2002}'..='\u{200a}' | '\u{202f}' => &[' '],
            c if c.is_control() || matches!(c, '\u{200b}' | '\u{feff}') => &[],
            _ => {
                out.push((ch, a));
                return;
            }
        };
        for (i, p) in parts.iter().enumerate() {
            out.push((*p, share(a, c.dir, i, parts.len())));
        }
    };
    let n = c.text.chars().count();
    for (i, ch) in c.text.chars().enumerate() {
        one(ch, share(c.area, c.dir, i, n));
    }
}

/// The letters of a word that fills `area`, each with its share of it.
pub(crate) fn spread(word: &str, area: Area, flow: Flow) -> Vec<(char, Area)> {
    let cell = Cell {
        text: word.into(),
        from: 0.0,
        to: 0.0,
        across: 0.0,
        em: 0.0,
        area,
        dir: match flow {
            Flow::Right => [1.0, 0.0],
            Flow::Left => [-1.0, 0.0],
            Flow::Down => [0.0, 1.0],
            Flow::Up => [0.0, -1.0],
        },
    };
    let mut out = Vec::new();
    split(&cell, &mut out);
    out
}

/// Part `i` of `n` of a box, in reading direction.
fn share(a: Area, dir: [f32; 2], i: usize, n: usize) -> Area {
    if n < 2 {
        return a;
    }
    let (w, h) = ((a[2] - a[0]) / n as f32, (a[3] - a[1]) / n as f32);
    let i = i as f32;
    if dir[1].abs() > dir[0].abs() {
        let i = if dir[1] > 0.0 { i } else { n as f32 - 1.0 - i };
        [a[0], a[1] + h * i, a[2], a[1] + h * (i + 1.0)]
    } else {
        let i = if dir[0] > 0.0 { i } else { n as f32 - 1.0 - i };
        [a[0] + w * i, a[1], a[0] + w * (i + 1.0), a[3]]
    }
}

/// Whether a line starts an item of a list: a bullet, or a number and a dot.
fn listed(r: &Row) -> bool {
    let mut c = r.chars.iter().map(|c| c.0).skip_while(|c| *c == ' ');
    let Some(first) = c.next() else { return false };
    let then = c.next();
    match first {
        // The last ones are what symbol fonts are mapped to.
        '•'
        | '◦'
        | '▪'
        | '■'
        | '□'
        | '‣'
        | '●'
        | '○'
        | '◆'
        | '◇'
        | '➢'
        | '✓'
        | '✔'
        | '·'
        | '\u{f000}'..='\u{f0ff}' => true,
        '-' | '–' | '—' | '*' => then == Some(' '),
        '0'..='9' => {
            let mut rest = then.into_iter().chain(c).skip_while(char::is_ascii_digit);
            matches!(rest.next(), Some('.' | ')' | '、' | '．'))
                && rest.next().is_some_and(|c| c == ' ' || is_wide(c))
        }
        _ => false,
    }
}

/// Which lines end only because the column does.
fn wrapping(rows: &[Row], width: f32) -> Vec<bool> {
    /// Beyond this, a page is a plan or a table, not paragraphs.
    const MOST: usize = 3000;
    let mut out = vec![false; rows.len()];
    if rows.len() > MOST {
        return out;
    }
    let ends = |r: &Row| {
        if r.flow == Flow::Left {
            (-r.to, -r.from)
        } else {
            (r.from, r.to)
        }
    };
    for (i, w) in rows.windows(2).enumerate() {
        let (a, b) = (&w[0], &w[1]);
        let em = a.em;
        let alike = |r: &Row| {
            r.flow == a.flow && dot(r.dir, a.dir) > 0.98 && (0.85..=1.18).contains(&(r.em / em))
        };
        let step = b.across - a.across;
        let step = if matches!(a.flow, Flow::Down) {
            -step
        } else {
            step
        };
        // The rows of a table end where the table does.
        let table = |r: &Row| r.chars.iter().any(|c| c.0 == '\t');
        if !alike(b) || !(0.8 * em..=2.6 * em).contains(&step) || table(a) || table(b) || listed(b)
        {
            continue;
        }
        let ((left, right), (next, _)) = (ends(a), ends(b));
        // How far the lines of this column reach, and how many reach that far.
        let column = |r: &&Row| alike(r) && (ends(r).0 - left).abs() < 4.0 * em;
        let far = rows
            .iter()
            .filter(column)
            .map(|r| ends(r).1)
            .fold(f32::MIN, f32::max);
        let full = rows
            .iter()
            .filter(column)
            .filter(|r| ends(r).1 > far - 3.0 * em)
            .count();
        // A paragraph of two lines, alone on its page: its first line fills the space between
        // two equal margins.
        let filled = a.dir[1] == 0.0
            && right - left > 12.0 * em
            && (width - a.to - a.from.min(b.from)).abs() < 1.1 * em
            && (-2.6 * em..=0.3 * em).contains(&(next - left));
        if full < 3 && !filled || right + 0.2 * em + b.word < far - 0.1 * em {
            continue;
        }
        // A new paragraph starts further in than the line after it; the lines of a list item
        // stay in.
        let inset = next - left > 0.8 * em
            && rows
                .get(i + 2)
                .is_none_or(|c| !alike(c) || next - ends(c).0 > 0.8 * em);
        out[i] = !inset;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_alone_on_the_last_line_ends_the_paragraph() {
        let mut t = PageText::default();
        let row = |t: &mut PageText, y: f32, s: &str, wraps| {
            let cells = s.chars().map(|c| (c, 0.0, 1.0));
            t.push_row(false, wraps, (y, y + 1.0), cells, (10.0, 10.0));
        };
        row(&mut t, 0.0, "a", true);
        row(&mut t, 1.0, "", true);
        assert_eq!(t.chars, ['a', WRAP]);
        row(&mut t, 2.0, "", false);
        row(&mut t, 3.0, "b", false);
        assert_eq!(t.chars, ['a', BREAK, 'b', BREAK]);
    }

    /// Glyphs half an em wide (an em for ideographs) from `x` on.
    fn word(s: &str, x: f32, y: f32, em: f32) -> Vec<PlacedGlyph> {
        let mut at = x;
        s.chars()
            .map(|c| {
                let w = if is_wide(c) { em } else { em / 2.0 };
                let g = PlacedGlyph {
                    text: c.to_string().into(),
                    at: [at, y],
                    along: [w, 0.0],
                    up: [0.0, -em],
                    vertical: false,
                };
                at += w;
                g
            })
            .collect()
    }

    fn text(t: &PageText) -> String {
        t.chars.iter().collect()
    }

    #[test]
    fn spaces_nobody_drew() {
        let mut g = word("Hello", 10.0, 20.0, 10.0);
        g.extend(word("world", 38.0, 20.0, 10.0));
        g.extend(word("12", 120.0, 20.0, 10.0));
        let t = assemble(g, (200.0, 100.0));
        assert_eq!(text(&t), "Hello world\t12\n");
        assert_eq!(t.lines[0].flow, Flow::Right);
        assert!((t.areas[0][0] - 0.05).abs() < 1e-5);
        assert!((t.areas[0][3] - 0.22).abs() < 1e-5);
    }

    #[test]
    fn slanted_letters_stay_on_their_line() {
        // Italics made by leaning an upright font over.
        let lean = |mut g: Vec<PlacedGlyph>| {
            for g in &mut g {
                g.up[0] = -g.up[1] * 0.35;
            }
            g
        };
        let mut g = word("see", 300.0, 20.0, 10.0);
        g.extend(lean(word("page", 318.0, 20.0, 10.0)));
        g.extend(word("9", 341.0, 20.0, 10.0));
        g.extend(lean(word("notes", 300.0, 35.0, 10.0)));
        assert_eq!(text(&assemble(g, (400.0, 100.0))), "see page 9\nnotes\n");
    }

    #[test]
    fn spaced_out_letters_stay_a_word() {
        let g: Vec<_> = "CHAPTER"
            .chars()
            .enumerate()
            .flat_map(|(i, c)| word(&c.to_string(), 10.0 + i as f32 * 8.0, 20.0, 10.0))
            .collect();
        assert_eq!(text(&assemble(g, (200.0, 100.0))), "CHAPTER\n");
    }

    #[test]
    fn upright_glyphs_one_below_the_other() {
        // Two columns, the right one first, with two digits side by side and letters lying on
        // their side.
        let mut g = Vec::new();
        for (i, s) in ["昭", "和", "12", "年"].iter().enumerate() {
            g.extend(word(s, 80.0, 20.0 + 10.0 * i as f32, 10.0));
        }
        for (i, c) in "ab".chars().enumerate() {
            g.push(PlacedGlyph {
                text: c.to_string().into(),
                at: [82.0, 52.0 + 5.0 * i as f32],
                along: [0.0, 5.0],
                up: [10.0, 0.0],
                vertical: false,
            });
        }
        g.extend(word("春", 80.0, 71.0, 10.0));
        g.extend(word("夏", 60.0, 20.0, 10.0));
        g.extend(word("秋", 60.0, 30.0, 10.0));
        g.extend(word("冬", 60.0, 40.0, 10.0));
        let t = assemble(g, (100.0, 100.0));
        assert_eq!(text(&t), "昭和12年ab春\n夏秋冬\n");
        assert!(t.lines.iter().all(|l| l.flow == Flow::Down));
        // Spaced like lines; the rows of a table, one character each, stay rows.
        let mut g = Vec::new();
        for (i, s) in ["年", "次", "报", "告"].iter().enumerate() {
            g.extend(word(s, 10.0, 20.0 + 15.0 * i as f32, 10.0));
        }
        assert_eq!(text(&assemble(g.clone(), (100.0, 100.0))), "年次报告\n");
        for i in 0..4 {
            g.extend(word("12", 60.0, 20.0 + 15.0 * i as f32, 10.0));
        }
        assert_eq!(assemble(g, (100.0, 100.0)).lines.len(), 8);
    }

    #[test]
    fn readings_do_not_break_the_line() {
        // Across: the reading above the word, drawn right after it.
        let mut g = word("漢字", 10.0, 30.0, 10.0);
        g.extend(word("かんじ", 12.0, 20.0, 5.0));
        g.extend(word("の本", 30.0, 30.0, 10.0));
        assert_eq!(text(&assemble(g, (200.0, 100.0))), "漢字の本\nかんじ\n");
        // Down, each glyph placed by itself.
        let mut g = Vec::new();
        for (i, c) in ["漢", "字"].iter().enumerate() {
            g.extend(word(c, 80.0, 20.0 + 10.0 * i as f32, 10.0));
        }
        for (i, c) in ["か", "ん", "じ"].iter().enumerate() {
            g.extend(word(c, 91.0, 16.0 + 5.0 * i as f32, 5.0));
        }
        for (i, c) in ["の", "本"].iter().enumerate() {
            g.extend(word(c, 80.0, 40.0 + 10.0 * i as f32, 10.0));
        }
        assert_eq!(text(&assemble(g, (100.0, 100.0))), "漢字の本\nかんじ\n");
    }

    #[test]
    fn drawn_twice_is_read_once() {
        let mut g = word("bold", 10.0, 20.0, 10.0);
        g.extend(word("bold", 10.3, 20.0, 10.0));
        g.extend(word("ball", 40.0, 20.0, 10.0));
        assert_eq!(text(&assemble(g, (200.0, 100.0))), "bold ball\n");
    }

    #[test]
    fn paragraphs_and_wrapping() {
        let lines = [
            "    first line reaches the end",
            "second line reaches the end too",
            "third one reaches the edge also",
            "short",
            "    another paragraph that wraps",
            "here",
        ];
        let g: Vec<_> = lines
            .iter()
            .enumerate()
            .flat_map(|(i, l)| word(l, 10.0, 20.0 + i as f32 * 14.0, 10.0))
            .collect();
        assert_eq!(
            text(&assemble(g, (300.0, 300.0))),
            "first line reaches the end\rsecond line reaches the end too\r\
             third one reaches the edge also\rshort\n\
             another paragraph that wraps\rhere\n"
        );
    }

    #[test]
    fn two_lines_between_equal_margins() {
        let at = |s: &str, y: f32| word(s, 20.0, y, 10.0);
        let mut g = at("a line that is as wide as the text", 20.0);
        g.extend(at("and what is left", 34.0));
        assert!(text(&assemble(g.clone(), (210.0, 300.0))).contains('\r'));
        // The same lines on wider paper are two lines.
        assert!(!text(&assemble(g, (300.0, 300.0))).contains('\r'));
    }

    #[test]
    fn items_of_a_list_stay_apart() {
        let lines = [
            "• one item of the list",
            "• and one more of them",
            "• the third of the four",
            "3. numbered like this one",
            "3.5 is only a number here",
        ];
        let g: Vec<_> = lines
            .iter()
            .enumerate()
            .flat_map(|(i, l)| word(l, 10.0, 20.0 + i as f32 * 14.0, 10.0))
            .collect();
        assert_eq!(
            text(&assemble(g, (300.0, 300.0))),
            "• one item of the list\n• and one more of them\n• the third of the four\n\
             3. numbered like this one\r3.5 is only a number here\n"
        );
    }

    #[test]
    fn a_list_of_names_does_not_wrap() {
        let g: Vec<_> = ["Anna Karenina", "Bob", "Charlie Chaplin", "Dan"]
            .iter()
            .enumerate()
            .flat_map(|(i, l)| word(l, 10.0, 20.0 + i as f32 * 14.0, 10.0))
            .collect();
        let t = assemble(g, (300.0, 300.0));
        assert!(!t.chars.contains(&WRAP), "{:?}", text(&t));
    }

    /// Hebrew drawn from left to right, with a number in it.
    #[test]
    fn numbers_inside_right_to_left() {
        // "אבג 12 דה" set in reading order: letters walk left, the number walks right.
        let mut g = Vec::new();
        for (c, x) in [
            ('א', 80.0),
            ('ב', 75.0),
            ('ג', 70.0),
            (' ', 65.0),
            ('1', 55.0),
            ('2', 60.0),
            (' ', 50.0),
            ('ד', 45.0),
            ('ה', 40.0),
        ] {
            g.extend(word(&c.to_string(), x, 20.0, 10.0));
        }
        let t = assemble(g, (200.0, 100.0));
        assert_eq!(text(&t), "אבג 12 דה\n");
        assert_eq!(t.lines[0].flow, Flow::Left);
    }

    #[test]
    fn right_to_left() {
        let g = word("42 םולש", 10.0, 20.0, 10.0);
        let t = assemble(g, (200.0, 100.0));
        assert_eq!(text(&t), "שלום 42\n");
        assert_eq!(t.lines[0].flow, Flow::Left);
    }

    #[test]
    fn vertical_columns() {
        let column = |s: &str, x: f32| {
            s.chars()
                .enumerate()
                .map(move |(i, c)| PlacedGlyph {
                    text: c.to_string().into(),
                    at: [x, 20.0 + i as f32 * 10.0],
                    along: [10.0, 0.0],
                    up: [0.0, -10.0],
                    vertical: true,
                })
                .collect::<Vec<_>>()
        };
        let mut g = column("春眠不觉晓", 80.0);
        g.extend(column("处处闻啼鸟", 60.0));
        let t = assemble(g, (100.0, 100.0));
        assert_eq!(text(&t), "春眠不觉晓\n处处闻啼鸟\n");
        assert_eq!(t.lines[1].flow, Flow::Down);
    }

    #[test]
    fn ligatures_are_letters() {
        let g = word("ﬁn", 10.0, 20.0, 10.0);
        let t = assemble(g, (200.0, 100.0));
        assert_eq!(text(&t), "fin\n");
        assert!(t.areas[0][2] <= t.areas[1][0] + 1e-6);
    }
}
