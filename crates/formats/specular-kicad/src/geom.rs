//! Shapes in scene millimetres (y up): lines of a width as filled outlines, arcs through
//! three points, pad outlines, and KiCad text as text blocks.

use std::f64::consts::PI;

use specular_vector::kurbo::{
    self, Affine, Arc, BezPath, Cap, Circle, Join, Point, Shape as _, Stroke, StrokeOpts, Vec2,
};
use specular_vector::{HAlign, Paragraph, Span, TextBlock, VAlign};

use crate::sexpr::Node;

/// Curve flattening tolerance, millimetres.
pub const TOLERANCE: f64 = 0.002;

/// A KiCad point (y down) in scene coordinates (y up).
pub fn pt(x: f64, y: f64) -> Point {
    Point::new(x, -y)
}

/// `(name x y …)` → its point in scene coordinates.
pub fn xy(n: &Node<'_>) -> Option<Point> {
    Some(pt(n.num(0)?, n.num(1)?))
}

/// The point of child `name` (`(start x y)`).
pub fn child_xy(n: &Node<'_>, name: &str) -> Option<Point> {
    xy(n.child(name)?)
}

/// `(at x y [angle])`: the point and the angle in degrees (counter-clockwise on screen).
pub fn at(n: &Node<'_>) -> (Point, f64) {
    match n.child("at") {
        Some(a) => (
            pt(a.num(0).unwrap_or(0.0), a.num(1).unwrap_or(0.0)),
            a.num(2).unwrap_or(0.0),
        ),
        None => (Point::ORIGIN, 0.0),
    }
}

/// `(image (at x y) (scale k) (data "…" …))` of a file of `version`: the picture around its
/// point. `None` when its bytes are not a picture.
pub fn image(n: &Node<'_>, version: u64) -> Option<specular_vector::Shape> {
    let mut data = Vec::new();
    for a in n.child("data")?.args() {
        data.extend(a.atom()?.bytes().filter(|b| !b.is_ascii_whitespace()));
    }
    let data = base64(&data)?;
    let (w, h, ppi) = png_size(&data).or_else(|| jpeg_size(&data))?;
    // Until 2023 every picture was taken to have 300 pixels an inch.
    let ppi = if version > 20_230_121 { ppi } else { 300.0 };
    let k = n.value_num("scale").filter(|k| *k > 0.0).unwrap_or(1.0) * 25.4 / ppi;
    let size = Vec2::new(f64::from(w) * k, f64::from(h) * k);
    let area = kurbo::Rect::from_center_size(at(n).0, size.to_size());
    Some(specular_vector::Shape::Picture {
        path: area.to_path(TOLERANCE),
        to: Affine::new([size.x, 0.0, 0.0, -size.y, area.x0, area.y1]),
        picture: std::sync::Arc::new(specular_vector::Picture::embedded(data)),
        opacity: 255,
    })
}

pub fn to_base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let v = c.iter().fold(0u32, |v, b| v << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..=c.len() {
            out.push(char::from(LETTERS[(v >> (18 - 6 * i)) as usize & 63]));
        }
    }
    out
}

