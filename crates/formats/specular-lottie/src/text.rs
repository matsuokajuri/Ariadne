//! Text layers: letters from the file's own outlines or from fonts, set in lines or a box
//! or along a mask's path, and the animators that move, turn, scale and colour them by
//! range.

use std::collections::HashMap;

use serde_json::Value;
use specular_drawpage::kurbo::Vec2;
use specular_drawpage::{Affine, BezPath, Cap, Join, Op, Paint, Point, Stroke};

use crate::Mask;
use crate::prop::{Prop, Reader, ease};
use crate::render::scale_of;
use crate::shape::{Shapes, Way};

/// Most letters of a layer set.
const MOST: usize = 20_000;

/// A font of the file by its name there.
#[derive(Clone, Debug, Default)]
pub(crate) struct Font {
    pub family: String,
    pub style: String,
    pub bold: bool,
    pub italic: bool,
    /// Ascent, per cent of the size.
    pub ascent: f64,
}

/// A letter drawn in the file: its outline at a size of 100 and its width.
#[derive(Clone, Debug)]
pub(crate) struct Letter {
    pub path: BezPath,
    pub width: f64,
}

/// The fonts and letters of a file.
#[derive(Default)]
pub(crate) struct Fonts {
    pub list: HashMap<String, Font>,
    /// By letter, family and style.
    pub letters: HashMap<(char, String, String), Letter>,
}

impl Fonts {
    pub fn read(v: &Value, rd: &Reader) -> Fonts {
        let mut out = Fonts::default();
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        for f in v
            .pointer("/fonts/list")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let style = text(f, "fStyle");
            let low = style.to_ascii_lowercase();
            let weight = f
                .get("fWeight")
                .and_then(|w| w.as_f64().or_else(|| w.as_str()?.parse().ok()))
                .unwrap_or(400.0);
            let heavy = ["bold", "black", "heavy"].iter().any(|w| low.contains(w));
            out.list.insert(
                text(f, "fName"),
                Font {
                    family: text(f, "fFamily"),
                    bold: heavy || weight >= 600.0,
                    italic: low.contains("italic") || low.contains("oblique"),
                    style,
                    ascent: f.get("ascent").and_then(Value::as_f64).unwrap_or(75.0),
                },
            );
        }
        for c in v
            .get("chars")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(ch) = text(c, "ch").chars().next() else {
                continue;
            };
            let items = crate::parse_items(c.pointer("/data/shapes"), 0, rd);
            let mut s = Shapes::default();
            s.read(&items, Affine::IDENTITY, 1.0, 0.0, 0);
            out.letters.insert(
                (ch, text(c, "fFamily"), text(c, "style")),
                Letter {
                    path: s.outline(),
                    width: c.get("w").and_then(Value::as_f64).unwrap_or(0.0),
                },
            );
        }
        out
    }
}

/// What the text is from one time on.
#[derive(Clone, Debug, Default)]
pub(crate) struct Doc {
    pub text: String,
    pub font: String,
    pub size: f64,
    pub fill: Option<[u8; 4]>,
    pub line: Option<[u8; 4]>,
    pub line_width: f64,
    pub line_over: bool,
    /// 0 left, 1 right, 2 centre, more: justified.
    pub side: u8,
    /// Thousandths of the size.
    pub tracking: f64,
    pub leading: f64,
    pub rise: f64,
    /// 1 all capitals, 2 small capitals.
    pub caps: u8,
    /// The box's top left corner and size.
    pub frame: Option<(Point, f64)>,
    /// Where the first line of a box stands, if the file says.
    pub first: Option<f64>,
}

fn rgba(v: Option<&Value>) -> Option<[u8; 4]> {
    let v: Vec<f64> = v?
        .as_array()?
        .iter()
        .map(Value::as_f64)
        .collect::<Option<_>>()?;
    (v.len() >= 3).then(|| crate::colour01(&v))
}

