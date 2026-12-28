//! Dimensions drawn from what they measure. AutoCAD keeps a picture of each in a block of its
//! own; other programs leave it out, and only the points and the style say what it looks like.

use kurbo::{Affine, Arc, BezPath, ParamCurve as _, Point, Shape as _, Vec2};
use specular_vector::{HAlign, Paragraph, Shape, Span, TextBlock, VAlign};

use crate::build::arrow;
use crate::doc::Ent;
use crate::geom;
use crate::text;
use crate::tokens::Group;

/// The variables of a dimension style that matter here, by their group codes.
#[derive(Clone, Debug)]
pub(crate) struct DimStyle {
    scale: f64,
    text: f64,
    arrow: f64,
    /// Between what is measured and the extension line.
    gap: f64,
    /// The extension line beyond the dimension line.
    beyond: f64,
    decimals: usize,
    /// Trailing zeros are left out.
    short: bool,
    comma: bool,
    factor: f64,
    /// Around the number: `<> mm`.
    post: Vec<u8>,
    /// Without the first or second extension line.
    without: [bool; 2],
}

impl Default for DimStyle {
    fn default() -> DimStyle {
        DimStyle {
            scale: 1.0,
            text: 2.5,
            arrow: 2.5,
            gap: 0.625,
            beyond: 1.25,
            decimals: 2,
            short: true,
            comma: false,
            factor: 1.0,
            post: Vec::new(),
            without: [false; 2],
        }
    }
}

impl DimStyle {
    /// The variables of the header by the codes a style gives them.
    pub fn code(name: &[u8]) -> Option<i32> {
        Some(match name {
            b"$DIMPOST" => 3,
            b"$DIMSCALE" => 40,
            b"$DIMASZ" => 41,
            b"$DIMEXO" => 42,
            b"$DIMEXE" => 44,
            b"$DIMSE1" => 75,
            b"$DIMSE2" => 76,
            b"$DIMZIN" => 78,
            b"$DIMTXT" => 140,
            b"$DIMLFAC" => 144,
            b"$DIMDEC" => 271,
            b"$DIMDSEP" => 278,
            _ => return None,
        })
    }

    pub fn set(&mut self, code: i32, g: &Group<'_>) {
        let size = |to: &mut f64| {
            let v = g.f64();
            if v > 0.0 && v.is_finite() {
                *to = v;
            }
        };
        match code {
            3 => self.post = g.tbytes().to_vec(),
            40 => size(&mut self.scale),
            41 => size(&mut self.arrow),
            42 => self.gap = g.f64().max(0.0),
            44 => self.beyond = g.f64().max(0.0),
            75 | 76 => self.without[(code - 75) as usize] = g.i64() != 0,
            78 => self.short = g.i64() & 8 != 0,
            140 => size(&mut self.text),
            144 => size(&mut self.factor),
            271 => self.decimals = g.i64().clamp(0, 8) as usize,
            278 => self.comma = g.i64() == i64::from(b','),
            _ => {}
        }
    }

    fn number(&self, v: f64) -> String {
        let mut s = format!("{v:.*}", self.decimals);
        if self.short && s.contains('.') {
            s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
        }
        if s == "-0" {
            s.remove(0);
        }
        match self.comma {
            true => s.replace('.', ","),
            false => s,
        }
    }
}

/// What a dimension comes to.
struct Drawn {
    lines: BezPath,
    arrows: Vec<Shape>,
    /// Where the text is when the file does not say, and which way it runs.
    text: Point,
    angle: f64,
    said: String,
}

/// The shapes of a dimension; `None`: of a kind that is not drawn, or its points make none.
pub(crate) fn shapes(
    e: &Ent<'_>,
    style: &DimStyle,
    font: Span,
    say: impl Fn(&[u8]) -> String,
) -> Option<Vec<Shape>> {
    let d = match e.i(70, 0) & 7 {
        0 | 1 => straight(e, style)?,
        2 | 5 => angular(e, style)?,
        3 | 4 => round(e, style)?,
        6 => ordinate(e, style)?,
        _ => return None,
    };
    let height = style.text * style.scale;
    // The number as the style wants it, inside what the drafter wrote around it.
    let around = |outer: String| match outer.contains("<>") {
        true => outer.replace("<>", &d.said),
        false if outer.trim().is_empty() => d.said.clone(),
        false => format!("{}{outer}", d.said),
    };
    let number = around(say(&style.post));
    let own = say(e.get(1).map_or(&b""[..], |g| g.bytes()));
    let text = match own.as_str() {
        "" => number,
        own => own.replace("<>", &number),
    };
    let mut lines = d.lines;
    let mut out = Vec::new();
    if !text.trim().is_empty() {
        let base = Span {
            height,
            ..font.clone()
        };
        let at = if e.has(11) && e.p2(11) != Point::ZERO {
            geom::ocs(e.extrusion(), 0.0) * e.p2(11)
        } else {
            d.text
        };
        let turn = match e.f(53, 0.0) {
            0.0 => upright(d.angle),
            own => own.to_radians(),
        };
        let paragraphs = text::mtext(&text, &base);
        let long = paragraphs.iter().map(chars).max().unwrap_or(0);
        lines = parted(&lines, at, turn, long as f64 * height * 0.4, height * 0.6);
        out.push(Shape::Text(Box::new(TextBlock {
            transform: Affine::translate(at.to_vec2()) * Affine::rotate(turn),
            halign: HAlign::Center,
            valign: VAlign::Middle,
            wrap: 0.0,
            fit: None,
            line_spacing: 1.0,
            paragraphs,
        })));
    }
    out.push(Shape::Stroke {
        path: lines,
        weight: 0,
        dash: None,
    });
    out.extend(d.arrows);
    Some(out)
}

