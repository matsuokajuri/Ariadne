//! Text boxes: paragraphs of styled runs laid out in a box (word wrap, alignment, vertical
//! anchoring), with the drawing stack's fonts.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use kurbo::{Affine, Rect};
use specular_vector::fonts::{Face, Fonts};
use specular_vector::scene::FontSpec;

use crate::Rgba;

/// Horizontal alignment of a paragraph's lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HAlign {
    #[default]
    Left,
    Centre,
    Right,
    /// Lines but the last stretched to the box width.
    Justify,
}

/// Where the laid-out text sits in its box vertically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VAlign {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// A run of text in one style.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    /// Family name as the document gives it ("Calibri", "Liberation Sans").
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// Em size, points.
    pub size: f64,
    pub color: Rgba,
    pub underline: bool,
    pub strike: bool,
    /// Extra space after each character, points.
    pub letter_spacing: f64,
    /// How far above the line it sits, points (raised or lowered text).
    pub rise: f64,
}

impl Run {
    pub fn new(text: impl Into<String>, family: impl Into<String>, size: f64) -> Run {
        Run {
            text: text.into(),
            family: family.into(),
            bold: false,
            italic: false,
            size,
            color: [0, 0, 0, 255],
            underline: false,
            strike: false,
            letter_spacing: 0.0,
            rise: 0.0,
        }
    }
}

/// A paragraph: runs laid out together, broken into lines at the box width.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Paragraph {
    pub runs: Vec<Run>,
    pub align: HAlign,
    /// Line height as a multiple of the font's (ascent − descent); 0 means 1.
    pub line_spacing: f64,
    /// Fixed line height in points (overrides `line_spacing` when set).
    pub line_height: Option<f64>,
    pub space_before: f64,
    pub space_after: f64,
    /// Left and right indents, points; first-line indent relative to the left one.
    pub indent_left: f64,
    pub indent_right: f64,
    pub indent_first: f64,
    /// Bullet text drawn before the first line (in the first run's style).
    pub bullet: Option<String>,
}

/// A box of text. Box space: origin at the box's top left, x right, y down, points;
/// `transform` maps it to the page (rotation, flips).
#[derive(Debug, Clone, PartialEq)]
pub struct TextBlock {
    pub transform: Affine,
    pub width: f64,
    pub height: f64,
    /// Break lines at the box width (else only at line breaks).
    pub wrap: bool,
    pub valign: VAlign,
    pub paragraphs: Vec<Paragraph>,
    /// Text set down the page, lines from right to left: ideographs stand upright, other
    /// letters lie on their side.
    pub vertical: bool,
}

impl TextBlock {
    pub fn new(transform: Affine, width: f64, height: f64) -> TextBlock {
        TextBlock {
            transform,
            width,
            height,
            wrap: true,
            valign: VAlign::Top,
            paragraphs: Vec::new(),
            vertical: false,
        }
    }

    /// No visible characters.
    pub fn is_empty(&self) -> bool {
        self.paragraphs
            .iter()
            .all(|p| p.runs.iter().all(|r| r.text.trim().is_empty()))
    }

    /// The room its lines take, box space; `None` without visible characters.
    pub fn extent(&self) -> Option<Rect> {
        if self.is_empty() {
            return None;
        }
        if self.vertical {
            let r = lay(&along(self)).2?;
            return Some(Rect::new(self.width - r.y1, r.x0, self.width - r.y0, r.x1));
        }
        lay(self).2
    }
}

/// The face for a family name and style: installed, else a metric twin, else a generic of
/// the same kind (serif, monospace, sans), else the bundled default. Cached per process.
pub fn face(family: &str, bold: bool, italic: bool) -> Arc<Face> {
    type Cache = Mutex<HashMap<(String, bool, bool), Arc<Face>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let key = (family.to_ascii_lowercase(), bold, italic);
    let cache = CACHE.get_or_init(Default::default);
    if let Ok(c) = cache.lock()
        && let Some(f) = c.get(&key)
    {
        return f.clone();
    }
    let fonts = Fonts::shared();
    let f = resolve(&fonts, family, bold, italic);
    if let Ok(mut c) = cache.lock() {
        if c.len() > 4096 {
            c.clear();
        }
        c.insert(key, f.clone());
    }
    f
}

fn resolve(fonts: &Fonts, family: &str, bold: bool, italic: bool) -> Arc<Face> {
    let spec = FontSpec::default();
    let family = family.trim().trim_matches(['\'', '"']);
    if !family.is_empty() {
        let r = fonts.resolve(&spec, Some(family), bold, italic);
        if !r.substituted {
            return r.face;
        }
    }
    let lower = family.to_ascii_lowercase();
    let generic = if lower.contains("mono")
        || lower.contains("courier")
        || lower.contains("consol")
        || lower.contains("typewriter")
    {
        "Courier New"
    } else if (lower.contains("times")
        || lower.contains("serif")
        || lower.contains("roman")
        || lower.contains("georgia")
        || lower.contains("cambria")
        || lower.contains("garamond")
        || lower.contains("bookman")
        || lower.contains("book antiqua"))
        && !lower.contains("sans")
    {
        "Times New Roman"
    } else {
        "Arial"
    };
    fonts.resolve(&spec, Some(generic), bold, italic).face
}

