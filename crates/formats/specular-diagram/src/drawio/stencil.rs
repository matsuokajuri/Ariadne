//! Stencils: shapes written down as steps, those of draw.io's libraries (`library/`) and those a
//! file brings along (`shape=stencil(…)`).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use specular_drawpage::xml::{self, roxmltree::Node};
use specular_drawpage::{Cap, Join, Point, Rect, Rgba};

use super::canvas::{Canvas, Room};
use super::script::Script;
use crate::colour;

/// What `library/make.py` packed: a line for each stencil or script, its name first.
static LIBRARY: LazyLock<String> = LazyLock::new(|| {
    let raw = include_bytes!("library/library.gz");
    let text = specular_png::inflate_gzip(raw, 16 << 20).unwrap_or_default();
    String::from_utf8(text).unwrap_or_default()
});

static LINES: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| LIBRARY.lines().filter_map(|l| l.split_once('\t')).collect());

/// The stencil of a library by its name, read the first time it is asked for.
pub(super) fn named(name: &str) -> Option<Arc<Stencil>> {
    static READ: LazyLock<Mutex<HashMap<String, Option<Arc<Stencil>>>>> =
        LazyLock::new(Mutex::default);
    if !name.starts_with("mxgraph.") {
        return None;
    }
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(s) = read.get(name) {
        return s.clone();
    }
    let line = LINES.get(format!("={}", name.to_ascii_lowercase()).as_str())?;
    let s = Stencil::read(line).map(Arc::new);
    read.insert(name.to_owned(), s.clone());
    s
}

/// The drawing code of a shape by its name.
pub(super) fn script(name: &str) -> Option<Script> {
    let line = LINES.get(format!("!{name}").as_str())?;
    let (values, code) = line.split_once('\t')?;
    Script::read(values, code)
}

/// The stencil in a style: compressed XML in Base64.
pub(super) fn brought(packed: &str, room: &Room) -> Option<Stencil> {
    let most = room.bytes.get().min(4 << 20);
    let raw = specular_png::inflate_raw(&crate::base64(packed)?, most).ok()?;
    Room::spend(&room.bytes, raw.len());
    let text = crate::percent_decode(&String::from_utf8_lossy(&raw));
    let doc = xml::parse(&text).ok()?;
    let s = doc.root_element();
    if !s.has_tag_name("shape") {
        return None;
    }
    let num = |k: &str| s.attribute(k)?.trim().parse::<f64>().ok();
    let part = |k: &str| {
        let mut out = Vec::new();
        for n in s.children().filter(|n| n.has_tag_name(k)) {
            steps(n, 0, &mut out);
        }
        out
    };
    Some(Stencil {
        size: (num("w").unwrap_or(100.0), num("h").unwrap_or(100.0)),
        fixed: s.attribute("aspect") == Some("fixed"),
        width: match s.attribute("strokewidth") {
            Some("inherit") => None,
            _ => Some(num("strokewidth").unwrap_or(1.0)),
        },
        back: part("background"),
        front: part("foreground"),
    })
}

fn steps(n: Node, depth: u32, out: &mut Vec<Step>) {
    for e in n.children().filter(Node::is_element) {
        let a = |k: &str| e.attribute(k).unwrap_or("");
        let all = |keys: &[&str]| keys.iter().map(|k| a(k)).collect::<Vec<_>>().join(",");
        let token = match e.tag_name().name() {
            "path" => "P".to_owned(),
            "move" => format!("M{}", all(&["x", "y"])),
            "line" => format!("L{}", all(&["x", "y"])),
            "curve" => format!("C{}", all(&["x1", "y1", "x2", "y2", "x3", "y3"])),
            "quad" => format!("Q{}", all(&["x1", "y1", "x2", "y2"])),
            "arc" => {
                let keys = [
                    "rx",
                    "ry",
                    "x-axis-rotation",
                    "large-arc-flag",
                    "sweep-flag",
                    "x",
                    "y",
                ];
                format!("A{}", all(&keys))
            }
            "close" => "Z".to_owned(),
            "rect" => format!("R{}", all(&["x", "y", "w", "h"])),
            "roundrect" => format!("O{}", all(&["x", "y", "w", "h", "arcsize"])),
            "ellipse" => format!("E{}", all(&["x", "y", "w", "h"])),
            "fill" => "f".to_owned(),
            "stroke" => "s".to_owned(),
            "fillstroke" => "b".to_owned(),
            "fillcolor" => format!("c{}", a("color")),
            "strokecolor" => format!("k{}", a("color")),
            "fontcolor" => format!("t{}", a("color")),
            "fontsize" => format!("z{}", a("size")),
            "strokewidth" => format!("w{}", all(&["width", "fixed"])),
            "dashed" => format!("d{}", a("dashed")),
            "dashpattern" => format!("p{}", a("pattern").trim().replace(' ', ",")),
            "linejoin" => format!("j{}", a("join")),
            "linecap" => format!("e{}", a("cap")),
            "miterlimit" => format!("m{}", a("limit")),
            "alpha" => format!("a{}", a("alpha")),
            "fillalpha" => format!("x{}", a("alpha")),
            "strokealpha" => format!("y{}", a("alpha")),
            "save" => "S".to_owned(),
            "restore" => "U".to_owned(),
            "text" => format!("T{},{}", all(&["x", "y", "align", "valign"]), a("str")),
            _ => continue,
        };
        out.extend(Step::read(&token));
        if token == "P" && depth < 8 {
            steps(e, depth + 1, out);
        }
    }
}

