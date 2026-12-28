//! Looks for annotations and form fields that bring none.
//!
//! An annotation normally carries its appearance as a form XObject and hayro draws that. Many
//! programs leave it out and rely on the reader: highlights, sticky notes, and above all the
//! values of filled-in forms. What is missing on a page is drawn here into a PDF page of its own
//! with the same box and rotation, which is then laid over the real one: rendering, text
//! selection and search work on it like on any other page.

use std::fmt::Write as _;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Name, Object, Stream, String as PdfString};
use hayro::hayro_syntax::page::{Page, Rotation};
use hayro::kurbo::Point;

use crate::annotate::num;
use crate::remarks::{color, hidden, quads, rect, text};

/// Annotations looked at per page.
const MAX_ANNOTATIONS: usize = 20_000;
/// Drawing that one page may need, in bytes.
const MOST: usize = 8 << 20;
const MAX_DEPTH: u32 = 32;

const NOTE: [u8; 3] = [255, 220, 80];

/// Fonts of the overlay: Latin ones by their names in PDF, then one for each East Asian script.
const LATIN: [(&str, &str); 7] = [
    ("Hv", "Helvetica"),
    ("Hb", "Helvetica-Bold"),
    ("Tr", "Times-Roman"),
    ("Tb", "Times-Bold"),
    ("Co", "Courier"),
    ("Cb", "Courier-Bold"),
    ("Za", "ZapfDingbats"),
];
const EAST: [(&str, &str, &str, &str); 3] = [
    ("Gb", "MicrosoftYaHei", "GB1", "UniGB-UTF16-H"),
    ("Jp", "YuGothic-Medium", "Japan1", "UniJIS-UTF16-H"),
    ("Kr", "MalgunGothic", "Korea1", "UniKS-UTF16-H"),
];

/// Widths of Helvetica from the space on, in thousandths.
const WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// The code of `c` in WinAnsiEncoding.
fn ansi(c: char) -> Option<u8> {
    const HIGH: &[(char, u8)] = &[
        ('€', 0x80),
        ('‚', 0x82),
        ('ƒ', 0x83),
        ('„', 0x84),
        ('…', 0x85),
        ('†', 0x86),
        ('‡', 0x87),
        ('ˆ', 0x88),
        ('‰', 0x89),
        ('Š', 0x8A),
        ('‹', 0x8B),
        ('Œ', 0x8C),
        ('Ž', 0x8E),
        ('‘', 0x91),
        ('’', 0x92),
        ('“', 0x93),
        ('”', 0x94),
        ('•', 0x95),
        ('–', 0x96),
        ('—', 0x97),
        ('˜', 0x98),
        ('™', 0x99),
        ('š', 0x9A),
        ('›', 0x9B),
        ('œ', 0x9C),
        ('ž', 0x9E),
        ('Ÿ', 0x9F),
    ];
    match u32::from(c) {
        n @ (0x20..=0x7E | 0xA0..=0xFF) => u8::try_from(n).ok(),
        _ => HIGH.iter().find(|h| h.0 == c).map(|h| h.1),
    }
}

/// A font of [`LATIN`], and the size.
#[derive(Clone, Copy)]
struct Face {
    latin: usize,
    size: f64,
}

impl Face {
    fn width(self, c: char) -> f64 {
        let w = match ansi(c) {
            Some(_) if matches!(self.latin, 4 | 5) => 600,
            Some(b @ 0x20..=0x7E) => WIDTHS[usize::from(b - 0x20)],
            Some(_) => 556,
            None => 1000,
        };
        f64::from(w) / 1000.0 * self.size
    }

    fn line(self, s: &str) -> f64 {
        s.chars().map(|c| self.width(c)).sum()
    }

    /// The lines of `s` in `width`.
    fn wrap(self, s: &str, width: f64) -> Vec<String> {
        let mut out = Vec::new();
        for paragraph in s.split('\n') {
            let mut line = String::new();
            let mut used = 0.0;
            // Where the line may end: bytes and width up to there.
            let mut end = (0, 0.0);
            for c in paragraph.chars() {
                let w = self.width(c);
                if used + w > width && !line.is_empty() && c != ' ' {
                    let (at, before) = if end.0 > 0 { end } else { (line.len(), used) };
                    let rest = line.split_off(at);
                    out.push(line.trim_end().to_owned());
                    line = rest;
                    used -= before;
                    end = (0, 0.0);
                }
                if ansi(c).is_none() && !line.is_empty() {
                    end = (line.len(), used);
                }
                line.push(c);
                used += w;
                if c == ' ' || c == '-' || ansi(c).is_none() {
                    end = (line.len(), used);
                }
            }
            out.push(line);
        }
        out
    }
}

/// The content drawn so far.
#[derive(Default)]
struct Ink {
    out: String,
    /// Opacity in hundredths and whether it multiplies, for each `/G` in the resources.
    states: Vec<(u8, bool)>,
    /// Which of [`EAST`] the page's text is set in, by its characters.
    east: usize,
}

impl Ink {
    fn set(&mut self, args: &[f64], op: &str) {
        for a in args {
            self.out.push_str(&num(*a));
            self.out.push(' ');
        }
        self.out.push_str(op);
        self.out.push('\n');
    }

    fn fill_color(&mut self, c: [u8; 3]) {
        self.set(&c.map(|v| f64::from(v) / 255.0), "rg");
    }

    fn line_color(&mut self, c: [u8; 3]) {
        self.set(&c.map(|v| f64::from(v) / 255.0), "RG");
    }