/// A letter's outline and how far it moves the pen, in ems: its origin on the baseline, y
/// down. Letters `family` does not have come from another font, as in text boxes.
pub fn outline(family: &str, bold: bool, italic: bool, c: char) -> Option<(kurbo::BezPath, f64)> {
    let mut f = face(family, bold, italic);
    if !f.has(c)
        && !c.is_whitespace()
        && let Some(other) = Fonts::shared().fallback_styled(&f, c, bold, italic)
    {
        f = other;
    }
    let g = f.glyph(c)?;
    let k = 1.0 / f64::from(f.units_per_em.max(1.0));
    let slant = if f.fake_italic { 0.2 * k } else { 0.0 };
    let m = Affine::new([k, 0.0, slant, -k, 0.0, 0.0]);
    Some((m * &g.path, f64::from(g.advance) * k))
}

/// One glyph placed in box space.
pub(crate) struct Placed {
    pub face: Arc<Face>,
    /// The text's character, and the one whose shape is drawn for it.
    pub c: char,
    pub shape: char,
    /// Baseline origin, box space.
    pub x: f64,
    pub y: f64,
    /// Font units → points.
    pub scale: f64,
    pub color: Rgba,
    /// How far the pen moves on, and the em size: points.
    pub advance: f64,
    pub size: f64,
    /// Turned a quarter counter-clockwise about its origin: upright in a column.
    pub turned: bool,
}

/// A decoration line (underline, strike-through), box space.
pub(crate) struct Line {
    pub x0: f64,
    pub x1: f64,
    pub y: f64,
    pub thickness: f64,
    pub color: Rgba,
}

/// A glyph of a paragraph before line breaking.
struct G {
    face: Arc<Face>,
    c: char,
    adv: f64,
    scale: f64,
    asc: f64,
    desc: f64,
    color: Rgba,
    underline: bool,
    strike: bool,
    size: f64,
    rise: f64,
    /// A break opportunity after this glyph (space, hyphen).
    brk: bool,
    space: bool,
    newline: bool,
}

/// Most glyphs laid out per text box.
const MAX_GLYPHS: usize = 200_000;

fn glyphs_of(p: &Paragraph, out: &mut Vec<G>) {
    let fonts = Fonts::shared();
    let mut runs: Vec<Run> = Vec::new();
    if let Some(b) = &p.bullet
        && let Some(first) = p.runs.first()
    {
        let mut r = first.clone();
        r.text = format!("{b}\u{2002}");
        r.underline = false;
        r.strike = false;
        runs.push(r);
    }
    runs.extend(p.runs.iter().cloned());
    for r in &runs {
        if !(r.size.is_finite() && r.size > 0.0) {
            continue;
        }
        let base = face(&r.family, r.bold, r.italic);
        for c in r.text.chars() {
            if out.len() >= MAX_GLYPHS {
                return;
            }
            let newline = matches!(c, '\n' | '\u{2028}' | '\u{b}');
            let tab = c == '\t';
            let c = match c {
                '\t' => ' ',
                '\r' => continue,
                '\u{a0}' => ' ',
                c => c,
            };
            let mut f = base.clone();
            if !newline
                && !c.is_whitespace()
                && !f.has(c)
                && let Some(fb) = fonts.fallback_styled(&f, c, r.bold, r.italic)
            {
                f = fb;
            }
            let scale = r.size / f64::from(f.units_per_em.max(1.0));
            let adv = if newline {
                0.0
            } else {
                f.glyph(c)
                    .map_or(f64::from(f.units_per_em) * 0.5, |g| f64::from(g.advance))
                    * scale
                    + r.letter_spacing
            };
            let space = c == ' ';
            out.push(G {
                asc: f64::from(f.ascent) * scale + r.rise,
                desc: f64::from(f.descent) * scale + r.rise,
                face: f,
                c,
                adv: if tab { adv * 4.0 } else { adv },
                scale,
                color: r.color,
                underline: r.underline,
                strike: r.strike,
                size: r.size,
                rise: r.rise,
                brk: space || c == '-' || c == '\u{200b}' || is_cjk(c),
                space,
                newline,
            });
        }
    }
}

