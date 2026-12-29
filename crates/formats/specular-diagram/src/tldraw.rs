//! tldraw's files (`.tldr`): JSON with a list of records: pages, shapes (each on a page or in
//! another shape, in the order of its `index`), pictures as data URLs, and what holds the ends
//! of arrows. Drawn cleanly, without the hand's wobble.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use specular_drawpage::kurbo::{Line, Vec2};
use specular_drawpage::{
    Affine, BezPath, HAlign, Image, ImageDecoder, Op, Point, Rect, Rgba, Shape, VAlign,
};

use crate::pen::{Bend, Font, Ink, Pen, Tip, measure, middle, way};
use crate::{Diagram, Error, MAX_ELEMENTS, base64, colour, data_url, drawio};

/// Its own white, a little warmer.
const PAPER: Rgba = [249, 250, 251, 255];
const DEEPEST: usize = 40;

/// Whether `d` is one of tldraw's files.
pub fn is_tldraw(d: &[u8]) -> bool {
    let h = String::from_utf8_lossy(&d[..d.len().min(1024)]);
    h.trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('{')
        && h.contains("\"tldrawFileFormatVersion\"")
}

/// Line, light, middling, of a note, of a marker.
fn colours(name: &str) -> [Rgba; 5] {
    let all = match name {
        "blue" => "#4465e9 #dce1f8 #6681ee #8aa3ff #10acff",
        "green" => "#099268 #d3e9e3 #39a785 #6fc896 #00ffc8",
        "grey" => "#9fa8b2 #eceef0 #bcc3c9 #c0cad3 #cbe7f1",
        "light-blue" => "#4ba1f1 #ddedfa #6fbbf8 #9bc4fd #00f4ff",
        "light-green" => "#4cb05e #dbf0e0 #65cb78 #98d08a #65f641",
        "light-red" => "#f87777 #f4dadb #fe9e9e #f7a5a1 #ff7fa3",
        "light-violet" => "#e085f4 #f5eafa #e9acf8 #dfb0f9 #ff88ff",
        "orange" => "#e16919 #f8e2d4 #f78438 #faa475 #ffa500",
        "red" => "#e03131 #f4dadb #e55959 #fc8282 #ff636e",
        "violet" => "#ae3ec9 #ecdcf2 #bd63d3 #db91fd #c77cff",
        "yellow" => "#f1ac4b #f9f0e6 #fecb92 #fed49a #fddd00",
        "white" => "#ffffff #f5f5f5 #ffffff #ffffff #ffffff",
        _ => "#1d1d1d #e8e8e8 #494949 #fce19c #fddd00",
    };
    let mut out = [[0, 0, 0, 255]; 5];
    for (o, c) in out.iter_mut().zip(all.split(' ')) {
        *o = colour(c).unwrap_or(*o);
    }
    out
}

fn f(v: &Value, k: &str) -> Option<f64> {
    v.get(k)?.as_f64().filter(|v| v.abs() < 1e8)
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn point(v: &Value) -> Option<Point> {
    Some(Point::new(f(v, "x")?, f(v, "y")?))
}

/// The one of four for its size.
fn size(p: &Value, of: [f64; 4]) -> f64 {
    let i = ["s", "m", "l", "xl"]
        .iter()
        .position(|n| *n == s(p, "size"));
    of[i.unwrap_or(1)]
}

/// Plain text, or the text of a tree of paragraphs.
fn text(p: &Value) -> String {
    fn walk(v: &Value, out: &mut String, deep: usize) {
        if let Some(t) = v.get("text").and_then(Value::as_str) {
            out.push_str(t);
        }
        let kind = s(v, "type");
        if kind == "hardBreak" {
            out.push('\n');
        }
        let kids = v.get("content").and_then(Value::as_array);
        for (i, c) in kids.into_iter().flatten().enumerate() {
            if deep > DEEPEST {
                return;
            }
            let own = s(c, "type");
            if matches!(own, "paragraph" | "heading" | "listItem" | "codeBlock")
                && !out.is_empty()
                && !(kind == "listItem" && i == 0)
            {
                out.push('\n');
            }
            if own == "listItem" {
                match kind {
                    "orderedList" => out.push_str(&format!("{}. ", i + 1)),
                    _ => out.push_str("\u{2022} "),
                }
            }
            walk(c, out, deep + 1);
        }
    }
    if let Some(t) = p.get("text").and_then(Value::as_str) {
        return t.to_owned();
    }
    let mut out = String::new();
    if let Some(t) = p.get("richText") {
        walk(t, &mut out, 0);
    }
    out
}

fn font(p: &Value, size: f64, colour: Rgba) -> Font {
    let family = match s(p, "font") {
        "serif" => "serif",
        "mono" => "monospace",
        _ => "Helvetica",
    };
    Font::new(family, size, colour)
}

struct Board<'a> {
    shapes: HashMap<&'a str, &'a Value>,
    kids: HashMap<&'a str, Vec<&'a Value>>,
    /// What an arrow's end is held by: the arrow, which end; the shape, and where in it.
    holds: HashMap<(&'a str, bool), (&'a str, Point)>,
    assets: HashMap<&'a str, &'a Value>,
    images: Option<ImageDecoder>,
    /// Points of a pen's stroke are kept as steps from one to the next.
    steps: bool,
    out: Diagram,
    left: usize,
}