pub(crate) fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut n) = (0u32, 0);
    for &c in text.iter().take_while(|c| **c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

/// The pixels an inch KiCad takes for `d` pixels a centimetre or an inch: 300 when the file
/// does not say.
fn ppi(d: f64) -> f64 {
    if d > 1.0 { d.round() } else { 300.0 }
}

/// Width, height and pixels an inch.
fn png_size(b: &[u8]) -> Option<(u32, u32, f64)> {
    let int = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    if !b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let (w, h) = (int(16)?, int(20)?);
    let mut density = 0.0;
    let mut i = 8;
    while let (Some(len), Some(kind)) = (int(i), b.get(i + 4..i + 8)) {
        if kind == b"IDAT" {
            break;
        }
        if kind == b"pHYs" && b.get(i + 16) == Some(&1) {
            // Kept as whole pixels a centimetre.
            density = f64::from(int(i + 8)? / 100) * 2.54;
        }
        i = i.checked_add(len as usize)?.checked_add(12)?;
    }
    (w > 0 && h > 0).then_some((w, h, ppi(density)))
}

fn jpeg_size(b: &[u8]) -> Option<(u32, u32, f64)> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let int = |at: usize| {
        Some(u32::from(u16::from_be_bytes(
            b.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let mut density = 0.0;
    let mut i = 2;
    loop {
        let (mark, len) = (*b.get(i + 1)?, int(i + 2)?);
        match mark {
            0xE0 if b.get(i + 4..i + 9) == Some(b"JFIF\0") => {
                let d = f64::from(int(i + 12)?);
                density = match b.get(i + 11)? {
                    1 => d,
                    2 => d * 2.54,
                    _ => 0.0,
                };
            }
            0xC0..=0xCF if !matches!(mark, 0xC4 | 0xC8 | 0xCC) => {
                let (h, w) = (int(i + 5)?, int(i + 7)?);
                return (w > 0 && h > 0).then_some((w, h, ppi(density)));
            }
            _ => {}
        }
        i = i.checked_add(len as usize)?.checked_add(2)?;
    }
}

/// A placement: translate to `p`, rotate by `deg` counter-clockwise.
pub fn place(p: Point, deg: f64) -> Affine {
    Affine::translate(p.to_vec2()) * Affine::rotate(deg.to_radians())
}

/// A filled line `width` wide with round ends from `a` to `b`.
pub fn capsule(a: Point, b: Point, width: f64) -> BezPath {
    let r = (width / 2.0).max(1e-6);
    let d = b - a;
    let len = d.hypot();
    if len < 1e-9 {
        return Circle::new(a, r).to_path(TOLERANCE);
    }
    let ang = d.y.atan2(d.x);
    let n = Vec2::new(-d.y, d.x) / len * r;
    let mut p = BezPath::new();
    p.move_to(a + n);
    p.line_to(b + n);
    p.extend(Arc::new(b, (r, r), ang + PI / 2.0, -PI, 0.0).append_iter(TOLERANCE));
    p.line_to(a - n);
    p.extend(Arc::new(a, (r, r), ang - PI / 2.0, -PI, 0.0).append_iter(TOLERANCE));
    p.close_path();
    p
}

/// The outline of `path` stroked `width` wide with round caps and joins.
pub fn outline(path: &BezPath, width: f64) -> BezPath {
    outline_dashed(path, width, None)
}

/// The lengths of the marks and gaps, in line widths, of a stroke of KiCad's `kind`.
pub fn dashes(kind: Option<&str>) -> Option<&'static [f64]> {
    match kind? {
        "dash" => Some(&[11.0, 4.0]),
        "dot" => Some(&[0.2, 4.0]),
        "dash_dot" => Some(&[11.0, 4.0, 0.2, 4.0]),
        "dash_dot_dot" => Some(&[11.0, 4.0, 0.2, 4.0, 0.2, 4.0]),
        _ => None,
    }
}

/// Dashes a stroke may have before it is drawn solid.
const MAX_DASHES: f64 = 20_000.0;

/// [`outline`] in the marks and gaps `dash` (line widths).
pub fn outline_dashed(path: &BezPath, width: f64, dash: Option<&[f64]>) -> BezPath {
    let width = width.max(1e-6);
    let mut style = Stroke::new(width)
        .with_caps(Cap::Round)
        .with_join(Join::Round);
    if let Some(d) = dash
        && path.perimeter(0.1) < MAX_DASHES * 4.0 * width
    {
        style = style.with_dashes(0.0, d.iter().map(|l| l * width));
    }
    kurbo::stroke(path.iter(), &style, &StrokeOpts::default(), TOLERANCE)
}

/// The circle through `a`, `m` and `b` as (centre, radius), when they are not in line.
pub fn circle3(a: Point, m: Point, b: Point) -> Option<(Point, f64)> {
    let d = 2.0 * (a.x * (m.y - b.y) + m.x * (b.y - a.y) + b.x * (a.y - m.y));
    if d.abs() < 1e-12 {
        return None;
    }
    let (a2, m2, b2) = (
        a.to_vec2().hypot2(),
        m.to_vec2().hypot2(),
        b.to_vec2().hypot2(),
    );
    let cx = (a2 * (m.y - b.y) + m2 * (b.y - a.y) + b2 * (a.y - m.y)) / d;
    let cy = (a2 * (b.x - m.x) + m2 * (a.x - b.x) + b2 * (m.x - a.x)) / d;
    let c = Point::new(cx, cy);
    Some((c, (a - c).hypot()))
}

/// The arc from `a` through `m` to `b` as a path (a line when they are in line).
pub fn arc3(a: Point, m: Point, b: Point) -> BezPath {
    let mut p = BezPath::new();
    p.move_to(a);
    append_arc3(&mut p, a, m, b);
    p
}

/// Appends the arc from the current point `a` through `m` to `b`.
pub fn append_arc3(p: &mut BezPath, a: Point, m: Point, b: Point) {
    let Some((c, r)) = circle3(a, m, b) else {
        p.line_to(b);
        return;
    };
    let ang = |q: Point| (q.y - c.y).atan2(q.x - c.x);
    let (sa, ma, ea) = (ang(a), ang(m), ang(b));
    let norm = |x: f64| x.rem_euclid(2.0 * PI);
    // Counter-clockwise sweep from a to b, and whether m lies on it.
    let ccw = norm(ea - sa);
    let sweep = if norm(ma - sa) <= ccw {
        ccw
    } else {
        ccw - 2.0 * PI
    };
    p.extend(Arc::new(c, (r, r), sa, sweep, 0.0).append_iter(TOLERANCE));
}

/// The arc around `c` starting at `start`, `deg` degrees counter-clockwise on screen (the
/// KiCad 5 form of arcs).
pub fn arc_angle(c: Point, start: Point, deg: f64) -> BezPath {
    let r = (start - c).hypot();
    let sa = (start.y - c.y).atan2(start.x - c.x);
    let mut p = BezPath::new();
    p.move_to(start);
    p.extend(Arc::new(c, (r, r), sa, deg.to_radians(), 0.0).append_iter(TOLERANCE));
    p
}

/// A closed polygon.
pub fn polygon(points: &[Point]) -> BezPath {
    let mut p = BezPath::new();
    for (i, q) in points.iter().enumerate() {
        if i == 0 {
            p.move_to(*q);
        } else {
            p.line_to(*q);
        }
    }
    if !points.is_empty() {
        p.close_path();
    }
    p
}

/// A rectangle `w` × `h` centred on the origin with corners rounded by `r`.
pub fn round_rect(w: f64, h: f64, r: f64) -> BezPath {
    let r = r.min(w.min(h) / 2.0).max(0.0);
    kurbo::RoundedRect::new(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0, r).to_path(TOLERANCE)
}

/// A stadium `w` × `h` centred on the origin (KiCad's oval).
pub fn oval(w: f64, h: f64) -> BezPath {
    if (w - h).abs() < 1e-9 {
        return Circle::new(Point::ORIGIN, w / 2.0).to_path(TOLERANCE);
    }
    let (a, b, t) = if w > h {
        let d = (w - h) / 2.0;
        (Point::new(-d, 0.0), Point::new(d, 0.0), h)
    } else {
        let d = (h - w) / 2.0;
        (Point::new(0.0, -d), Point::new(0.0, d), w)
    };
    capsule(a, b, t)
}

/// The points of a `(pts (xy …) (arc (start) (mid) (end)) …)` list as a path.
pub fn pts_path(pts: &Node<'_>, close: bool) -> BezPath {
    let mut p = BezPath::new();
    let mut first = true;
    for n in pts.lists() {
        match n.head() {
            Some("xy") => {
                if let Some(q) = xy(n) {
                    if first {
                        p.move_to(q);
                        first = false;
                    } else {
                        p.line_to(q);
                    }
                }
            }
            Some("arc") => {
                let (Some(a), Some(m), Some(b)) =
                    (child_xy(n, "start"), child_xy(n, "mid"), child_xy(n, "end"))
                else {
                    continue;
                };
                if first {
                    p.move_to(a);
                    first = false;
                } else {
                    p.line_to(a);
                }
                append_arc3(&mut p, a, m, b);
            }
            _ => {}
        }
    }
    if close && !first {
        p.close_path();
    }
    p
}

/// How KiCad text is set: `(effects (font (size h w) (thickness t) bold italic) (justify …)
/// hide)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    /// Glyph height and width, millimetres.
    pub size: (f64, f64),
    pub thickness: f64,
    pub bold: bool,
    pub italic: bool,
    pub halign: HAlign,
    pub valign: VAlign,
    pub mirror: bool,
    pub hidden: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Effects {
            size: (1.27, 1.27),
            thickness: 0.0,
            bold: false,
            italic: false,
            halign: HAlign::Center,
            valign: VAlign::Middle,
            mirror: false,
            hidden: false,
        }
    }
}

impl Effects {
    /// Reads the `effects` child of `n` (defaults when missing), with `hide` flags of `n`
    /// itself, its `(hide yes)` and the effects' own.
    pub fn of(n: &Node<'_>) -> Effects {
        let mut e = Effects::default();
        if let Some(fx) = n.child("effects") {
            if let Some(f) = fx.child("font") {
                if let Some(s) = f.child("size") {
                    let h = s.num(0).unwrap_or(1.27);
                    e.size = (h, s.num(1).unwrap_or(h));
                }
                e.thickness = f.value_num("thickness").unwrap_or(0.0);
                e.bold = f.yes("bold").unwrap_or(false);
                e.italic = f.yes("italic").unwrap_or(false);
            }
            if let Some(j) = fx.child("justify") {
                for a in j.args() {
                    match a.atom() {
                        Some("left") => e.halign = HAlign::Left,
                        Some("right") => e.halign = HAlign::Right,
                        Some("top") => e.valign = VAlign::Top,
                        Some("bottom") => e.valign = VAlign::Bottom,
                        Some("mirror") => e.mirror = true,
                        _ => {}
                    }
                }
            }
            e.hidden = fx.yes("hide").unwrap_or(false);
        }
        if let Some(h) = n.yes("hide") {
            e.hidden = h;
        }
        e
    }
}

/// A text block for `text` at `p`, `deg` degrees counter-clockwise, in `fx`'s size and
/// alignment (mirrored text read from the other side). `text` is marked up as KiCad 6 does
/// ([`marked`]).
pub fn text_block(text: &str, p: Point, deg: f64, fx: &Effects) -> TextBlock {
    let (h, w) = fx.size;
    let h = h.abs().max(1e-3);
    let mut transform = place(p, deg);
    if fx.mirror {
        transform *= Affine::scale_non_uniform(-1.0, 1.0);
    }
    let bold = fx.bold || fx.thickness > h * 0.18;
    TextBlock {
        transform,
        halign: fx.halign,
        valign: fx.valign,
        wrap: 0.0,
        fit: None,
        line_spacing: 1.0,
        paragraphs: text
            .split('\n')
            .map(|line| Paragraph {
                spans: marked(line.trim_end_matches('\r'))
                    .into_iter()
                    .map(|run| {
                        // Raised and lowered text is four fifths as high.
                        let k = if run.script == 0 { 1.0 } else { 0.8 };
                        let mut s = Span::new(run.text, 0, h * k);
                        s.width_factor = (w.abs() / h).clamp(0.1, 10.0);
                        s.bold = bold;
                        s.italic = fx.italic;
                        s.overline = run.over;
                        s.rise = match run.script {
                            0 => 0.0,
                            1.. => h * 0.35,
                            _ => h * -0.15,
                        };
                        s
                    })
                    .collect(),
                align: None,
            })
            .collect(),
    }
}

/// About where a block of text is drawn, judged by its letters' number: nothing is typeset
/// here, so it is generous.
pub fn text_area(t: &TextBlock) -> kurbo::Rect {
    let width = |p: &Paragraph| -> f64 {
        let spans = p.spans.iter();
        spans
            .map(|s| s.text.chars().count() as f64 * s.height * s.width_factor * 0.85)
            .sum()
    };
    let w = t.paragraphs.iter().map(width).fold(0.0, f64::max);
    let h = (t.paragraphs.iter().flat_map(|p| &p.spans)).fold(0.0, |h: f64, s| h.max(s.height));
    let more = t.paragraphs.len().saturating_sub(1) as f64 * h * 5.0 / 3.0 * t.line_spacing;
    let x = match t.halign {
        HAlign::Right => -w,
        HAlign::Center => -w / 2.0,
        _ => 0.0,
    };
    let (low, high) = match t.valign {
        VAlign::Baseline => (-more, h),
        VAlign::Bottom => (0.0, h + more),
        VAlign::Middle => (-(h + more) / 2.0, (h + more) / 2.0),
        VAlign::Top => (-h - more, 0.0),
    };
    let spare = h * 0.45;
    (t.transform).transform_rect_bbox(kurbo::Rect::new(x, low - spare, x + w, high + spare))
}

/// A run of text under one markup.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    /// Under a bar (`~{…}`).
    pub over: bool,
    /// Raised (`^{…}`, 1) or lowered (`_{…}`, -1).
    pub script: i8,
}