impl Doc {
    fn read(v: &Value) -> Doc {
        let num = |k: &str| v.get(k).and_then(Value::as_f64);
        let pair = |k: &str| {
            let a = v.get(k)?.as_array()?;
            Some(Point::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?))
        };
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let size = num("s").unwrap_or(12.0);
        Doc {
            text: text("t"),
            font: text("f"),
            size,
            fill: rgba(v.get("fc")),
            line: rgba(v.get("sc")),
            line_width: num("sw").unwrap_or(0.0),
            line_over: v.get("of").and_then(Value::as_bool).unwrap_or(false),
            side: num("j").unwrap_or(0.0) as u8,
            tracking: num("tr").unwrap_or(0.0),
            leading: num("lh").unwrap_or(size * 1.2),
            rise: num("ls").unwrap_or(0.0),
            caps: num("ca").unwrap_or(0.0) as u8,
            frame: pair("sz").map(|s| (pair("ps").unwrap_or_default(), s.x)),
            first: None,
        }
    }
}

/// Which letters an animator changes, and how much.
#[derive(Clone, Debug)]
pub(crate) struct Range {
    pub start: Prop,
    pub end: Prop,
    pub offset: Prop,
    pub amount: Prop,
    pub ease_low: Prop,
    pub ease_high: Prop,
    pub smooth: Prop,
    /// 1 letters, 2 letters without spaces, 3 words, 4 lines.
    pub by: u8,
    pub shape: u8,
    /// Counted, not in per cent.
    pub count: bool,
    /// What it does with the ranges before it: 1 adds, 2 takes away, 3 what both have, 4 the
    /// less, 5 the more, 6 the difference.
    pub mode: u8,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Animator {
    pub ranges: Vec<Range>,
    pub position: Option<Prop>,
    pub anchor: Option<Prop>,
    pub scale: Option<Prop>,
    pub rotation: Option<Prop>,
    pub skew: Option<Prop>,
    pub skew_axis: Option<Prop>,
    pub opacity: Option<Prop>,
    pub fill: Option<Prop>,
    pub line: Option<Prop>,
    pub line_width: Option<Prop>,
    pub tracking: Option<Prop>,
}

/// Text along a mask's path.
#[derive(Clone, Debug)]
pub(crate) struct Along {
    pub mask: usize,
    pub first: Prop,
    pub last: Prop,
    pub back: Prop,
    pub upright: Prop,
}

#[derive(Clone, Debug)]
pub(crate) struct Text {
    pub docs: Vec<(f64, Doc)>,
    pub along: Option<Along>,
    /// What turns and scales as one: 1 letters, 2 words, 3 lines, 4 all.
    pub group: u8,
    pub align: Prop,
    pub animators: Vec<Animator>,
}

impl Default for Text {
    fn default() -> Text {
        Text {
            docs: Vec::new(),
            along: None,
            group: 1,
            align: Prop::Fixed(vec![0.0, 0.0]),
            animators: Vec::new(),
        }
    }
}

impl Text {
    pub fn read(v: Option<&Value>, rd: &Reader) -> Text {
        let g = |p: &str| v.and_then(|v| v.pointer(p));
        let mut docs = Vec::new();
        if let Some(k) = g("/d/k") {
            let keys = match k {
                Value::Array(a) => a.as_slice(),
                one => std::slice::from_ref(one),
            };
            for k in keys {
                let doc = Doc::read(k.get("s").unwrap_or(k));
                let t = k
                    .get("t")
                    .and_then(Value::as_f64)
                    .unwrap_or(f64::NEG_INFINITY);
                docs.push((t, doc));
            }
        }
        if g("/d/x").and_then(Value::as_str).is_some() {
            rd.note("expressions");
        }
        let n = |v: Option<&Value>, d: u8| v.and_then(Value::as_f64).map_or(d, |n| n as u8);
        let animators = g("/a")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| {
                let s = a.get("s");
                let q = |k: &str, d: f64| rd.prop(s.and_then(|s| s.get(k)), &[d]);
                let p = a.get("a")?;
                let own = |k: &str| p.get(k).map(|v| rd.prop(Some(v), &[0.0]));
                if s.and_then(|s| s.get("rn")).and_then(Value::as_i64) == Some(1) {
                    rd.note("random text ranges");
                }
                Some(Animator {
                    ranges: vec![Range {
                        start: q("s", 0.0),
                        end: q("e", 100.0),
                        offset: q("o", 0.0),
                        amount: q("a", 100.0),
                        ease_low: q("ne", 0.0),
                        ease_high: q("xe", 0.0),
                        smooth: q("sm", 100.0),
                        by: n(s.and_then(|s| s.get("b")), 1),
                        shape: n(s.and_then(|s| s.get("sh")), 1),
                        count: n(s.and_then(|s| s.get("r")), 1) == 2,
                        mode: 1,
                    }],
                    position: own("p"),
                    anchor: own("a"),
                    scale: own("s"),
                    rotation: own("r").or_else(|| own("rz")),
                    skew: own("sk"),
                    skew_axis: own("sa"),
                    opacity: own("o"),
                    fill: own("fc"),
                    line: own("sc"),
                    line_width: own("sw"),
                    tracking: own("t"),
                })
            })
            .collect();
        let along = g("/p/m").and_then(Value::as_u64).map(|m| Along {
            mask: m as usize,
            first: rd.prop(g("/p/f"), &[0.0]),
            last: rd.prop(g("/p/l"), &[0.0]),
            back: rd.prop(g("/p/r"), &[0.0]),
            upright: rd.prop(g("/p/p"), &[1.0]),
        });
        Text {
            docs,
            along,
            group: n(g("/m/g"), 1),
            align: rd.prop(g("/m/a"), &[0.0, 0.0]),
            animators,
        }
    }