    fn state(&mut self, opacity: f64, multiply: bool) {
        let s = ((opacity.clamp(0.0, 1.0) * 100.0).round() as u8, multiply);
        if s == (100, false) {
            return;
        }
        let at = self.states.iter().position(|o| *o == s);
        let at = at.unwrap_or_else(|| {
            self.states.push(s);
            self.states.len() - 1
        });
        let _ = writeln!(self.out, "/G{at} gs");
    }

    fn path(&mut self, p: &[Point], close: bool) {
        for (i, p) in p.iter().enumerate() {
            self.set(&[p.x, p.y], if i == 0 { "m" } else { "l" });
        }
        if close {
            self.out.push_str("h\n");
        }
    }

    fn boxed(&mut self, [x0, y0, x1, y1]: [f64; 4]) {
        self.set(&[x0, y0, x1 - x0, y1 - y0], "re");
    }

    fn ellipse(&mut self, [x0, y0, x1, y1]: [f64; 4]) {
        const K: f64 = 0.552_284_75;
        let (cx, cy) = (f64::midpoint(x0, x1), f64::midpoint(y0, y1));
        let (rx, ry) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
        self.set(&[x1, cy], "m");
        for (sx, sy, flat) in [
            (1.0, 1.0, false),
            (-1.0, 1.0, true),
            (-1.0, -1.0, false),
            (1.0, -1.0, true),
        ] {
            let side = |kx: f64, ky: f64| (cx + sx * rx * kx, cy + sy * ry * ky);
            let (a, b, c) = if flat {
                (side(K, 1.0), side(1.0, K), side(1.0, 0.0))
            } else {
                (side(1.0, K), side(K, 1.0), side(0.0, 1.0))
            };
            self.set(&[a.0, a.1, b.0, b.1, c.0, c.1], "c");
        }
        self.out.push_str("h\n");
    }

    /// Writes `s` from (`x`, `y`) on; the fill colour is the current one.
    fn write(&mut self, s: &str, x: f64, y: f64, f: Face) {
        // Quotation marks and dashes belong to the script around them.
        let east = s.chars().any(|c| ansi(c).is_none());
        let latin = |c: char| ansi(c).filter(|b| !east || *b < 0x7F);
        let mut x = x;
        let mut rest = s.chars().peekable();
        while let Some(first) = rest.peek().copied() {
            let is_latin = latin(first).is_some();
            let (mut hex, mut w) = (String::new(), 0.0);
            while let Some(c) = rest.next_if(|c| latin(*c).is_some() == is_latin) {
                match latin(c) {
                    Some(b) => {
                        let _ = write!(hex, "{b:02X}");
                        w += f.width(c);
                    }
                    None => {
                        for u in c.encode_utf16(&mut [0; 2]) {
                            let _ = write!(hex, "{u:04X}");
                        }
                        w += f.size;
                    }
                }
            }
            let font = if is_latin {
                LATIN[f.latin].0
            } else {
                EAST[self.east].0
            };
            let _ = writeln!(
                self.out,
                "BT /{font} {} Tf 1 0 0 1 {} {} Tm <{hex}> Tj ET",
                num(f.size),
                num(x),
                num(y)
            );
            x += w;
        }
    }
}

/// The value of `key` in a field or in one of those it belongs to.
fn inherited<'a>(field: &Dict<'a>, key: &[u8]) -> Option<Object<'a>> {
    let mut at = field.clone();
    for _ in 0..MAX_DEPTH {
        if let Some(o) = at.get::<Object<'a>>(key) {
            return Some(o);
        }
        at = at.get::<Dict<'a>>(b"Parent")?;
    }
    None
}

fn string(o: &Object<'_>) -> Option<String> {
    let clean = |b: &[u8]| {
        let s = crate::text::characters(b).replace("\r\n", "\n");
        s.replace('\r', "\n")
    };
    match o {
        Object::String(s) => Some(clean(s.as_bytes())),
        Object::Name(n) => Some(clean(n.as_ref())),
        Object::Stream(s) => Some(clean(&s.decoded().ok()?)),
        _ => None,
    }
}

/// A default appearance: `/Helv 12 Tf 0 g`.
struct Style {
    face: Face,
    color: String,
}

fn style(da: &str) -> Style {
    let mut s = Style {
        face: Face {
            latin: 0,
            size: 0.0,
        },
        color: "0 g\n".into(),
    };
    let mut args: Vec<&str> = Vec::new();
    for t in da.split_whitespace() {
        let numbers = |n: usize| -> Option<Vec<f64>> {
            let last = args.get(args.len().checked_sub(n)?..)?;
            last.iter().map(|a| a.parse().ok()).collect()
        };
        match t {
            "Tf" => {
                if let [.., name, size] = args[..] {
                    let low = name.trim_start_matches('/').to_ascii_lowercase();
                    let bold = low.contains("bo") || low.ends_with("bd");
                    let serif = low.starts_with("ti") || low.contains("times");
                    let mono = low.starts_with("co");
                    s.face.latin = match (serif, mono) {
                        _ if low.starts_with("za") => 6,
                        (true, _) => 2,
                        (_, true) => 4,
                        _ => 0,
                    } + usize::from(bold && !low.starts_with("za"));
                    s.face.size = size.parse().unwrap_or(0.0_f64).clamp(0.0, 500.0);
                }
                args.clear();
            }
            "g" | "rg" | "k" => {
                let n = match t {
                    "g" => 1,
                    "rg" => 3,
                    _ => 4,
                };
                if let Some(v) = numbers(n) {
                    s.color.clear();
                    for v in v {
                        let _ = write!(s.color, "{} ", num(v));
                    }
                    let _ = writeln!(s.color, "{t}");
                }
                args.clear();
            }
            _ => args.push(t),
        }
    }
    s
}