/// Reads one of tldraw's files; each page of it is a page.
pub fn open_tldraw(d: &[u8], images: Option<ImageDecoder>) -> Result<Diagram, Error> {
    let v: Value =
        serde_json::from_slice(d).map_err(|e| Error::Malformed(format!("not valid JSON: {e}")))?;
    let records: Vec<&Value> = match v.get("records") {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::Object(o)) => o.values().collect(),
        _ => return Err(Error::Malformed("no records in it".into())),
    };
    let mut b = Board {
        shapes: HashMap::new(),
        kids: HashMap::new(),
        holds: HashMap::new(),
        assets: HashMap::new(),
        images,
        steps: v
            .pointer("/schema/sequences/com.tldraw.shape.draw")
            .and_then(Value::as_u64)
            .is_none_or(|v| v >= 4),
        out: Diagram {
            pages: Vec::new(),
            shapes: 0,
            connectors: 0,
            missing_pictures: 0,
            approximated: 0,
        },
        left: MAX_ELEMENTS,
    };
    let mut pages = Vec::new();
    for r in records {
        let id = s(r, "id");
        match s(r, "typeName") {
            "page" => pages.push(r),
            "asset" => {
                b.assets.insert(id, r);
            }
            "shape" => {
                b.shapes.insert(id, r);
                b.kids.entry(s(r, "parentId")).or_default().push(r);
            }
            "binding" => {
                let Some(p) = r.get("props") else { continue };
                let precise = p.get("isPrecise").and_then(Value::as_bool) != Some(false);
                let at = p
                    .get("normalizedAnchor")
                    .filter(|_| precise)
                    .and_then(point);
                let end = s(p, "terminal") == "end";
                let at = at.unwrap_or(Point::new(0.5, 0.5));
                b.holds.insert((s(r, "fromId"), end), (s(r, "toId"), at));
            }
            _ => {}
        }
    }
    let order = |a: &&Value, b: &&Value| -> Ordering { s(a, "index").cmp(s(b, "index")) };
    pages.sort_by(order);
    b.kids.values_mut().for_each(|k| k.sort_by(order));
    for p in pages {
        let mut pen = Pen::new();
        b.all(&mut pen, s(p, "id"), Affine::IDENTITY, 1.0, 0);
        b.out.pages.push(pen.page(s(p, "name"), PAPER));
    }
    if b.out.pages.is_empty() {
        return Err(Error::Malformed("no page in it".into()));
    }
    Ok(b.out)
}