    fn doc(&self, t: f64) -> Option<&Doc> {
        let i = self.docs.iter().rposition(|d| d.0 <= t).unwrap_or(0);
        self.docs.get(i).map(|d| &d.1)
    }
}

/// A letter in its line.
struct Set {
    path: BezPath,
    /// How far it moves the pen, tracking left out, and its size over the text's.
    advance: f64,
    space: bool,
    line: usize,
    word: usize,
    /// Of all letters, of those that are not spaces.
    index: [usize; 2],
}

/// The text's letters with the lines they are in, and how many lines there are.
fn letters(doc: &Doc, fonts: &Fonts) -> (Vec<Set>, usize) {
    let font = fonts.list.get(&doc.font).cloned().unwrap_or_else(|| Font {
        family: doc.font.clone(),
        ascent: 75.0,
        ..Font::default()
    });
    let mut out: Vec<Set> = Vec::new();
    let (mut line, mut word, mut inked) = (0, 0, 0);
    let track = doc.tracking / 1000.0 * doc.size;
    let width = doc.frame.map(|f| f.1).filter(|w| *w > 0.0);
    // Where the line began, and the last place it can be broken.
    let (mut begin, mut gap) = (0usize, None);
    let mut long = 0.0;
    let mut spaced = true;
    for c in doc.text.chars() {
        if out.len() >= MOST {
            break;
        }
        if matches!(c, '\r' | '\n' | '\u{3}' | '\u{2028}') {
            line += 1;
            begin = out.len();
            (gap, long, spaced) = (None, 0.0, true);
            continue;
        }
        let small = doc.caps == 2 && c.is_lowercase();
        let c = if doc.caps > 0 {
            c.to_uppercase().next().unwrap_or(c)
        } else {
            c
        };
        let size = if small { doc.size * 0.8 } else { doc.size };
        let own = fonts
            .letters
            .get(&(c, font.family.clone(), font.style.clone()));
        let (path, advance) = match own {
            Some(l) => (
                Affine::scale(size / 100.0) * &l.path,
                l.width * size / 100.0,
            ),
            None => match specular_drawpage::outline(&font.family, font.bold, font.italic, c) {
                Some((p, a)) => (Affine::scale(size) * p, a * size),
                None => (BezPath::new(), size * 0.5),
            },
        };
        let space = c.is_whitespace();
        if space {
            spaced = true;
        } else if spaced {
            word += usize::from(!out.is_empty());
            spaced = false;
        }
        let at = out.len();
        let wide = matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF);
        if wide && at > begin {
            gap = Some(at);
        }
        out.push(Set {
            path,
            advance,
            space,
            line,
            word,
            index: [at, inked],
        });
        inked += usize::from(!space);
        long += advance + track;
        if space {
            gap = Some(at + 1);
        } else if let Some(w) = width
            && long - track > w
            && at > begin
        {
            let from = gap.unwrap_or(at);
            line += 1;
            long = 0.0;
            for s in &mut out[from..] {
                s.line = line;
                long += s.advance + track;
            }
            begin = from;
            gap = None;
        }
    }
    (out, line + 1)
}