/// Marks that do not begin a line, and those that do not end one.
fn clings(before: char, after: char) -> bool {
    const TO_THE_LEFT: &str =
        "、。，．：；！？）］｝〕〉》」』】〙〗ー々…‥・ァィゥェォッャュョヮヵヶ,.:;!?)]}%’”";
    const TO_THE_RIGHT: &str = "（［｛〔〈《「『【〘〖([{‘“";
    TO_THE_LEFT.contains(after) || TO_THE_RIGHT.contains(before)
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff00..=0xffef)
}

/// Punctuation standing upright in a column has its own form.
pub fn standing(c: char) -> char {
    match c {
        '，' => '\u{FE10}',
        '、' => '\u{FE11}',
        '。' => '\u{FE12}',
        '：' => '\u{FE13}',
        '；' => '\u{FE14}',
        '！' => '\u{FE15}',
        '？' => '\u{FE16}',
        '…' => '\u{FE19}',
        '—' => '\u{FE31}',
        '–' => '\u{FE32}',
        '（' => '\u{FE35}',
        '）' => '\u{FE36}',
        '｛' => '\u{FE37}',
        '｝' => '\u{FE38}',
        '〔' => '\u{FE39}',
        '〕' => '\u{FE3A}',
        '【' => '\u{FE3B}',
        '】' => '\u{FE3C}',
        '《' => '\u{FE3D}',
        '》' => '\u{FE3E}',
        '〈' => '\u{FE3F}',
        '〉' => '\u{FE40}',
        '「' => '\u{FE41}',
        '」' => '\u{FE42}',
        '『' => '\u{FE43}',
        '』' => '\u{FE44}',
        c => c,
    }
}

/// Lays `t` out: glyphs and decoration lines in box space.
///
/// A vertical block is laid out as lines of its height, then turned a quarter clockwise:
/// use [`frame`] for the space its glyphs are in.
pub(crate) fn layout(t: &TextBlock) -> (Vec<Placed>, Vec<Line>) {
    if !t.vertical {
        let (glyphs, lines, _) = lay(t);
        return (glyphs, lines);
    }
    let (mut glyphs, lines, _) = lay(&along(t));
    let fonts = Fonts::shared();
    for g in &mut glyphs {
        let v = standing(g.c);
        if v != g.c {
            let f = if g.face.has(v) {
                Some(g.face.clone())
            } else {
                fonts.fallback_styled(&g.face, v, false, false)
            };
            match f {
                Some(f) => {
                    g.scale = g.size / f64::from(f.units_per_em.max(1.0));
                    g.face = f;
                    g.shape = v;
                }
                // Brackets and dashes whose upright form no font has lie down with the
                // letters.
                None if !is_cjk(g.c) || matches!(v, '\u{FE35}'..='\u{FE44}') => continue,
                None => {}
            }
        } else if !is_cjk(g.c) || matches!(g.c, 'ー' | '～' | '〜') {
            continue;
        }
        // The cell's middle, its em box a little under the baseline as ideographs sit.
        let (cx, cy) = (g.x + g.advance / 2.0, g.y - g.size * 0.38);
        let w = g
            .face
            .glyph(g.shape)
            .map_or(g.size, |f| f64::from(f.advance) * g.scale);
        // Turned a quarter counter-clockwise, its right is up and its up is left.
        g.x = cx + g.size * 0.38;
        g.y = cy + w / 2.0;
        g.turned = true;
    }
    (glyphs, lines)
}

/// The block a vertical one is laid out as: lines as long as it is high.
fn along(t: &TextBlock) -> TextBlock {
    TextBlock {
        width: t.height,
        height: t.width,
        vertical: false,
        ..t.clone()
    }
}

/// Where the laid-out glyphs of `t` lie: the box's space, turned for vertical text.
pub(crate) fn frame(t: &TextBlock) -> Affine {
    if t.vertical {
        // The first line runs down the right side.
        t.transform * Affine::new([0.0, 1.0, -1.0, 0.0, t.width, 0.0])
    } else {
        t.transform
    }
}