/// The outline of a shape with sides, `w` by `h` from the origin.
fn outline(kind: &str, w: f64, h: f64) -> BezPath {
    let known = |name: &str, style: &str| drawio::outline(name, style, w, h).map(|o| o.0);
    let (rx, ry) = (w / 2.0, h / 2.0);
    // Corners on an ellipse, stretched to touch all four sides.
    let ring = |n: usize, inner: f64| {
        let turn = std::f64::consts::TAU / n as f64;
        let start = -std::f64::consts::FRAC_PI_2;
        let mut pts: Vec<Point> = (0..n)
            .map(|i| {
                let long = if inner < 1.0 && i % 2 == 1 {
                    inner
                } else {
                    1.0
                };
                let a = start + turn * i as f64;
                Point::new(a.cos() * long, a.sin() * long)
            })
            .collect();
        let b = way(&pts, Bend::Straight).bounding_box();
        for p in &mut pts {
            *p = Point::new((p.x - b.x0) / b.width() * w, (p.y - b.y0) / b.height() * h);
        }
        shut(&pts)
    };
    let slant = (w * 0.38).min(h * 0.6).min(w / 2.0);
    let pts = |p: &[(f64, f64)]| shut(&p.iter().map(|p| Point::from(*p)).collect::<Vec<_>>());
    // An arrow to the right in a box of one by one.
    let arrow = |turn: u8| {
        let head = if turn.is_multiple_of(2) {
            w.min(h) / w
        } else {
            w.min(h) / h
        };
        let x = (1.0 - head.clamp(0.0, 1.0) * 0.7).max(0.3);
        let all = [
            (0.0, 0.17),
            (x, 0.17),
            (x, 0.0),
            (1.0, 0.5),
            (x, 1.0),
            (x, 0.83),
            (0.0, 0.83),
        ];
        let all = all.map(|(a, b)| match turn {
            0 => (a * w, b * h),
            1 => (b * w, a * h),
            2 => ((1.0 - a) * w, b * h),
            _ => (b * w, (1.0 - a) * h),
        });
        pts(&all)
    };
    let found = match kind {
        "ellipse" => known("ellipse", ""),
        "oval" => known("terminator", ""),
        "diamond" => known("rhombus", ""),
        "cloud" => known("cloud", ""),
        "triangle" => Some(pts(&[(rx, 0.0), (w, h), (0.0, h)])),
        "trapezoid" => Some(pts(&[(slant, 0.0), (w - slant, 0.0), (w, h), (0.0, h)])),
        "rhombus" => Some(pts(&[(slant, 0.0), (w, 0.0), (w - slant, h), (0.0, h)])),
        "rhombus-2" => Some(pts(&[(0.0, 0.0), (w - slant, 0.0), (w, h), (slant, h)])),
        "pentagon" => Some(ring(5, 1.0)),
        "hexagon" => Some(ring(6, 1.0)),
        "octagon" => {
            let c = 1.0 / (2.0 + 2f64.sqrt());
            let (a, b) = (w * c, h * c);
            Some(pts(&[
                (a, 0.0),
                (w - a, 0.0),
                (w, b),
                (w, h - b),
                (w - a, h),
                (a, h),
                (0.0, h - b),
                (0.0, b),
            ]))
        }
        "star" => Some(ring(10, 0.5)),
        "arrow-right" => Some(arrow(0)),
        "arrow-down" => Some(arrow(1)),
        "arrow-left" => Some(arrow(2)),
        "arrow-up" => Some(arrow(3)),
        "heart" => {
            let mut p = BezPath::new();
            p.move_to((rx, h));
            p.curve_to((rx * 0.3, h * 0.75), (0.0, h * 0.55), (0.0, h * 0.28));
            p.curve_to((0.0, -h * 0.05), (rx * 0.8, -h * 0.12), (rx, h * 0.22));
            p.curve_to((rx * 1.2, -h * 0.12), (w, -h * 0.05), (w, h * 0.28));
            p.curve_to((w, h * 0.55), (rx * 1.7, h * 0.75), (rx, h));
            p.close_path();
            Some(p)
        }
        _ => None,
    };
    found.unwrap_or_else(|| Rect::new(0.0, 0.0, w, 2.0 * ry).to_path(0.1))
}

fn shut(pts: &[Point]) -> BezPath {
    let mut p = way(pts, Bend::Straight);
    p.close_path();
    p
}

fn tip(kind: &str, wide: f64) -> Tip {
    let long = wide * 4.0 + 4.0;
    Some(match kind {
        "arrow" => ("open", long, true),
        "triangle" => ("block", long, true),
        "inverted" => ("open", long, true),
        "square" => ("box", long * 0.8, true),
        "dot" => ("oval", long * 0.8, true),
        "diamond" => ("diamond", long, true),
        "pipe" | "bar" => ("baseDash", long * 1.2, true),
        _ => return None,
    })
}

/// A number of sixteen bits.
fn half(b: &[u8]) -> f64 {
    let v = u16::from_le_bytes([b[0], b[1]]);
    let sign = if v >> 15 == 1 { -1.0 } else { 1.0 };
    let part = f64::from(v & 0x3ff);
    match v >> 10 & 31 {
        0 => sign * part * 2f64.powi(-24),
        31 => f64::NAN,
        e => sign * (1.0 + part / 1024.0) * 2f64.powi(i32::from(e) - 15),
    }
}

impl<'a> Board<'a> {
    fn all(&mut self, pen: &mut Pen, of: &str, to: Affine, light: f64, deep: usize) {
        if deep > DEEPEST {
            return;
        }
        for v in self.kids.get(of).cloned().unwrap_or_default() {
            if self.left == 0 {
                return;
            }
            self.left -= 1;
            self.one(pen, v, to, light, deep);
        }
    }