/// How much of a range's change place `i` of `n` takes (0–1, or as far as the amount says).
fn weight(r: &Range, i: usize, n: usize, t: f64) -> f64 {
    let unit = if r.count { 1.0 } else { n as f64 / 100.0 };
    let o = r.offset.num(t) * unit;
    let (s, e) = (r.start.num(t) * unit + o, r.end.num(t) * unit + o);
    let (s, e) = (s.min(e), s.max(e));
    let i = i as f64;
    let ramp = |up: bool| {
        if e == s {
            f64::from(u8::from((i >= e) == up))
        } else {
            let f = ((0.5 + i - s) / (e - s)).clamp(0.0, 1.0);
            if up { f } else { 1.0 - f }
        }
    };
    let within = (i + 0.5 - s).clamp(0.0, (e - s).max(0.0));
    let w = match r.shape {
        2 => ramp(true),
        3 => ramp(false),
        4..=6 if e == s => 0.0,
        4 => {
            let f = ramp(true);
            if f < 0.5 { f * 2.0 } else { 2.0 - 2.0 * f }
        }
        5 => {
            let half = (e - s) / 2.0;
            (1.0 - ((within - half) / half).powi(2)).max(0.0).sqrt()
        }
        6 => (1.0 - (std::f64::consts::TAU * within / (e - s)).cos()) / 2.0,
        _ => {
            if i < s.floor() {
                0.0
            } else if i < s {
                (e.min(i + 1.0) - s).clamp(0.0, 1.0)
            } else {
                (e - i).clamp(0.0, 1.0)
            }
        }
    };
    let (low, high) = (r.ease_low.num(t) / 100.0, r.ease_high.num(t) / 100.0);
    let mut w = if low == 0.0 && high == 0.0 {
        w
    } else {
        let a = if low > 0.0 { (low, 0.0) } else { (0.0, -low) };
        let b = if high > 0.0 {
            (1.0 - high, 1.0)
        } else {
            (1.0, 1.0 + high)
        };
        ease(a, b, w)
    };
    let smooth = r.smooth.num(t) / 100.0;
    if r.shape <= 1 && smooth < 1.0 {
        let smooth = smooth.max(1e-8);
        w = ((w - (0.5 - smooth * 0.5)) / smooth).clamp(0.0, 1.0);
    }
    w * r.amount.num(t) / 100.0
}