/// The characters KiCad writes by name in braces where they would mean something else.
const NAMED: [(&str, &str); 14] = [
    ("{dblquote}", "\""),
    ("{quote}", "'"),
    ("{lt}", "<"),
    ("{gt}", ">"),
    ("{backslash}", "\\"),
    ("{slash}", "/"),
    ("{bar}", "|"),
    ("{comma}", ","),
    ("{colon}", ":"),
    ("{space}", " "),
    ("{dollar}", "$"),
    ("{tab}", " "),
    ("{return}", " "),
    ("{brace}", "{"),
];

/// KiCad 6 text markup: `~{…}` a bar over it, `_{…}` and `^{…}` sub- and superscripts, and
/// characters written by name (`{slash}`).
pub fn marked(text: &str) -> Vec<Run> {
    let mut runs = vec![Run::default()];
    // What was in force outside each open brace.
    let mut open: Vec<(bool, i8)> = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let now = runs.last().map_or((false, 0), |r| (r.over, r.script));
        let mut turn = |to: (bool, i8)| {
            runs.push(Run {
                text: String::new(),
                over: to.0,
                script: to.1,
            });
        };
        if matches!(c, '~' | '_' | '^') && rest[1..].starts_with('{') {
            open.push(now);
            turn(match c {
                '~' => (true, now.1),
                '_' => (now.0, -1),
                _ => (now.0, 1),
            });
            rest = &rest[2..];
            continue;
        }
        if c == '}'
            && let Some(before) = open.pop()
        {
            turn(before);
            rest = &rest[1..];
            continue;
        }
        let (put, len) = NAMED
            .iter()
            .find(|(name, _)| rest.starts_with(name))
            .map_or((&rest[..c.len_utf8()], c.len_utf8()), |(name, is)| {
                (*is, name.len())
            });
        if let Some(r) = runs.last_mut() {
            r.text.push_str(put);
        }
        rest = &rest[len..];
    }
    let empty = runs.iter().all(|r| r.text.is_empty());
    runs.retain(|r| !r.text.is_empty());
    if empty {
        runs.push(Run::default());
    }
    runs
}