fn chars(p: &Paragraph) -> usize {
    p.spans.iter().map(|s| s.text.chars().count()).sum()
}

/// Read from below or from the right, as text on a drawing is.
fn upright(a: f64) -> f64 {
    use std::f64::consts::{FRAC_PI_2, PI};
    let a = a.rem_euclid(PI);
    if a > FRAC_PI_2 + 1e-6 { a - PI } else { a }
}

/// The straight lines without what lies under the text.
fn parted(lines: &BezPath, at: Point, turn: f64, wide: f64, high: f64) -> BezPath {
    let into = Affine::rotate(-turn) * Affine::translate(-at.to_vec2());
    let mut out = BezPath::new();
    for s in lines.segments() {
        let kurbo::PathSeg::Line(l) = s else {
            out.move_to(s.start());
            out.push(s.as_path_el());
            continue;
        };
        out.move_to(l.p0);
        let (a, b) = (into * l.p0, into * l.p1);
        let along = (a.y - b.y).abs() < 1e-6 * (a.x - b.x).abs();
        let (from, to) = (a.x.min(b.x), a.x.max(b.x));
        if along && a.y.abs() < high && from < -wide && to > wide {
            let point = |x: f64| l.p0 + (l.p1 - l.p0) * ((x - a.x) / (b.x - a.x));
            let side = (b.x - a.x).signum() * wide;
            out.line_to(point(-side));
            out.move_to(point(side));
        }
        out.line_to(l.p1);
    }
    out
}

/// The value the file worked out, else ours.
fn measured(e: &Ent<'_>, ours: f64) -> f64 {
    Some(e.f(42, 0.0)).filter(|v| *v > 0.0).unwrap_or(ours)
}

/// Between two points, along a direction (rotated) or straight from one to the other
/// (aligned).
fn straight(e: &Ent<'_>, s: &DimStyle) -> Option<Drawn> {
    let (a, b, on) = (e.p2(13), e.p2(14), e.p2(10));
    let along = match e.i(70, 0) & 7 {
        1 => unit(b - a)?,
        _ => Vec2::from_angle(e.f(50, 0.0).to_radians()),
    };
    let foot = |p: Point| on + along * (p - on).dot(along);
    let feet = [foot(a), foot(b)];
    let mut lines = BezPath::new();
    let mut extend = |from: Point, to: Point, off: bool| {
        if let Some(u) = unit(to - from).filter(|_| !off) {
            line(
                &mut lines,
                from + u * s.gap * s.scale,
                to + u * s.beyond * s.scale,
            );
        }
    };
    extend(a, feet[0], s.without[0]);
    extend(b, feet[1], s.without[1]);
    let size = s.arrow * s.scale;
    let long = feet[0].distance(feet[1]);
    let u = unit(feet[1] - feet[0])?;
    let mut arrows = Vec::new();
    if long > 3.0 * size {
        line(&mut lines, feet[0], feet[1]);
        arrows.extend(arrow(feet[0], feet[1], size));
        arrows.extend(arrow(feet[1], feet[0], size));
    } else {
        // No room between: they point in from outside.
        let out = [feet[0] - u * size * 2.0, feet[1] + u * size * 2.0];
        line(&mut lines, out[0], out[1]);
        arrows.extend(arrow(feet[0], out[0], size));
        arrows.extend(arrow(feet[1], out[1], size));
    }
    let up = Vec2::from_angle(upright(u.atan2()) + std::f64::consts::FRAC_PI_2);
    Some(Drawn {
        lines,
        arrows,
        text: feet[0].midpoint(feet[1]) + up * s.text * s.scale,
        angle: u.atan2(),
        said: s.number(measured(e, long) * s.factor),
    })
}