    /// From a shape's own space to that of what it is in.
    fn place(v: &Value) -> Affine {
        let at = point(v).unwrap_or(Point::ZERO).to_vec2();
        Affine::translate(at) * Affine::rotate(f(v, "rotation").unwrap_or(0.0))
    }

    /// From a shape's own space to the page.
    fn whole(&self, v: &Value) -> Affine {
        let mut to = Self::place(v);
        let mut up = s(v, "parentId");
        for _ in 0..DEEPEST {
            let Some(p) = self.shapes.get(up) else { break };
            to = Self::place(p) * to;
            up = s(p, "parentId");
        }
        to
    }

    fn one(&mut self, pen: &mut Pen, v: &'a Value, to: Affine, light: f64, deep: usize) {
        let none = Value::Null;
        let p = v.get("props").unwrap_or(&none);
        let to = to * Self::place(v);
        let light = light * f(v, "opacity").unwrap_or(1.0).clamp(0.0, 1.0);
        let from = pen.ops.len();
        let look = colours(s(p, "color"));
        let scale = f(p, "scale").unwrap_or(1.0).clamp(0.01, 100.0);
        let wide = size(p, [2.0, 3.5, 5.0, 10.0]) * scale;
        let mut ink = Ink::new(None, look[0], wide);
        ink.fill = match s(p, "fill") {
            "semi" => Some([252, 255, 254, 255]),
            "solid" => Some(look[1]),
            "pattern" => Some(look[2]),
            "fill" | "lined-fill" => Some(look[0]),
            _ => None,
        };
        let full = ink.fill == Some(look[0]);
        match s(p, "dash") {
            "dashed" => ink = ink.dashed(&[2.0 * wide, 2.0 * wide]),
            "dotted" => ink = ink.dashed(&[0.1, 2.0 * wide]),
            _ => {}
        }
        let (w, h) = (
            f(p, "w").unwrap_or(0.0).max(0.0),
            f(p, "h").unwrap_or(0.0).max(0.0),
        );
        let words = text(p);
        let kind = s(v, "type");
        let mut kids = true;
        match kind {
            "geo" => {
                self.out.shapes += 1;
                let h = h + f(p, "growY").unwrap_or(0.0).max(0.0);
                let geo = s(p, "geo");
                pen.draw(to * outline(geo, w, h), &ink);
                let over = Ink {
                    fill: None,
                    ..ink.clone()
                };
                let all = Rect::new(0.0, 0.0, w, h);
                match geo {
                    "x-box" => {
                        for (a, b) in [((0.0, 0.0), (w, h)), ((w, 0.0), (0.0, h))] {
                            let ends = [to * Point::from(a), to * Point::from(b)];
                            pen.line(&ends, Bend::Straight, &over, [None, None]);
                        }
                    }
                    "check-box" => {
                        let half = w.min(h) * 0.35;
                        let c = all.center();
                        let run = [(-1.0, 0.1), (-0.2, 0.8), (1.0, -0.7)]
                            .map(|(x, y)| to * (c + Vec2::new(x, y) * half));
                        pen.line(&run, Bend::Straight, &over, [None, None]);
                    }
                    _ => {}
                }
                let name = s(p, "labelColor");
                let c = colours(if name.is_empty() { "black" } else { name })[0];
                let c = if full && c == look[0] { PAPER } else { c };
                let font = font(p, size(p, [18.0, 22.0, 26.0, 32.0]) * scale, c);
                let how = (across(p, "align", HAlign::Centre), down(p));
                pen.text(&words, all.inset(-8.0 * scale), &font, how, to, true);
            }
            "note" => {
                self.out.shapes += 1;
                let side = 200.0 * scale;
                let all = Rect::new(0.0, 0.0, side, side + f(p, "growY").unwrap_or(0.0) * scale);
                let shade = Ink {
                    fill: Some([0, 0, 0, 40]),
                    line: None,
                    width: 0.0,
                    dash: Vec::new(),
                };
                pen.draw(
                    to * (all + Vec2::new(0.0, 3.0 * scale)).to_path(0.1),
                    &shade,
                );
                let paper = Ink {
                    fill: Some(look[3]),
                    ..shade
                };
                pen.draw(to * all.to_path(0.1), &paper);
                let mut font = font(
                    p,
                    size(p, [18.0, 22.0, 26.0, 32.0]) * scale,
                    colours("black")[0],
                );
                font.size *= f(p, "fontSizeAdjustment")
                    .filter(|v| (0.1..=1.0).contains(v))
                    .unwrap_or(1.0);
                if let Some(c) = p
                    .get("labelColor")
                    .and_then(Value::as_str)
                    .filter(|c| *c != "black")
                {
                    font.colour = colours(c)[0];
                }
                let how = (across(p, "align", HAlign::Centre), down(p));
                pen.text(&words, all.inset(-16.0 * scale), &font, how, to, true);
            }
            "text" => {
                self.out.shapes += 1;
                let font = font(p, size(p, [18.0, 24.0, 36.0, 44.0]) * scale, look[0]);
                let own = p.get("autoSize").and_then(Value::as_bool) == Some(true);
                let room = if own { 1e5 } else { w.max(8.0) * scale };
                let size = measure(&words, &font, room);
                let wide = if own { size.0 + 2.0 } else { room };
                let at = Rect::new(0.0, 0.0, wide, size.1);
                let how = (across(p, "textAlign", HAlign::Left), VAlign::Top);
                pen.text(&words, at, &font, how, to, !own);
            }
            "draw" | "highlight" => {
                self.out.shapes += 1;
                self.stroke(pen, p, to, ink, wide, kind == "highlight", look);
            }
            "line" => {
                self.out.shapes += 1;
                let mut pts: Vec<&Value> = match p.get("points") {
                    Some(Value::Object(o)) => o.values().collect(),
                    Some(Value::Array(a)) => a.iter().collect(),
                    _ => Vec::new(),
                };
                pts.sort_by(|a, b| s(a, "index").cmp(s(b, "index")));
                let run: Vec<Point> = pts.into_iter().filter_map(point).map(|p| to * p).collect();
                let bend = if s(p, "spline") == "cubic" {
                    Bend::Smooth
                } else {
                    Bend::Straight
                };
                pen.line(&run, bend, &ink, [None, None]);
            }
            "arrow" => {
                self.out.connectors += 1;
                self.arrow(pen, v, p, to, &ink, &words, scale);
            }
            "frame" => {
                self.out.shapes += 1;
                kids = false;
                let all = Rect::new(0.0, 0.0, w, h);
                let edge = Ink::new(Some([255, 255, 255, 255]), [113, 118, 125, 255], 1.0);
                pen.draw(to * all.to_path(0.1), &edge);
                let name = s(p, "name");
                let name = if name.is_empty() { "Frame" } else { name };
                let small = Font::new("Helvetica", 12.0, [80, 85, 92, 255]);
                let at = Rect::new(0.0, -20.0, w.max(60.0), -4.0);
                pen.text(name, at, &small, (HAlign::Left, VAlign::Bottom), to, false);
                pen.ops.push(Op::PushClip {
                    path: to * all.to_path(0.1),
                    even_odd: false,
                });
                // What sticks out of the frame is not seen.
                let bounds = pen.bounds;
                self.all(pen, s(v, "id"), to, 1.0, deep + 1);
                pen.bounds = bounds;
                pen.ops.push(Op::Pop);
            }
            "image" => {
                self.out.shapes += 1;
                self.picture(pen, p, to, Rect::new(0.0, 0.0, w, h));
            }
            "group" => {}
            _ => {
                // Videos, bookmarks and pages from the web: their address, or their name.
                self.out.shapes += 1;
                self.out.approximated += 1;
                let (w, h) = (w.max(120.0), h.max(60.0));
                let all = Rect::new(0.0, 0.0, w, h);
                let edge = Ink::new(Some([240, 241, 243, 255]), [160, 165, 172, 255], 1.0);
                pen.draw(to * all.to_path(0.1), &edge);
                let asset = self
                    .assets
                    .get(s(p, "assetId"))
                    .and_then(|a| a.get("props"));
                let told = [s(p, "url"), s(asset.unwrap_or(&none), "name"), kind];
                let told = told.into_iter().find(|t| !t.is_empty()).unwrap_or("");
                let small = Font::new("Helvetica", 14.0, [80, 85, 92, 255]);
                pen.text(
                    told,
                    all.inset(-8.0),
                    &small,
                    (HAlign::Centre, VAlign::Middle),
                    to,
                    true,
                );
            }
        }
        if light < 1.0 && pen.ops.len() > from {
            pen.ops.insert(from, Op::PushOpacity(light as f32));
            pen.ops.push(Op::Pop);
        }
        if kids {
            self.all(pen, s(v, "id"), to, 1.0, deep + 1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke(
        &self,
        pen: &mut Pen,
        p: &Value,
        to: Affine,
        ink: Ink,
        wide: f64,
        marker: bool,
        look: [Rgba; 5],
    ) {
        let stretch = Vec2::new(f(p, "scaleX").unwrap_or(1.0), f(p, "scaleY").unwrap_or(1.0));
        let mut run: Vec<Point> = Vec::new();
        for seg in p
            .get("segments")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(b) = seg.get("path").and_then(Value::as_str).and_then(base64) {
                run.extend(self.steps(&b));
            }
            let pts = seg.get("points").and_then(Value::as_array);
            run.extend(pts.into_iter().flatten().filter_map(point));
        }
        let run: Vec<Point> = run
            .into_iter()
            .take(1_000_000)
            .map(|q| to * Point::new(q.x * stretch.x, q.y * stretch.y))
            .collect();
        let ink = if marker {
            // Wide and see-through.
            let [r, g, b, _] = look[4];
            let wide = size(p, [18.0, 24.0, 36.0, 44.0]) * 1.12 * wide.signum();
            Ink::new(None, [r, g, b, 90], wide)
        } else {
            ink
        };
        // A dot is a stroke that went nowhere.
        if let Some(c) = run
            .first()
            .filter(|c| run.iter().all(|q| q.distance(**c) < 1.0))
        {
            let dot = Rect::from_center_size(*c, (ink.width * 1.6, ink.width * 1.6));
            let full = Ink {
                fill: ink.line,
                line: None,
                width: 0.0,
                dash: Vec::new(),
            };
            pen.known("ellipse", "", dot, Affine::IDENTITY, &full);
            return;
        }
        if p.get("isClosed").and_then(Value::as_bool) == Some(true) && ink.fill.is_some() {
            let own = Ink {
                line: None,
                ..ink.clone()
            };
            pen.draw(shut(&run), &own);
        }
        pen.line(&run, Bend::Smooth, &ink, [None, None]);
    }

    /// Points packed in base64.
    fn steps(&self, b: &[u8]) -> Vec<Point> {
        let mut out = Vec::new();
        let mut rest = b;
        let mut at = Point::ZERO;
        if self.steps {
            let Some((first, more)) = b.split_at_checked(12) else {
                return out;
            };
            let v = |i: usize| {
                let b = [first[i], first[i + 1], first[i + 2], first[i + 3]];
                f64::from(f32::from_le_bytes(b))
            };
            at = Point::new(v(0), v(4));
            out.push(at);
            rest = more;
        }
        for c in rest.chunks_exact(6) {
            let q = Vec2::new(half(&c[..2]), half(&c[2..4]));
            at = if self.steps { at + q } else { q.to_point() };
            out.push(at);
        }
        out.retain(|p| p.is_finite() && p.x.abs() < 1e7 && p.y.abs() < 1e7);
        out
    }

    /// Where an end is that something holds: in it, and its outline on the page.
    fn held(&self, arrow: &str, end: bool) -> Option<(Point, BezPath)> {
        let (id, at) = self.holds.get(&(arrow, end))?;
        let v = self.shapes.get(id)?;
        let none = Value::Null;
        let p = v.get("props").unwrap_or(&none);
        let (mut w, mut h) = (f(p, "w").unwrap_or(0.0), f(p, "h").unwrap_or(0.0));
        let grow = f(p, "growY").unwrap_or(0.0);
        let scale = f(p, "scale").unwrap_or(1.0);
        match s(v, "type") {
            "note" => (w, h) = (200.0 * scale, (200.0 + grow) * scale),
            "text" => {
                let font = font(p, size(p, [18.0, 24.0, 36.0, 44.0]) * scale, PAPER);
                let own = p.get("autoSize").and_then(Value::as_bool) == Some(true);
                let room = if own { 1e5 } else { w * scale };
                let size = measure(&text(p), &font, room);
                (w, h) = (if own { size.0 } else { room }, size.1);
            }
            _ => h += grow,
        }
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let to = self.whole(v);
        let kind = if s(v, "type") == "geo" {
            s(p, "geo")
        } else {
            ""
        };
        Some((
            to * Point::new(at.x * w, at.y * h),
            to * outline(kind, w, h),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn arrow(
        &self,
        pen: &mut Pen,
        v: &Value,
        p: &Value,
        to: Affine,
        ink: &Ink,
        words: &str,
        scale: f64,
    ) {
        let id = s(v, "id");
        let own = |k: &str| p.get(k).and_then(point).map(|q| to * q);
        let held = [self.held(id, false), self.held(id, true)];
        let end = |i: usize, k: &str| held[i].as_ref().map(|h| h.0).or_else(|| own(k));
        let (Some(a), Some(b)) = (end(0, "start"), end(1, "end")) else {
            return;
        };
        let bend = f(p, "bend").unwrap_or(0.0);
        let v = b - a;
        let mut run = vec![a, b];
        let mut how = Bend::Straight;
        if s(p, "kind") == "elbow" {
            // There by the longer way, over by the shorter, halfway.
            let share = f(p, "elbowMidPoint").unwrap_or(0.5).clamp(0.0, 1.0);
            let (c, d) = if v.x.abs() >= v.y.abs() {
                let x = a.x + v.x * share;
                (Point::new(x, a.y), Point::new(x, b.y))
            } else {
                let y = a.y + v.y * share;
                (Point::new(a.x, y), Point::new(b.x, y))
            };
            run = vec![a, c, d, b];
        } else if bend.abs() > 1.0 && v.hypot() > 1.0 {
            let side = Vec2::new(-v.y, v.x) / v.hypot();
            // A bow through three points, in short pieces.
            let half = v.hypot() / 2.0;
            let r = (half * half + bend * bend) / (2.0 * bend);
            let c = a.midpoint(b) + side * (bend - r);
            let from = (a - c).atan2();
            let mid = (a.midpoint(b) + side * bend - c).atan2();
            let turn = (mid - from + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                - std::f64::consts::PI;
            let n = 48;
            run = (0..=n)
                .map(|i| {
                    let t = from + turn * 2.0 * f64::from(i) / f64::from(n);
                    c + Vec2::from_angle(t) * r.abs()
                })
                .collect();
            how = Bend::Smooth;
        }
        // It stops a little before what holds it.
        for h in &held {
            if let Some(h) = h {
                cut(&mut run, &h.1, 10.0 * scale);
            }
            run.reverse();
        }
        let heads = ["arrowheadStart", "arrowheadEnd"].map(|k| tip(s(p, k), ink.width));
        let straight = Ink {
            fill: None,
            ..ink.clone()
        };
        pen.line(&run, how, &straight, heads);
        if let Some((c, _)) = middle(&run).filter(|_| !words.trim().is_empty()) {
            let name = s(p, "labelColor");
            let c1 = colours(if name.is_empty() { "black" } else { name })[0];
            let font = font(p, size(p, [18.0, 20.0, 24.0, 28.0]) * scale, c1);
            let size = measure(words, &font, 400.0 * scale);
            let r = Rect::from_center_size(c, (size.0 + 4.0, size.1));
            let back = Ink {
                fill: Some(PAPER),
                line: None,
                width: 0.0,
                dash: Vec::new(),
            };
            pen.rect(r.inset(2.0), 0.0, &back);
            pen.text(
                words,
                r,
                &font,
                (HAlign::Centre, VAlign::Middle),
                Affine::IDENTITY,
                true,
            );
        }
    }

    fn picture(&mut self, pen: &mut Pen, p: &Value, to: Affine, r: Rect) {
        let asset = self
            .assets
            .get(s(p, "assetId"))
            .and_then(|a| a.get("props"));
        let image = asset
            .and_then(|a| data_url(s(a, "src")))
            .and_then(|b| Image::decode(self.images.as_ref()?, &b));
        let Some(image) = image.map(Arc::new) else {
            self.out.missing_pictures += 1;
            let edge = Ink::new(None, [160, 165, 172, 255], 1.0).dashed(&[4.0, 3.0]);
            pen.draw(to * r.to_path(0.1), &edge);
            return;
        };
        // The part that shows, as shares of the whole.
        let crop = p
            .get("crop")
            .and_then(|c| Some((point(c.get("topLeft")?)?, point(c.get("bottomRight")?)?)));
        let (a, b) = crop.unwrap_or((Point::ZERO, Point::new(1.0, 1.0)));
        let (sx, sy) = ((b.x - a.x).max(1e-3), (b.y - a.y).max(1e-3));
        let (w, h) = (r.width() / sx, r.height() / sy);
        let all = Rect::from_origin_size((-a.x * w, -a.y * h), (w, h));
        let bounds = pen.bounds;
        pen.ops.push(Op::PushClip {
            path: to * r.to_path(0.1),
            even_odd: false,
        });
        pen.picture(&image, all, to, 1.0);
        pen.ops.push(Op::Pop);
        pen.bounds = bounds;
        pen.room(to.transform_rect_bbox(r));
    }
}

/// Takes off the start of `run` what lies in `shape`, and `gap` more.
fn cut(run: &mut Vec<Point>, shape: &BezPath, gap: f64) {
    let mut last = None;
    for (i, w) in run.windows(2).enumerate() {
        let line = Line::new(w[0], w[1]);
        let hits = shape.segments().flat_map(|s| s.intersect_line(line));
        let far = hits
            .map(|h| h.line_t)
            .fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.max(t))));
        if let Some(t) = far {
            last = Some((i, t));
        }
    }
    let Some((i, t)) = last else { return };
    let at = run[i].lerp(run[i + 1], t);
    run.drain(..=i);
    run.insert(0, at);
    let mut left = gap;
    while run.len() > 1 && left > 0.0 {
        let long = run[0].distance(run[1]);
        if long > left {
            run[0] = run[0].lerp(run[1], left / long);
            break;
        }
        if run.len() == 2 {
            break;
        }
        left -= long;
        run.remove(0);
    }
}

fn across(p: &Value, k: &str, usual: HAlign) -> HAlign {
    match s(p, k) {
        "start" | "start-legacy" => HAlign::Left,
        "middle" | "middle-legacy" => HAlign::Centre,
        "end" | "end-legacy" => HAlign::Right,
        _ => usual,
    }
}

fn down(p: &Value) -> VAlign {
    match s(p, "verticalAlign") {
        "start" => VAlign::Top,
        "end" => VAlign::Bottom,
        _ => VAlign::Middle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(d: &[u8]) -> Diagram {
        let images: ImageDecoder = Arc::new(|_| Some((2, 2, vec![9; 16])));
        open_tldraw(d, Some(images)).unwrap()
    }

    #[test]
    fn a_board() {
        let d = include_bytes!("samples/board.tldr");
        assert!(is_tldraw(d));
        let got = board(d);
        let names: Vec<&str> = got.pages.iter().map(|p| &*p.name).collect();
        assert_eq!(names, ["First", "Second"]);
        assert_eq!((got.shapes, got.connectors), (20, 2));
        // A page from the web stands there by its address.
        assert_eq!((got.approximated, got.missing_pictures), (1, 0));
        let words: Vec<&str> = got.pages[0]
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::Text(t) => Some(&t.paragraphs),
                _ => None,
            })
            .flatten()
            .map(|p| &*p.runs[0].text)
            .collect();
        for t in [
            "Start",
            "Good?",
            "yes",
            "Remember",
            "\u{2022} two",
            "Plan",
            "inside",
            "lines",
        ] {
            assert!(words.contains(&t), "{t} in {words:?}");
        }
    }

    #[test]
    fn arrows_stop_at_what_they_point_to() {
        let mut run = vec![Point::ZERO, Point::new(100.0, 0.0)];
        cut(
            &mut run,
            &Rect::new(-20.0, -20.0, 20.0, 20.0).to_path(0.1),
            10.0,
        );
        assert_eq!(run, [Point::new(30.0, 0.0), Point::new(100.0, 0.0)]);
        let mut run = vec![Point::ZERO, Point::new(5.0, 0.0)];
        cut(
            &mut run,
            &Rect::new(-20.0, -20.0, 20.0, 20.0).to_path(0.1),
            10.0,
        );
        assert_eq!(run.len(), 2);
    }

    #[test]
    fn numbers_of_sixteen_bits() {
        let of = |v: u16| half(&v.to_le_bytes());
        assert_eq!(
            [0x3c00, 0xc000, 0x3800, 0, 1].map(of),
            [1.0, -2.0, 0.5, 0.0, 2f64.powi(-24)]
        );
    }

    #[test]
    fn every_outline_fills_its_box() {
        for k in "rectangle ellipse oval diamond cloud triangle trapezoid rhombus rhombus-2 \
                  pentagon hexagon octagon star arrow-right arrow-down arrow-left arrow-up heart \
                  x-box check-box"
            .split_whitespace()
        {
            let b = outline(k, 120.0, 80.0).bounding_box();
            assert!(b.x0.abs() < 8.0 && b.y0.abs() < 8.0, "{k} {b:?}");
            assert!(
                (b.x1 - 120.0).abs() < 8.0 && (b.y1 - 80.0).abs() < 8.0,
                "{k} {b:?}"
            );
        }
    }

    #[test]
    fn odd_files_are_harmless() {
        let d = include_bytes!("samples/board.tldr");
        for i in (0..d.len()).step_by(211) {
            let mut b = d.to_vec();
            b[i] = b'9';
            let _ = open_tldraw(&b, None);
        }
        // One in itself.
        let r = "{\"tldrawFileFormatVersion\":1,\"records\":[{\"typeName\":\"page\",\"id\":\"p\"},\
                 {\"typeName\":\"shape\",\"id\":\"a\",\"parentId\":\"a\",\"type\":\"group\"}]}";
        assert_eq!(board(r.as_bytes()).shapes, 0);
        assert!(open_tldraw(b"{}", None).is_err());
    }
}