/// The border's width: `/BS`, then the older `/Border`.
fn border(a: &Dict<'_>) -> f64 {
    let own = a
        .get::<Dict<'_>>(b"BS")
        .and_then(|b| b.get::<f64>(b"W"))
        .or_else(|| {
            let b = a.get::<Array<'_>>(b"Border")?;
            b.iter::<Object<'_>>()
                .nth(2)?
                .into_number()?
                .as_f64()
                .into()
        });
    own.unwrap_or(1.0).clamp(0.0, 100.0)
}

fn dashes(a: &Dict<'_>) -> Option<Vec<f64>> {
    let (dashed, d) = match a.get::<Dict<'_>>(b"BS") {
        Some(b) => (
            b.get::<Name<'_>>(b"S")?.as_str() == "D",
            b.get::<Vec<f64>>(b"D"),
        ),
        None => match a.get::<Array<'_>>(b"Border")?.iter::<Object<'_>>().nth(3) {
            Some(Object::Array(d)) => (true, Some(d.iter::<f64>().collect())),
            _ => return None,
        },
    };
    dashed.then(|| {
        let d = d.unwrap_or_default();
        let good = !d.is_empty() && d.len() <= 8 && d.iter().all(|v| *v > 0.0);
        if good { d } else { vec![3.0] }
    })
}

/// Whether an annotation brings a look of its own.
enum Look<'a> {
    None,
    /// Its look for a state it has no picture for is to show nothing.
    Off,
    Own(Stream<'a>),
}

fn look<'a>(a: &Dict<'a>) -> Look<'a> {
    let normal = a
        .get::<Dict<'a>>(b"AP")
        .and_then(|ap| ap.get::<Object<'a>>(b"N"));
    match normal {
        Some(Object::Stream(s)) => Look::Own(s),
        Some(Object::Dict(d)) if !d.is_empty() => Look::Off,
        _ => Look::None,
    }
}

struct Painter {
    ink: Ink,
    /// The default appearance of the form's fields.
    da: Option<String>,
}