/// Draws the text at `t`; `m` is where its layer is.
pub(crate) fn draw(x: &Text, fonts: &Fonts, masks: &[Mask], m: Affine, t: f64, ops: &mut Vec<Op>) {
    let Some(doc) = x.doc(t) else {
        return;
    };
    let (set, lines) = letters(doc, fonts);
    let inked = set.iter().filter(|s| !s.space).count();
    let words = set.last().map_or(0, |s| s.word + 1);
    let amounts: Vec<Vec<f64>> = x
        .animators
        .iter()
        .map(|a| {
            set.iter()
                .map(|s| {
                    let one = |r: &Range| match r.by {
                        2 if s.space => 0.0,
                        2 => weight(r, s.index[1], inked, t),
                        3 => weight(r, s.word, words, t),
                        4 => weight(r, s.line, lines, t),
                        _ => weight(r, s.index[0], set.len(), t),
                    };
                    let mut all = 1.0;
                    for (k, r) in a.ranges.iter().enumerate() {
                        let w = one(r);
                        all = match r.mode {
                            2 if w < 0.0 => all * (-1.0 - w),
                            2 => all * (1.0 - w),
                            _ if k == 0 => w,
                            3 => all * w,
                            4 => all.min(w),
                            5 => all.max(w),
                            6 => (all - w).abs(),
                            _ => all + w,
                        };
                        if a.ranges.len() > 1 {
                            all = all.clamp(-1.0, 1.0);
                        }
                    }
                    all
                })
                .collect()
        })
        .collect();
    // Where each letter begins in its line, and how long the lines are.
    let track = doc.tracking / 1000.0 * doc.size;
    let mut at = vec![0.0; set.len()];
    let mut long = vec![0.0f64; lines];
    let mut last = vec![0.0; lines];
    let mut gaps = vec![0usize; lines];
    let mut ends = vec![0usize; lines];
    for (i, s) in set.iter().enumerate() {
        at[i] = long[s.line];
        let more: f64 = x
            .animators
            .iter()
            .zip(&amounts)
            .filter_map(|(a, w)| Some(a.tracking.as_ref()?.num(t) / 1000.0 * doc.size * w[i]))
            .sum();
        long[s.line] += s.advance + track + more;
        if !s.space {
            last[s.line] = long[s.line] - track - more;
            ends[s.line] = i;
        }
        gaps[s.line] += usize::from(s.space);
    }
    let corner = doc.frame.map_or(Point::ZERO, |f| {
        let up = fonts.list.get(&doc.font).map_or(75.0, |f| f.ascent);
        let y = doc.first.unwrap_or(f.0.y + up / 100.0 * doc.size);
        Point::new(f.0.x, y)
    });
    let width = doc.frame.map(|f| f.1);
    let start = |line: usize| match doc.side {
        1 => width.unwrap_or(0.0) - last[line],
        2 => (width.unwrap_or(0.0) - last[line]) / 2.0,
        _ => 0.0,
    };
    // Along a path: from its first margin, or as the text stands to its length.
    let way = x.along.as_ref().and_then(|a| {
        let mut b = masks.get(a.mask)?.path.at(t);
        if a.back.num(t) != 0.0 {
            b = b.reversed();
        }
        let w = Way::new(&b);
        let (f, l) = (a.first.num(t), a.last.num(t));
        Some((w, f, l, a.upright.num(t) != 0.0))
    });
    let align = x.align.point(t);
    // The middle of what moves as one.
    let mut spans: HashMap<usize, (f64, f64)> = HashMap::new();
    let key = |s: &Set| match x.group {
        2 => s.word,
        3 => s.line,
        4 => 0,
        _ => s.index[0],
    };
    for (i, s) in set.iter().enumerate() {
        let e = spans.entry(key(s)).or_insert((f64::MAX, f64::MIN));
        e.0 = e.0.min(at[i]);
        e.1 = e.1.max(at[i] + s.advance);
    }
    let mut justified = vec![0.0; lines];
    if let Some(w) = width
        && doc.side >= 3
    {
        for (l, j) in justified.iter_mut().enumerate() {
            // The last line stays as it is.
            if l + 1 < lines && gaps[l] > 0 && last[l] < w {
                *j = (w - last[l]) / gaps[l] as f64;
            }
        }
    }
    let mut pushed = vec![0.0; lines];
    let (mut fills, mut strokes) = (Vec::new(), Vec::new());
    for (i, s) in set.iter().enumerate() {
        let shift = pushed[s.line];
        if s.space && i < ends[s.line] {
            pushed[s.line] += justified[s.line];
        }
        if s.path.elements().is_empty() {
            continue;
        }
        let (a, b) = spans[&key(s)];
        let middle = Point::new(
            (a + b) / 2.0 - at[i] + align.x / 100.0 * (b - a) / 2.0,
            align.y / 100.0 * doc.size / 2.0,
        );
        let mut own = Affine::translate(-middle.to_vec2());
        let (mut fill, mut line) = (doc.fill, doc.line);
        let (mut alpha, mut line_width) = (1.0, doc.line_width);
        let mut moved = Vec2::ZERO;
        let steps = || x.animators.iter().zip(amounts.iter().map(|w| w[i]));
        for (a, w) in steps() {
            if let Some(p) = &a.anchor {
                own = Affine::translate(-(p.point(t).to_vec2() * w)) * own;
            }
        }
        for (a, w) in steps() {
            if let Some(p) = &a.scale {
                let v = p.at(t);
                let k = |i: usize| 1.0 + (v.get(i).copied().unwrap_or(100.0) / 100.0 - 1.0) * w;
                own = Affine::scale_non_uniform(k(0), k(1)) * own;
            }
        }
        for (a, w) in steps() {
            if let Some(p) = &a.skew {
                let axis = a.skew_axis.as_ref().map_or(0.0, |p| p.num(t)) * w;
                own = crate::render::slant(p.num(t) * w, axis) * own;
            }
            if let Some(p) = &a.rotation {
                own = Affine::rotate((p.num(t) * w).to_radians()) * own;
            }
            if let Some(p) = &a.position {
                moved += p.point(t).to_vec2() * w;
            }
            if let Some(p) = &a.opacity {
                alpha += (p.num(t) / 100.0 - alpha) * w;
            }
            if let Some(p) = &a.line_width {
                line_width += p.num(t) * w;
            }
            for (to, p) in [(&mut fill, &a.fill), (&mut line, &a.line)] {
                if let (Some(c), Some(p)) = (to.as_mut(), p) {
                    let new = crate::colour01(&p.at(t));
                    for k in 0..3 {
                        let (x, y) = (f64::from(c[k]), f64::from(new[k]));
                        c[k] = (x + (y - x) * w).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        own = Affine::translate(moved) * own;
        let y = s.line as f64 * doc.leading - doc.rise;
        let x0 = start(s.line) + shift + at[i];
        let place = match &way {
            Some((w, first, last_margin, upright)) => {
                let from = match doc.side {
                    1 => w.length + last_margin + x0,
                    2 => (w.length + first + last_margin) / 2.0 + x0,
                    _ => first + x0,
                };
                let Some((p, a)) = w.at(from + middle.x) else {
                    continue;
                };
                let turn = if *upright {
                    Affine::rotate(a)
                } else {
                    Affine::IDENTITY
                };
                Affine::translate(p.to_vec2()) * turn * Affine::translate((0.0, y + middle.y))
            }
            None => Affine::translate((corner.x + x0 + middle.x, corner.y + y + middle.y)),
        };
        let full = m * place * own;
        let path = full * &s.path;
        let faded = |mut c: [u8; 4]| {
            c[3] = (f64::from(c[3]) * alpha).round().clamp(0.0, 255.0) as u8;
            c
        };
        if let Some(c) = fill.map(faded).filter(|c| c[3] > 0) {
            fills.push(Op::Fill {
                path: path.clone(),
                even_odd: false,
                paint: Paint::Solid(c),
            });
        }
        if let Some(c) = line.map(faded).filter(|c| c[3] > 0)
            && line_width > 0.0
        {
            strokes.push(Op::Stroke {
                path,
                stroke: Stroke::new(line_width * scale_of(full))
                    .with_caps(Cap::Butt)
                    .with_join(Join::Miter)
                    .with_miter_limit(4.0),
                paint: Paint::Solid(c),
            });
        }
    }
    if doc.line_over {
        ops.append(&mut fills);
        ops.append(&mut strokes);
    } else {
        ops.append(&mut strokes);
        ops.append(&mut fills);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn still(v: &[f64]) -> Prop {
        Prop::Fixed(v.to_vec())
    }

    fn range(shape: u8, s: f64, e: f64) -> Range {
        Range {
            start: still(&[s]),
            end: still(&[e]),
            offset: still(&[0.0]),
            amount: still(&[100.0]),
            ease_low: still(&[0.0]),
            ease_high: still(&[0.0]),
            smooth: still(&[100.0]),
            by: 1,
            shape,
            count: false,
            mode: 1,
        }
    }

    #[test]
    fn ranges_take_their_part() {
        let all = |r: &Range| -> Vec<f64> {
            (0..4)
                .map(|i| (weight(r, i, 4, 0.0) * 100.0).round() / 100.0)
                .collect()
        };
        assert_eq!(all(&range(1, 0.0, 50.0)), [1.0, 1.0, 0.0, 0.0]);
        assert_eq!(all(&range(1, 37.5, 100.0)), [0.0, 0.5, 1.0, 1.0]);
        assert_eq!(all(&range(2, 0.0, 100.0)), [0.13, 0.38, 0.63, 0.88]);
        assert_eq!(all(&range(3, 0.0, 100.0)), [0.88, 0.63, 0.38, 0.13]);
        assert_eq!(all(&range(4, 0.0, 100.0)), [0.25, 0.75, 0.75, 0.25]);
        assert_eq!(all(&range(6, 0.0, 100.0)), [0.15, 0.85, 0.85, 0.15]);
    }

    #[test]
    fn boxes_break_lines() {
        let doc = Doc {
            text: "aaaa bbbb cccc".into(),
            size: 10.0,
            frame: Some((Point::ZERO, 45.0)),
            ..Doc::default()
        };
        let mut fonts = Fonts::default();
        for c in "abc ".chars() {
            fonts.letters.insert(
                (c, String::new(), String::new()),
                Letter {
                    path: BezPath::new(),
                    width: 50.0,
                },
            );
        }
        let (set, lines) = letters(&doc, &fonts);
        assert_eq!(lines, 2);
        assert_eq!(set.iter().filter(|s| s.line == 0).count(), 10);
        assert_eq!(set.last().map(|s| s.word), Some(2));
    }
}