pub(super) struct Stencil {
    size: (f64, f64),
    /// Keeps its proportions.
    fixed: bool,
    /// The width of its lines, where that is not the style's.
    width: Option<f64>,
    back: Vec<Step>,
    front: Vec<Step>,
}

enum Step {
    Begin,
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Curve(Point, Point, Point),
    Arc {
        radii: (f64, f64),
        turn: f64,
        large: bool,
        sweep: bool,
        to: Point,
    },
    Close,
    Rect(Rect),
    Round(Rect, f64),
    Ellipse(Rect),
    Paint(bool, bool),
    Fill(Option<Rgba>),
    Stroke(Option<Rgba>),
    Ink(Option<Rgba>),
    Size(f64),
    Width(f64, bool),
    Dashed(bool),
    Dashes(Vec<f64>),
    Join(Join),
    Cap(Cap),
    Miter(f64),
    Alpha(f64),
    FillAlpha(f64),
    StrokeAlpha(f64),
    Save,
    Restore,
    Text {
        at: Point,
        align: String,
        valign: String,
        words: String,
    },
}

impl Step {
    fn read(token: &str) -> Option<Step> {
        let kind = token.chars().next()?;
        let rest = token.get(1..)?;
        let v: Vec<f64> = rest
            .split(',')
            .map(|v| v.trim().parse().ok().filter(|v: &f64| v.is_finite()))
            .map(Option::unwrap_or_default)
            .collect();
        let n = |i: usize| v.get(i).copied().unwrap_or_default();
        let p = |i: usize| Point::new(n(i), n(i + 1));
        let rect = Rect::from_origin_size(p(0), (n(2), n(3)));
        Some(match kind {
            'P' => Step::Begin,
            'M' => Step::Move(p(0)),
            'L' => Step::Line(p(0)),
            'C' => Step::Curve(p(0), p(2), p(4)),
            'Q' => Step::Quad(p(0), p(2)),
            'A' => Step::Arc {
                radii: (n(0), n(1)),
                turn: n(2),
                large: n(3) != 0.0,
                sweep: n(4) != 0.0,
                to: p(5),
            },
            'Z' => Step::Close,
            'R' => Step::Rect(rect),
            'O' => Step::Round(rect, if n(4) == 0.0 { 15.0 } else { n(4) }),
            'E' => Step::Ellipse(rect),
            'f' => Step::Paint(true, false),
            's' => Step::Paint(false, true),
            'b' => Step::Paint(true, true),
            'c' => Step::Fill(colour(rest)),
            'k' => Step::Stroke(colour(rest)),
            't' => Step::Ink(colour(rest)),
            'z' => Step::Size(n(0)),
            'w' => Step::Width(n(0), n(1) == 1.0),
            'd' => Step::Dashed(n(0) == 1.0),
            'p' => Step::Dashes(v),
            'j' => Step::Join(match rest {
                "round" => Join::Round,
                "bevel" => Join::Bevel,
                _ => Join::Miter,
            }),
            'e' => Step::Cap(match rest {
                "round" => Cap::Round,
                "square" => Cap::Square,
                _ => Cap::Butt,
            }),
            'm' => Step::Miter(n(0)),
            'a' => Step::Alpha(n(0)),
            'x' => Step::FillAlpha(n(0)),
            'y' => Step::StrokeAlpha(n(0)),
            'S' => Step::Save,
            'U' => Step::Restore,
            'T' => {
                let mut parts = rest.splitn(5, ',').skip(2);
                let mut next = || parts.next().unwrap_or("").to_owned();
                Step::Text {
                    at: p(0),
                    align: next(),
                    valign: next(),
                    words: next(),
                }
            }
            _ => return None,
        })
    }
}