/// The text of [`marked`] runs alone.
pub fn plain(text: &str) -> String {
    marked(text).into_iter().map(|r| r.text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_of_absurd_sizes() {
        for (w, h, r) in [(-5e29, 1.0, 0.1), (1.0, 1.0, -1.0), (0.0, 0.0, 9.0)] {
            round_rect(w, h, r);
        }
        let b = round_rect(4.0, 2.0, 9.0).bounding_box();
        assert!((b.width() - 4.0).abs() < 1e-3 && (b.height() - 2.0).abs() < 1e-3);
    }

    #[test]
    fn arcs_go_through_their_middle_point() {
        let (a, m, b) = (
            Point::new(1.0, 0.0),
            Point::new(0.0, 1.0),
            Point::new(-1.0, 0.0),
        );
        let (c, r) = circle3(a, m, b).unwrap();
        assert!(c.distance(Point::ORIGIN) < 1e-9 && (r - 1.0).abs() < 1e-9);
        let bb = arc3(a, m, b).bounding_box();
        assert!(bb.y1 > 0.99 && bb.y0 > -1e-6, "{bb:?}");
        // The other way round, through the bottom.
        let bb = arc3(a, Point::new(0.0, -1.0), b).bounding_box();
        assert!(bb.y0 < -0.99 && bb.y1 < 1e-6, "{bb:?}");
    }

    #[test]
    fn capsules_and_ovals_have_their_size() {
        let c = capsule(Point::new(0.0, 0.0), Point::new(10.0, 0.0), 2.0).bounding_box();
        assert!((c.x0 + 1.0).abs() < 1e-3 && (c.x1 - 11.0).abs() < 1e-3);
        assert!((c.y0 + 1.0).abs() < 1e-3 && (c.y1 - 1.0).abs() < 1e-3);
        let o = oval(1.0, 3.0).bounding_box();
        assert!((o.height() - 3.0).abs() < 1e-3 && (o.width() - 1.0).abs() < 1e-3);
        assert!((capsule(Point::ORIGIN, Point::ORIGIN, 1.0).area().abs() - PI / 4.0).abs() < 1e-3);
    }

    #[test]
    fn markup_is_plain() {
        assert_eq!(plain("~{RESET}"), "RESET");
        assert_eq!(plain("V_{CC}"), "VCC");
        assert_eq!(plain("a~b"), "a~b");
        assert_eq!(plain("A{slash}B{C}"), "A/B{C}");
    }

    #[test]
    fn bars_and_scripts_are_kept() {
        let run = |text: &str, over, script| Run {
            text: text.into(),
            over,
            script,
        };
        assert_eq!(
            marked("R/~{W} V_{CC}^{+}"),
            [
                run("R/", false, 0),
                run("W", true, 0),
                run(" V", false, 0),
                run("CC", false, -1),
                run("+", false, 1),
            ]
        );
        assert_eq!(marked("~{A_{0}}")[1], run("0", true, -1));
        assert_eq!(marked(""), [Run::default()]);
        let t = text_block("~{CS}", Point::ORIGIN, 0.0, &Effects::default());
        assert!(t.paragraphs[0].spans[0].overline);
    }
}