impl Painter {
    fn annotation<'a>(&mut self, a: &Dict<'a>) {
        let Some(kind) = a.get::<Name<'a>>(b"Subtype") else {
            return;
        };
        // An answer to another annotation has no place of its own on the page.
        let part = a
            .get::<Name<'a>>(b"RT")
            .is_some_and(|r| r.as_str() == "Group");
        if hidden(a) || a.contains_key(b"IRT") && !part {
            return;
        }
        let from = self.ink.out.len();
        self.ink.out.push_str("q\n");
        let drawn = match (kind.as_str(), look(a)) {
            ("Widget", l) => self.field(a, &l).is_some(),
            (kind, Look::None) => self.markup(a, kind).is_some(),
            _ => false,
        };
        if drawn {
            self.ink.out.push_str("Q\n");
        } else {
            self.ink.out.truncate(from);
        }
    }

    fn markup<'a>(&mut self, a: &Dict<'a>, kind: &str) -> Option<()> {
        let c = color(a, b"C");
        let opacity = a.get::<f64>(b"CA").unwrap_or(1.0);
        let ink = &mut self.ink;
        match kind {
            "Highlight" | "Underline" | "StrikeOut" | "Squiggly" => {
                let mut q = quads(a);
                if q.is_empty() {
                    let [x0, y0, x1, y1] = rect(a)?;
                    q.push([
                        Point::new(x0, y1),
                        Point::new(x1, y1),
                        Point::new(x0, y0),
                        Point::new(x1, y0),
                    ]);
                }
                let highlight = kind == "Highlight";
                ink.state(opacity, highlight);
                ink.fill_color(c.unwrap_or([255, 255, 0]));
                ink.line_color(c.unwrap_or([0; 3]));
                for [a, b, c, d] in q {
                    let tall = (a - c).hypot();
                    let mid = |p: Point, q: Point, k: f64| p + (q - p) * k;
                    match kind {
                        "Highlight" => {
                            ink.path(&[a, b, d, c], true);
                            ink.out.push_str("f\n");
                        }
                        "Squiggly" => {
                            let long = (d - c).hypot();
                            let step = (tall * 0.12).clamp(0.6, 4.0);
                            let n = ((long / step) as usize).clamp(1, 2000);
                            ink.set(&[(tall * 0.04).max(0.4)], "w");
                            let wave: Vec<Point> = (0..=n)
                                .map(|i| {
                                    let up = if i % 2 == 0 { 0.02 } else { 0.12 };
                                    let k = i as f64 / n as f64;
                                    mid(mid(c, a, up), mid(d, b, up), k)
                                })
                                .collect();
                            ink.path(&wave, false);
                            ink.out.push_str("S\n");
                        }
                        _ => {
                            let up = if kind == "StrikeOut" { 0.42 } else { 0.06 };
                            ink.set(&[(tall * 0.055).max(0.5)], "w");
                            ink.path(&[mid(c, a, up), mid(d, b, up)], false);
                            ink.out.push_str("S\n");
                        }
                    }
                }
            }
            "Text" => {
                let [x0, _, _, y1] = rect(a)?;
                ink.state(opacity, false);
                ink.fill_color(c.unwrap_or(NOTE));
                ink.line_color([60; 3]);
                ink.set(&[0.8], "w");
                let (x, y) = (x0 + 1.0, y1 - 17.0);
                // A sheet with its lower right corner turned up.
                let p = |dx: f64, dy: f64| Point::new(x + dx, y + dy);
                ink.path(
                    &[
                        p(0.0, 0.0),
                        p(11.0, 0.0),
                        p(16.0, 5.0),
                        p(16.0, 16.0),
                        p(0.0, 16.0),
                    ],
                    true,
                );
                ink.out.push_str("B\n");
                ink.path(&[p(11.0, 0.0), p(11.0, 5.0), p(16.0, 5.0)], false);
                for up in [12.0, 9.0, 6.0] {
                    let long = if up > 7.0 { 13.0 } else { 9.0 };
                    ink.path(&[p(3.0, up), p(long, up)], false);
                }
                ink.out.push_str("S\n");
            }
            "FileAttachment" => {
                let [x0, y0, x1, y1] = rect(a)?;
                ink.state(opacity, false);
                ink.line_color(c.unwrap_or([60; 3]));
                ink.set(&[1.2], "w");
                ink.out.push_str("1 J 1 j\n");
                // A paper clip, from its inner end outwards.
                let s = ((y1 - y0).min(x1 - x0) / 16.0).clamp(0.6, 2.0);
                let p = |dx: f64, dy: f64| Point::new(x0 + dx * s, y1 - 16.0 * s + dy * s);
                ink.path(
                    &[
                        p(10.0, 11.0),
                        p(10.0, 5.0),
                        p(8.0, 3.5),
                        p(6.0, 5.0),
                        p(6.0, 13.0),
                        p(8.5, 15.0),
                        p(12.0, 13.0),
                        p(12.0, 4.0),
                        p(8.0, 1.0),
                        p(4.0, 4.0),
                        p(4.0, 11.0),
                    ],
                    false,
                );
                ink.out.push_str("S\n");
            }
            "Caret" => {
                let [x0, y0, x1, y1] = rect(a)?;
                ink.state(opacity, false);
                ink.fill_color(c.unwrap_or([0, 0, 255]));
                let m = f64::midpoint(x0, x1);
                let p = [Point::new(x0, y0), Point::new(m, y1), Point::new(x1, y0)];
                ink.path(&p, true);
                ink.out.push_str("f\n");
            }
            "Ink" => {
                let lines = a.get::<Array<'a>>(b"InkList")?;
                ink.state(opacity, false);
                ink.line_color(c.unwrap_or([0; 3]));
                ink.set(&[border(a).max(0.3)], "w");
                ink.out.push_str("1 J 1 j\n");
                for l in lines.iter::<Vec<f64>>() {
                    let p: Vec<Point> = l.chunks_exact(2).map(|p| Point::new(p[0], p[1])).collect();
                    match p[..] {
                        [] => continue,
                        [one] => ink.path(&[one, one], false),
                        _ => ink.path(&p, false),
                    }
                    ink.out.push_str("S\n");
                }
            }
            "Line" | "PolyLine" | "Polygon" => {
                let key: &[u8] = if kind == "Line" { b"L" } else { b"Vertices" };
                let v = a.get::<Vec<f64>>(key)?;
                let p: Vec<Point> = v.chunks_exact(2).map(|p| Point::new(p[0], p[1])).collect();
                if p.len() < 2 {
                    return None;
                }
                let w = border(a);
                let inside = color(a, b"IC");
                let closed = kind == "Polygon";
                ink.state(opacity, false);
                ink.line_color(c.unwrap_or([0; 3]));
                ink.fill_color(inside.or(c).unwrap_or([0; 3]));
                ink.set(&[w], "w");
                if let Some(d) = dashes(a) {
                    let d: Vec<String> = d.into_iter().map(num).collect();
                    let _ = writeln!(ink.out, "[{}] 0 d", d.join(" "));
                }
                ink.path(&p, closed);
                ink.out
                    .push_str(match (closed && inside.is_some(), w > 0.0) {
                        (true, true) => "B\n",
                        (true, false) => "f\n",
                        (false, true) => "S\n",
                        _ => "n\n",
                    });
                if !closed {
                    ink.out.push_str("[] 0 d\n");
                    let ends: Vec<Name<'a>> = a
                        .get::<Array<'a>>(b"LE")
                        .map(|l| l.iter::<Name<'a>>().take(2).collect())
                        .unwrap_or_default();
                    let n = p.len();
                    let at = [(p[0], p[1]), (p[n - 1], p[n - 2])];
                    for (e, (tip, from)) in ends.iter().zip(at) {
                        arrow(ink, e.as_str(), tip, from, w.max(0.5));
                    }
                }
            }
            "Square" | "Circle" => {
                let [x0, y0, x1, y1] = rect(a)?;
                let w = border(a);
                let d = match a.get::<Vec<f64>>(b"RD") {
                    Some(d) if d.len() == 4 => [d[0], d[1], d[2], d[3]],
                    _ => [0.0; 4],
                };
                let h = w / 2.0;
                let b = [x0 + d[0] + h, y0 + d[1] + h, x1 - d[2] - h, y1 - d[3] - h];
                let inside = color(a, b"IC");
                if b[2] <= b[0] || b[3] <= b[1] || (inside.is_none() && w <= 0.0) {
                    return None;
                }
                ink.state(opacity, false);
                ink.line_color(c.unwrap_or([0; 3]));
                if let Some(f) = inside {
                    ink.fill_color(f);
                }
                ink.set(&[w], "w");
                if let Some(d) = dashes(a) {
                    let d: Vec<String> = d.into_iter().map(num).collect();
                    let _ = writeln!(ink.out, "[{}] 0 d", d.join(" "));
                }
                if kind == "Square" {
                    ink.boxed(b);
                } else {
                    ink.ellipse(b);
                }
                ink.out.push_str(match (inside.is_some(), w > 0.0) {
                    (true, true) => "B\n",
                    (true, false) => "f\n",
                    _ => "S\n",
                });
            }
            "FreeText" => {
                let b = rect(a)?;
                let said = text(a, b"Contents")?;
                let da = a.get::<Object<'a>>(b"DA").and_then(|o| string(&o));
                let mut st = style(&da.unwrap_or_default());
                if st.face.size == 0.0 {
                    st.face.size = 12.0;
                }
                ink.state(opacity, false);
                let w = border(a);
                if let Some(c) = c {
                    ink.fill_color(c);
                    ink.boxed(b);
                    ink.out.push_str("f\n");
                }
                if w > 0.0 && (a.contains_key(b"BS") || a.contains_key(b"Border")) {
                    ink.out.push_str(&st.color.to_uppercase());
                    ink.set(&[w], "w");
                    let h = w / 2.0;
                    ink.boxed([b[0] + h, b[1] + h, b[2] - h, b[3] - h]);
                    ink.out.push_str("S\n");
                }
                ink.out.push_str(&st.color);
                let align = a.get::<u32>(b"Q").unwrap_or(0);
                block(ink, &said, b, w + 2.0, st.face, align);
            }
            "Stamp" => {
                let b = rect(a)?;
                let name = a.get::<Name<'a>>(b"Name")?;
                let name = crate::text::characters(name.as_ref());
                let word = name.trim_start_matches("SB").to_uppercase();
                let red = c.unwrap_or([200, 30, 30]);
                ink.state(opacity, false);
                ink.line_color(red);
                ink.fill_color(red);
                ink.set(&[2.0], "w");
                ink.boxed([b[0] + 2.0, b[1] + 2.0, b[2] - 2.0, b[3] - 2.0]);
                ink.out.push_str("S\n");
                let one = Face {
                    latin: 1,
                    size: 1.0,
                };
                let room = b[2] - b[0] - 12.0;
                let size = ((b[3] - b[1]) * 0.6).min(room / one.line(&word).max(0.1));
                if size > 1.0 {
                    let f = Face { size, ..one };
                    let x = f64::midpoint(b[0], b[2]) - f.line(&word) / 2.0;
                    ink.write(&word, x, f64::midpoint(b[1], b[3]) - size * 0.36, f);
                }
            }
            // Only when it says so: the border a link has by default is never drawn.
            "Link" if a.contains_key(b"BS") || a.contains_key(b"Border") => {
                let b = rect(a)?;
                let w = border(a);
                let see_through = a
                    .get::<Array<'a>>(b"C")
                    .is_some_and(|c| c.raw_iter().next().is_none());
                if w <= 0.0 || see_through {
                    return None;
                }
                let line = a
                    .get::<Dict<'a>>(b"BS")
                    .and_then(|b| b.get::<Name<'a>>(b"S"))
                    .is_some_and(|s| s.as_str() == "U");
                ink.state(opacity, false);
                ink.line_color(c.unwrap_or([0; 3]));
                ink.set(&[w], "w");
                if let Some(d) = dashes(a) {
                    let d: Vec<String> = d.into_iter().map(num).collect();
                    let _ = writeln!(ink.out, "[{}] 0 d", d.join(" "));
                }
                let h = w / 2.0;
                if line {
                    let y = b[1] + h;
                    ink.path(&[Point::new(b[0], y), Point::new(b[2], y)], false);
                } else {
                    ink.boxed([b[0] + h, b[1] + h, b[2] - h, b[3] - h]);
                }
                ink.out.push_str("S\n");
            }
            "Redact" => {
                let q = quads(a);
                ink.line_color(color(a, b"OC").unwrap_or([220, 0, 0]));
                ink.set(&[1.0], "w");
                if q.is_empty() {
                    ink.boxed(rect(a)?);
                }
                for [a, b, c, d] in q {
                    ink.path(&[a, b, d, c], true);
                }
                ink.out.push_str("S\n");
            }
            _ => return None,
        }
        Some(())
    }

    /// A form field: its value, and the box around it when it has no look at all.
    fn field<'a>(&mut self, a: &Dict<'a>, look: &Look<'a>) -> Option<()> {
        let kind = inherited(a, b"FT")?.into_name()?;
        let flag = |bit: u32| {
            let f = inherited(a, b"Ff").and_then(Object::into_number);
            f.is_some_and(|f| f.as_i64() >> (bit - 1) & 1 == 1)
        };
        let bare = matches!(look, Look::None);
        if let Look::Own(s) = look {
            // Filled in by a program that left the looks to us: there is an empty one.
            if kind.as_str() == "Btn" || writes(s) {
                return None;
            }
        } else if !bare {
            return None;
        }
        let whole = rect(a)?;
        let mk = a.get::<Dict<'a>>(b"MK");
        let ink = &mut self.ink;
        // Everything below is in the box's own upright coordinates.
        ink.set(&[1.0, 0.0, 0.0, 1.0, whole[0], whole[1]], "cm");
        let (mut w, mut h) = (whole[2] - whole[0], whole[3] - whole[1]);
        if !(w > 0.5 && h > 0.5) {
            return None;
        }
        let turn = mk.as_ref().and_then(|m| m.get::<i32>(b"R")).unwrap_or(0);
        match turn.rem_euclid(360) {
            90 => {
                ink.set(&[0.0, 1.0, -1.0, 0.0, w, 0.0], "cm");
                std::mem::swap(&mut w, &mut h);
            }
            180 => ink.set(&[-1.0, 0.0, 0.0, -1.0, w, h], "cm"),
            270 => {
                ink.set(&[0.0, -1.0, 1.0, 0.0, 0.0, h], "cm");
                std::mem::swap(&mut w, &mut h);
            }
            _ => {}
        }
        let b = [0.0, 0.0, w, h];
        let round = kind.as_str() == "Btn" && flag(16);
        let edge = mk.as_ref().and_then(|m| color(m, b"BC"));
        let line = if edge.is_some() { border(a) } else { 0.0 };
        let mut shown = false;
        if bare {
            let back = mk.as_ref().and_then(|m| color(m, b"BG"));
            let outline = |ink: &mut Ink| {
                let i = line / 2.0;
                let b = [i, i, w - i, h - i];
                if round { ink.ellipse(b) } else { ink.boxed(b) }
            };
            if let Some(c) = back {
                ink.fill_color(c);
                outline(ink);
                ink.out.push_str("f\n");
                shown = true;
            }
            if let Some(c) = edge.filter(|_| line > 0.0) {
                ink.line_color(c);
                ink.set(&[line], "w");
                outline(ink);
                ink.out.push_str("S\n");
                shown = true;
            }
        }
        let da = inherited(a, b"DA").and_then(|o| string(&o));
        let mut st = style(da.as_deref().or(self.da.as_deref()).unwrap_or_default());
        let align = inherited(a, b"Q")
            .and_then(Object::into_number)
            .map_or(0, |q| q.as_i64() as u32);
        let value = inherited(a, b"V");
        let pad = line.max(1.0) + 1.0;
        ink.boxed([pad / 2.0, pad / 2.0, w - pad / 2.0, h - pad / 2.0]);
        ink.out.push_str("W n\n");
        ink.out.push_str(&st.color);
        match kind.as_str() {
            "Tx" => {
                let mut s = string(&value?)?;
                if s.trim().is_empty() {
                    return shown.then_some(());
                }
                if flag(14) {
                    s = "•".repeat(s.chars().count());
                }
                let cells = inherited(a, b"MaxLen")
                    .and_then(Object::into_number)
                    .map_or(0, |n| n.as_i64().clamp(0, 1000));
                if flag(25) && cells > 0 && !flag(13) {
                    fit(&mut st.face, "", w, h);
                    let cell = w / cells as f64;
                    let y = (h - st.face.size) / 2.0 + st.face.size * 0.22;
                    let empty = cells - (s.chars().count() as i64).min(cells);
                    let skip = match align {
                        1 => empty / 2,
                        2 => empty,
                        _ => 0,
                    };
                    for (i, c) in s.chars().take(cells as usize).enumerate() {
                        let x = (skip as f64 + i as f64 + 0.5) * cell - st.face.width(c) / 2.0;
                        ink.write(c.encode_utf8(&mut [0; 4]), x, y, st.face);
                    }
                } else if flag(13) {
                    if st.face.size == 0.0 {
                        st.face.size = 12.0;
                        // As large as lets all of it be seen.
                        while st.face.size > 4.0
                            && st.face.wrap(&s, w - 2.0 * pad).len() as f64 * st.face.size * 1.16
                                > h - 2.0 * pad
                        {
                            st.face.size -= 1.0;
                        }
                    }
                    block(ink, &s, b, pad, st.face, align);
                } else {
                    row(ink, &s.replace('\n', " "), b, pad, &mut st.face, align);
                }
            }
            "Ch" => self.choice(a, value, b, pad, &mut st, align, flag(18))?,
            "Btn" if flag(17) => {
                let s = string(&mk?.get::<Object<'a>>(b"CA")?)?;
                row(ink, &s, b, pad, &mut st.face, 1);
            }
            "Btn" => {
                let on = a
                    .get::<Name<'a>>(b"AS")
                    .is_some_and(|s| s.as_str() != "Off");
                if !on {
                    return shown.then_some(());
                }
                let sign = mk
                    .and_then(|m| m.get::<PdfString<'a>>(b"CA"))
                    .and_then(|s| s.as_bytes().first().copied())
                    .unwrap_or(if round { b'l' } else { b'4' });
                let size = if st.face.size > 0.0 {
                    st.face.size
                } else {
                    w.min(h) * 0.8
                };
                // Widths of the marks forms use: tick, circle, cross, diamond, square, star.
                let wide = match sign {
                    b'4' => 0.846,
                    b'8' => 0.760,
                    b'u' => 0.788,
                    b'H' => 0.816,
                    b'n' => 0.761,
                    _ => 0.791,
                };
                let _ = writeln!(
                    ink.out,
                    "BT /Za {} Tf 1 0 0 1 {} {} Tm <{sign:02X}> Tj ET",
                    num(size),
                    num((w - wide * size) / 2.0),
                    num((h - 0.7 * size) / 2.0)
                );
            }
            _ => return shown.then_some(()),
        }
        Some(())
    }

    /// A list, open or folded up.
    #[allow(clippy::too_many_arguments)]
    fn choice<'a>(
        &mut self,
        a: &Dict<'a>,
        value: Option<Object<'a>>,
        b: [f64; 4],
        pad: f64,
        st: &mut Style,
        align: u32,
        folded: bool,
    ) -> Option<()> {
        let ink = &mut self.ink;
        // What is stored for a choice, and what it is called.
        let options: Vec<(String, String)> = match inherited(a, b"Opt") {
            Some(Object::Array(o)) => o
                .iter::<Object<'a>>()
                .take(10_000)
                .filter_map(|o| match o {
                    Object::Array(p) => {
                        let mut p = p.iter::<Object<'a>>();
                        let stored = string(&p.next()?)?;
                        let called = p.next().and_then(|o| string(&o));
                        Some((stored.clone(), called.unwrap_or(stored)))
                    }
                    o => string(&o).map(|s| (s.clone(), s)),
                })
                .collect(),
            _ => Vec::new(),
        };
        let chosen: Vec<String> = match value {
            Some(Object::Array(v)) => v
                .iter::<Object<'a>>()
                .take(10_000)
                .filter_map(|o| string(&o))
                .collect(),
            Some(o) => string(&o).into_iter().collect(),
            None => Vec::new(),
        };
        if folded {
            let v = chosen.first()?;
            let called = options.iter().find(|o| o.0 == *v).map_or(v, |o| &o.1);
            row(ink, called, b, pad, &mut st.face, align);
            return Some(());
        }
        if st.face.size == 0.0 {
            st.face.size = 12.0;
        }
        let step = st.face.size * 1.16;
        let from = a.get::<u32>(b"TI").unwrap_or(0) as usize;
        let mut top = b[3] - pad;
        for (stored, called) in options.iter().skip(from) {
            if top < pad {
                break;
            }
            if chosen.contains(stored) {
                ink.out.push_str("q\n");
                ink.fill_color([153, 193, 218]);
                ink.boxed([pad, top - step, b[2] - pad, top]);
                ink.out.push_str("f\nQ\n");
            }
            let y = top - st.face.size * 0.94;
            ink.write(called, pad + 1.0, y, st.face);
            top -= step;
        }
        Some(())
    }
}

/// Whether a form XObject shows text, or something that might.
fn writes(s: &Stream<'_>) -> bool {
    s.decoded().is_ok_and(|b| {
        let has = |w: &[u8]| b.windows(w.len()).any(|x| x == w);
        has(b"Tj") || has(b"TJ") || has(b" Do") || has(b"'") || has(b"BI")
    })
}

/// The size of a line that is left to the reader: fills the box.
fn fit(f: &mut Face, s: &str, w: f64, h: f64) {
    if f.size > 0.0 {
        return;
    }
    f.size = 1.0;
    let long = f.line(s).max(0.01);
    f.size = (h * 0.72).min(w / long).clamp(3.0, 144.0);
    if s.is_empty() {
        f.size = (h * 0.72).clamp(3.0, 144.0);
    }
}

/// One line, half way up the box.
fn row(ink: &mut Ink, s: &str, b: [f64; 4], pad: f64, f: &mut Face, align: u32) {
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    fit(f, s, w - 2.0 * pad - 2.0, h - pad);
    let room = w - 2.0 * pad - 2.0 - f.line(s);
    let x = b[0]
        + pad
        + 1.0
        + match align {
            1 => room / 2.0,
            2 => room,
            _ => 0.0,
        };
    ink.write(s, x, b[1] + (h - f.size) / 2.0 + f.size * 0.22, *f);
}

/// Lines from the top of the box on.
fn block(ink: &mut Ink, s: &str, b: [f64; 4], pad: f64, f: Face, align: u32) {
    let width = b[2] - b[0] - 2.0 * pad;
    if width <= 0.0 {
        return;
    }
    let mut y = b[3] - pad - f.size * 0.94;
    for l in f.wrap(s, width) {
        if y < b[1] - f.size {
            break;
        }
        let room = width - f.line(&l);
        let x = match align {
            1 => room / 2.0,
            2 => room,
            _ => 0.0,
        };
        ink.write(&l, b[0] + pad + x, y, f);
        y -= f.size * 1.16;
    }
}

/// The end of a line at `tip`, coming from `from`.
fn arrow(ink: &mut Ink, kind: &str, tip: Point, from: Point, w: f64) {
    let v = from - tip;
    let long = v.hypot();
    if long < 1e-6 {
        return;
    }
    let (v, size) = (v / long, 3.0 + 3.0 * w);
    let side = hayro::kurbo::Vec2::new(-v.y, v.x);
    match kind {
        "OpenArrow" | "ClosedArrow" | "ROpenArrow" | "RClosedArrow" => {
            let v = if kind.starts_with('R') { -v } else { v };
            let (a, b) = (
                tip + v * size + side * size * 0.5,
                tip + v * size - side * size * 0.5,
            );
            let closed = kind.contains("Closed");
            ink.path(&[a, tip, b], closed);
            ink.out.push_str(if closed { "B\n" } else { "S\n" });
        }
        "Butt" => {
            ink.path(&[tip + side * size * 0.5, tip - side * size * 0.5], false);
            ink.out.push_str("S\n");
        }
        "Slash" => {
            let s = (side + v * 0.6) * size * 0.5;
            ink.path(&[tip + s, tip - s], false);
            ink.out.push_str("S\n");
        }
        "Square" | "Circle" | "Diamond" => {
            let r = size * 0.4;
            let b = [tip.x - r, tip.y - r, tip.x + r, tip.y + r];
            match kind {
                "Square" => ink.boxed(b),
                "Circle" => ink.ellipse(b),
                _ => {
                    let p = [
                        Point::new(b[0], tip.y),
                        Point::new(tip.x, b[3]),
                        Point::new(b[2], tip.y),
                        Point::new(tip.x, b[1]),
                    ];
                    ink.path(&p, true);
                }
            }
            ink.out.push_str("B\n");
        }
        _ => {}
    }
}

/// Which of [`EAST`] to set `content` in: kana and hangul tell, the rest is Chinese.
fn script(said: impl Iterator<Item = char>) -> usize {
    for c in said {
        match u32::from(c) {
            0x3040..=0x30FF | 0xFF66..=0xFF9F => return 1,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => return 2,
            _ => {}
        }
    }
    0
}

/// What annotation `a` may have to write.
fn words<'a>(a: &Dict<'a>) -> String {
    let mut s = String::new();
    for key in [&b"V"[..], b"Contents", b"Opt"] {
        match inherited(a, key) {
            Some(Object::Array(l)) => {
                let all = l.iter::<Object<'a>>().take(200);
                all.filter_map(|o| string(&o)).for_each(|t| s.push_str(&t));
            }
            Some(o) => s.push_str(&string(&o).unwrap_or_default()),
            None => {}
        }
    }
    s
}