/// A radius or a diameter.
fn round(e: &Ent<'_>, s: &DimStyle) -> Option<Drawn> {
    let (from, to) = (e.p2(10), e.p2(15));
    let across = e.i(70, 0) & 7 == 3;
    let u = unit(to - from)?;
    let size = s.arrow * s.scale;
    let mut lines = BezPath::new();
    line(&mut lines, from, to);
    let given = e.has(11) && e.p2(11) != Point::ZERO;
    let text = to + u * s.text * s.scale * 3.0;
    let at = if given { e.p2(11) } else { text };
    if at.distance(from) > to.distance(from) {
        line(&mut lines, to, at);
    }
    let mut arrows: Vec<Shape> = arrow(to, from, size).into_iter().collect();
    if across {
        arrows.extend(arrow(from, to, size));
    }
    let v = s.number(measured(e, from.distance(to)) * s.factor);
    Some(Drawn {
        lines,
        arrows,
        text,
        angle: u.atan2(),
        said: format!("{}{v}", if across { "%%c" } else { "R" }),
    })
}

/// Between two lines (their ends in 13, 14 and 15, 10) or around a vertex (15).
fn angular(e: &Ent<'_>, s: &DimStyle) -> Option<Drawn> {
    let (a, b) = (e.p2(13), e.p2(14));
    let lines_of = e.i(70, 0) & 7 == 2;
    let (centre, ends, on) = if lines_of {
        let (c, d) = (e.p2(15), e.p2(10));
        let (u, v) = (b - a, d - c);
        let k = u.cross(v);
        if k.abs() < 1e-12 {
            return None;
        }
        let centre = a + u * ((c - a).cross(v) / k);
        // The end of each line that lies further out.
        let far = |p: Point, q: Point| match p.distance(centre) > q.distance(centre) {
            true => p,
            false => q,
        };
        (centre, [far(a, b), far(c, d)], e.p2(16))
    } else {
        (e.p2(15), [a, b], e.p2(10))
    };
    let r = on.distance(centre);
    if r < 1e-9 {
        return None;
    }
    let tau = std::f64::consts::TAU;
    let angle = |p: Point| (p - centre).atan2();
    let (mut from, to) = (angle(ends[0]), angle(ends[1]));
    let mut sweep = (to - from).rem_euclid(tau);
    // The side the arc's own point is on.
    if (angle(on) - from).rem_euclid(tau) > sweep {
        from = to;
        sweep = tau - sweep;
    }
    let mut lines = BezPath::new();
    for (k, end) in ends.into_iter().enumerate() {
        let u = unit(end - centre)?;
        let edge = centre + u * r;
        if !s.without[k] && end.distance(centre) < r {
            line(
                &mut lines,
                end + u * s.gap * s.scale,
                edge + u * s.beyond * s.scale,
            );
        }
    }
    let arc = Arc::new(centre, (r, r), from, sweep, 0.0);
    lines.extend(arc.path_elements(r * 1e-4));
    let size = s.arrow * s.scale;
    let point = |t: f64| centre + Vec2::from_angle(t) * r;
    let step = (size * 1.05 / r).min(sweep / 2.0);
    let mut arrows: Vec<Shape> = arrow(point(from), point(from + step), size)
        .into_iter()
        .collect();
    arrows.extend(arrow(point(from + sweep), point(from + sweep - step), size));
    let middle = from + sweep / 2.0;
    let said = Some(e.f(42, 0.0)).filter(|v| *v > 0.0).unwrap_or(sweep);
    Some(Drawn {
        lines,
        arrows,
        text: centre + Vec2::from_angle(middle) * (r + s.text * s.scale),
        angle: middle + std::f64::consts::FRAC_PI_2,
        said: format!("{}%%d", s.number(said.to_degrees())),
    })
}

/// How far a point is from the origin, one way.
fn ordinate(e: &Ent<'_>, s: &DimStyle) -> Option<Drawn> {
    let (at, end) = (e.p2(13), e.p2(14));
    let x = e.i(70, 0) & 64 != 0;
    let u = unit(end - at)?;
    let mut lines = BezPath::new();
    line(&mut lines, at + u * s.gap * s.scale, end);
    let from = e.p2(10);
    let ours = if x { at.x - from.x } else { at.y - from.y };
    let way = if x {
        Vec2::new(0.0, 1.0)
    } else {
        Vec2::new(1.0, 0.0)
    };
    let way = if (end - at).dot(way) < 0.0 { -way } else { way };
    Some(Drawn {
        lines,
        arrows: Vec::new(),
        text: end + way * s.text * s.scale * 2.0,
        angle: way.atan2(),
        said: s.number(measured(e, ours.abs()) * s.factor),
    })
}

fn unit(v: Vec2) -> Option<Vec2> {
    let n = v.hypot();
    (n > 1e-9 && n.is_finite()).then(|| v / n)
}

fn line(p: &mut BezPath, a: Point, b: Point) {
    p.move_to(a);
    p.line_to(b);
}