impl Stencil {
    fn read(line: &str) -> Option<Stencil> {
        let mut parts = line.split('\t');
        let mut head = parts.next()?.split(' ');
        let mut num = || head.next()?.parse::<f64>().ok();
        let size = (num()?, num()?);
        let fixed = head.next()? == "f";
        let width = head.next()?.parse().ok();
        // Only the words of a text have spaces, written `\`.
        let mut steps = || -> Vec<Step> {
            let all = parts.next().unwrap_or("").split(' ');
            all.filter_map(|t| match t.strip_prefix('T') {
                Some(_) => Step::read(&t.replace('\\', " ")),
                None => Step::read(t),
            })
            .collect()
        };
        Some(Stencil {
            size,
            fixed,
            width,
            back: steps(),
            front: steps(),
        })
    }

    /// Draws it into the box `r`.
    pub fn draw(&self, c: &mut Canvas<'_>, r: Rect) {
        let (w0, h0) = self.size;
        if w0 <= 0.0 || h0 <= 0.0 {
            return;
        }
        let (mut kx, mut ky) = (r.width() / w0, r.height() / h0);
        let mut at = r.origin();
        if self.fixed {
            let k = kx.min(ky);
            at += ((r.width() - w0 * k) / 2.0, (r.height() - h0 * k) / 2.0);
            (kx, ky) = (k, k);
        }
        let k = kx.min(ky);
        if let Some(w) = self.width {
            c.pen.width = w * k;
        }
        let p = |p: Point| Point::new(at.x + p.x * kx, at.y + p.y * ky);
        let b = |r: Rect| Rect::from_points(p(r.origin()), p(Point::new(r.x1, r.y1)));
        let all = self.back.iter().map(|s| (s, false));
        for (step, front) in all.chain(self.front.iter().map(|s| (s, true))) {
            match step {
                Step::Begin => c.begin(),
                Step::Move(a) => c.move_to(p(*a)),
                Step::Line(a) => c.line_to(p(*a)),
                Step::Quad(a, to) => c.quad_to(p(*a), p(*to)),
                Step::Curve(a, b, to) => c.curve_to(p(*a), p(*b), p(*to)),
                Step::Arc {
                    radii,
                    turn,
                    large,
                    sweep,
                    to,
                } => c.arc_to((radii.0 * kx, radii.1 * ky), *turn, *large, *sweep, p(*to)),
                Step::Close => c.close(),
                Step::Rect(r) => c.rect(b(*r)),
                Step::Round(r, by) => {
                    let r = b(*r);
                    c.round_rect(r, r.width().min(r.height()) * by / 100.0);
                }
                Step::Ellipse(r) => c.ellipse(b(*r)),
                Step::Paint(fill, stroke) => {
                    c.paint(*fill, *stroke);
                    // Only the ground throws a shadow.
                    if front {
                        c.shadow = false;
                    }
                }
                Step::Fill(v) => {
                    c.pen.fill = *v;
                    c.pen.gradient = None;
                }
                Step::Stroke(v) => c.pen.stroke = *v,
                Step::Ink(v) => c.pen.ink = *v,
                Step::Size(v) => c.pen.size = v * k,
                Step::Width(v, fixed) => c.pen.width = if *fixed { *v } else { v * k },
                Step::Dashed(v) => c.pen.dashed = *v,
                Step::Dashes(v) => c.pen.dashes = v.iter().map(|v| v * k).collect(),
                Step::Join(v) => c.pen.join = *v,
                Step::Cap(v) => c.pen.cap = *v,
                Step::Miter(v) => c.pen.miter = *v,
                Step::Alpha(v) => c.pen.alpha = *v,
                Step::FillAlpha(v) => c.pen.fill_alpha = *v,
                Step::StrokeAlpha(v) => c.pen.stroke_alpha = *v,
                Step::Save => c.save(),
                Step::Restore => c.restore(),
                Step::Text {
                    at,
                    align,
                    valign,
                    words,
                } => c.text(p(*at), words, align, valign),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_library_reads() {
        assert!(LINES.len() > 1600);
        for (name, line) in LINES.iter() {
            match name.strip_prefix('=') {
                Some(_) => {
                    let s = Stencil::read(line).unwrap();
                    let made = s.back.len() + s.front.len();
                    let written: usize = line
                        .split('\t')
                        .skip(1)
                        .map(|p| p.split(' ').filter(|t| !t.is_empty()).count())
                        .sum();
                    assert!(made == written && made > 0, "{name}");
                }
                None => assert!(script(&name[1..]).is_some(), "{name}"),
            }
        }
    }
}