/// Page `index`'s missing looks as a page of its own; `None` when nothing is missing.
pub(crate) fn overlay(pdf: &Pdf, index: usize) -> Option<Pdf> {
    let page = pdf.pages().get(index)?;
    let list = page.raw().get::<Array<'_>>(b"Annots")?;
    let xref = pdf.xref();
    let form = xref
        .get::<Dict<'_>>(xref.root_id())
        .and_then(|c| c.get::<Dict<'_>>(b"AcroForm"));
    let mut p = Painter {
        ink: Ink::default(),
        da: form
            .and_then(|f| f.get::<Object<'_>>(b"DA"))
            .and_then(|o| string(&o)),
    };
    let mut said = String::new();
    for a in list.filter_iter::<Dict<'_>>().take(MAX_ANNOTATIONS) {
        if p.ink.out.len() > MOST {
            break;
        }
        let words = words(&a);
        if said.len() < 4096 && !words.is_ascii() {
            said.push_str(&words);
        }
        p.ink.east = script(said.chars());
        p.annotation(&a);
    }
    (!p.ink.out.is_empty())
        .then(|| Pdf::new(sheet(page, &p.ink)).ok())
        .flatten()
}

/// A PDF of one page like `page`, with `ink` on it.
fn sheet(page: &Page<'_>, ink: &Ink) -> Vec<u8> {
    let boxed = |r: hayro::hayro_syntax::object::Rect| {
        format!("[{} {} {} {}]", num(r.x0), num(r.y0), num(r.x1), num(r.y1))
    };
    let turn = match page.rotation() {
        Rotation::None => 0,
        Rotation::Horizontal => 90,
        Rotation::Flipped => 180,
        Rotation::FlippedHorizontal => 270,
    };
    let mut fonts = String::new();
    for (key, name) in LATIN {
        let encoding = if key == "Za" {
            ""
        } else {
            "/Encoding /WinAnsiEncoding"
        };
        let _ = write!(
            fonts,
            "/{key} << /Type /Font /Subtype /Type1 /BaseFont /{name} {encoding} >> "
        );
    }
    for (key, name, order, encoding) in EAST {
        let _ = write!(
            fonts,
            "/{key} << /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /{encoding} \
             /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} \
             /CIDSystemInfo << /Registry (Adobe) /Ordering ({order}) /Supplement 2 >> \
             /FontDescriptor << /Type /FontDescriptor /FontName /{name} /Flags 4 >> \
             /DW 1000 >>] >> "
        );
    }
    let mut states = String::new();
    for (i, (opacity, multiply)) in ink.states.iter().enumerate() {
        let k = num(f64::from(*opacity) / 100.0);
        let mode = if *multiply { "Multiply" } else { "Normal" };
        let _ = write!(states, "/G{i} << /ca {k} /CA {k} /BM /{mode} >> ");
    }
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox {} /CropBox {} /Rotate {turn} /UserUnit {} \
             /Contents 4 0 R /Resources << /Font << {fonts}>> /ExtGState << {states}>> >> >>",
            boxed(page.media_box()),
            boxed(page.crop_box()),
            crate::unit(page),
        ),
        crate::fixture::stream("", &ink.out),
    ];
    crate::fixture::raw(&objects)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_appearances() {
        let s = style("0.2 0.4 0.6 rg /HeBo 9.5 Tf");
        assert_eq!((s.face.latin, s.face.size), (1, 9.5));
        assert_eq!(s.color, "0.2 0.4 0.6 rg\n");
        let s = style("/Cour 0 Tf 0 g");
        assert_eq!((s.face.latin, s.face.size), (4, 0.0));
        assert_eq!(style("").color, "0 g\n");
        assert_eq!(style("/ZaDb 12 Tf").face.latin, 6);
    }

    #[test]
    fn lines_break_between_words_and_ideographs() {
        let f = Face {
            latin: 0,
            size: 10.0,
        };
        assert_eq!(f.wrap("one two three", 38.0), ["one two", "three"]);
        assert_eq!(f.wrap("一二三四五", 30.0), ["一二三", "四五"]);
        assert_eq!(f.wrap("a\nb", 100.0), ["a", "b"]);
        // A word too long for a line is cut.
        assert_eq!(f.wrap("mmmmmm", 26.0), ["mmm", "mmm"]);
        assert_eq!(f.wrap("ab 一二", 30.0), ["ab 一", "二"]);
    }
}