/// As [`layout`], with the room the lines take.
fn lay(t: &TextBlock) -> (Vec<Placed>, Vec<Line>, Option<Rect>) {
    struct L {
        start: usize,
        end: usize,
        width: f64,
        y: f64,
        last: bool,
        align: HAlign,
        left: f64,
        avail: f64,
    }
    let mut all: Vec<G> = Vec::new();
    let mut lines: Vec<L> = Vec::new();
    let mut y = 0.0;
    for (pi, p) in t.paragraphs.iter().enumerate() {
        let start = all.len();
        glyphs_of(p, &mut all);
        let end = all.len();
        for k in start + 1..end {
            if !all[k - 1].space && clings(all[k - 1].c, all[k].c) {
                all[k - 1].brk = false;
            }
        }
        if pi > 0 {
            y += p.space_before;
        }
        let first_size = p.runs.first().map_or(10.0, |r| r.size);
        let empty_line = {
            let f = p
                .runs
                .first()
                .map(|r| face(&r.family, r.bold, r.italic))
                .unwrap_or_else(|| Fonts::shared().default_face(false));
            let s = first_size / f64::from(f.units_per_em.max(1.0));
            (f64::from(f.ascent) * s, f64::from(f.descent) * s)
        };
        let spacing = if p.line_spacing > 0.0 {
            p.line_spacing
        } else {
            1.0
        };
        let mut i = start;
        let mut first = true;
        loop {
            let left = p.indent_left + if first { p.indent_first } else { 0.0 };
            // Unwrapped text only needs a middle and two sides: they may be one point.
            let avail = t.width - left - p.indent_right;
            let avail = if t.wrap { avail.max(1.0) } else { avail };
            // Greedy: take glyphs until the width is exceeded, then back up to a break.
            let mut j = i;
            let mut w = 0.0;
            let mut last_break: Option<usize> = None;
            let mut hard = false;
            while j < end {
                let g = &all[j];
                if g.newline {
                    hard = true;
                    break;
                }
                if t.wrap && w + g.adv > avail && j > i && !g.space {
                    break;
                }
                w += g.adv;
                if g.brk {
                    last_break = Some(j);
                }
                j += 1;
            }
            let mut line_end = j;
            if j < end
                && !hard
                && t.wrap
                && let Some(b) = last_break
            {
                line_end = b + 1;
            }
            if line_end == i && i < end && !hard {
                line_end = i + 1;
            }
            // Trailing spaces do not count towards the width.
            let mut vis_end = line_end;
            while vis_end > i && all[vis_end - 1].space {
                vis_end -= 1;
            }
            let width: f64 = all[i..vis_end].iter().map(|g| g.adv).sum();
            let (mut asc, mut desc) = (0.0f64, 0.0f64);
            for g in &all[i..line_end] {
                asc = asc.max(g.asc);
                desc = desc.min(g.desc);
            }
            if line_end == i {
                (asc, desc) = empty_line;
            }
            let natural = asc - desc;
            let lh = p.line_height.unwrap_or(natural * spacing);
            let next = if hard { line_end + 1 } else { line_end };
            let done = next >= end;
            lines.push(L {
                start: i,
                end: vis_end,
                width,
                // Extra leading goes above the line, as the office suites do.
                y: y + lh + desc,
                last: done || hard,
                align: p.align,
                left,
                avail,
            });
            y += lh;
            first = false;
            i = next;
            if done {
                // A trailing hard break makes an empty last line.
                if hard && next == end {
                    y += natural * spacing;
                }
                break;
            }
            if lines.len() > MAX_GLYPHS {
                break;
            }
        }
        y += p.space_after;
    }
    let total = y;
    let dy = match t.valign {
        VAlign::Top => 0.0,
        VAlign::Middle => (t.height - total) / 2.0,
        VAlign::Bottom => t.height - total,
    };
    let mut placed = Vec::with_capacity(all.len());
    let mut deco = Vec::new();
    let mut room: Option<Rect> = None;
    for l in &lines {
        let slack = l.avail - l.width;
        let (mut x, gap) = match l.align {
            HAlign::Left => (l.left, 0.0),
            HAlign::Centre => (l.left + slack / 2.0, 0.0),
            HAlign::Right => (l.left + slack, 0.0),
            HAlign::Justify => {
                let spaces = all[l.start..l.end].iter().filter(|g| g.space).count();
                if l.last || spaces == 0 || slack <= 0.0 || !t.wrap {
                    (l.left, 0.0)
                } else {
                    (l.left, slack / spaces as f64)
                }
            }
        };
        let x0 = x;
        for g in &all[l.start..l.end] {
            let base = l.y + dy - g.rise;
            let adv = g.adv + if g.space { gap } else { 0.0 };
            if g.underline {
                deco.push(Line {
                    x0: x,
                    x1: x + adv,
                    y: base + g.size * 0.12,
                    thickness: g.size * 0.06,
                    color: g.color,
                });
            }
            if g.strike {
                deco.push(Line {
                    x0: x,
                    x1: x + adv,
                    y: base - g.size * 0.28,
                    thickness: g.size * 0.06,
                    color: g.color,
                });
            }
            if !g.space && !g.newline {
                placed.push(Placed {
                    face: g.face.clone(),
                    c: g.c,
                    shape: g.c,
                    x,
                    y: base,
                    scale: g.scale,
                    color: g.color,
                    advance: adv,
                    size: g.size,
                    turned: false,
                });
            }
            x += adv;
        }
        if x > x0 {
            let r = Rect::new(x0, dy, x, dy + total);
            room = Some(room.map_or(r, |a| a.union(r)));
        }
    }
    (placed, deco, room)
}
