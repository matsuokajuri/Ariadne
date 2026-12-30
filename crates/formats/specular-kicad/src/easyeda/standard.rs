//! The standard edition: one JSON document whose shapes are lines of text, their fields set
//! apart by `~`. Ten mils to the unit, y down.

use std::collections::HashSet;

use serde_json::Value;
use specular_vector::kurbo::{Affine, BezPath, Circle, Ellipse, Point, Shape as _, Vec2};
use specular_vector::{Color, HAlign, SheetKind, VAlign, VectorScene};

use super::{
    DRAWN, Edition, JOINTS, LABELS, NAMES, PARTS, PINS, Pages, TEN_MILS, WIRES, colour, face, seen,
    written,
};
use crate::altium::paint::{Face, Stand, through};
use crate::geom::{TOLERANCE, oval, place, polygon, round_rect};
use crate::{Error, Limits};

/// How far one document may lie in another.
const DEEP: usize = 6;

/// Whether a JSON file, by its first bytes, may be one: a kind of document and its shapes.
pub fn is_standard(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&head[..head.len().min(64 << 10)]);
    let has = |w: &str| text.contains(w);
    text.trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('{')
        && (has("\"docType\"") || has("\\\"docType\\\""))
        && (has("\"editorVersion\"")
            || has("\\\"editorVersion\\\"")
            || has("\"dataStr\"")
            || has("\"canvas\":\"CA~")
            || has("\"canvas\": \"CA~"))
}

/// One document: a page.
struct Doc {
    kind: i64,
    title: String,
    head: (f64, f64),
    shapes: Vec<String>,
    layers: Vec<String>,
}

fn whole(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn real(v: Option<&Value>) -> f64 {
    let n = match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    n.filter(|n: &f64| n.is_finite()).unwrap_or(0.0)
}

/// The documents in `v`, the ones it holds included.
fn gather(v: &Value, title: &str, deep: usize, out: &mut Vec<Doc>) {
    if deep > DEEP {
        return;
    }
    let own;
    let v = match v {
        Value::String(s) if s.trim_start().starts_with('{') => match serde_json::from_str(s) {
            Ok(inner) => {
                own = inner;
                &own
            }
            Err(_) => return,
        },
        v => v,
    };
    let Value::Object(o) = v else {
        return;
    };
    let named = |o: &serde_json::Map<String, Value>| {
        let t = o.get("title").and_then(Value::as_str).unwrap_or_default();
        t.trim().to_owned()
    };
    let head = o.get("head").and_then(Value::as_object);
    let title = [
        named(o),
        head.map(|h| {
            let about = h.get("c_para").and_then(Value::as_object);
            let of = |k: &str| about?.get(k)?.as_str();
            // A symbol says which footprint it has, too.
            let own = match h.get("docType").and_then(whole) {
                Some(2) => of("name").or_else(|| of("package")),
                _ => of("package").or_else(|| of("name")),
            };
            let own = own.unwrap_or_default();
            [named(h), own.to_owned()]
                .into_iter()
                .find(|t| !t.is_empty())
        })
        .and_then(|t| t)
        .unwrap_or_default(),
        title.to_owned(),
    ]
    .into_iter()
    .find(|t| !t.is_empty())
    .unwrap_or_default();
    if let Some(Value::Array(shapes)) = o.get("shape") {
        let list = |v: Option<&Value>| -> Vec<String> {
            let all = v.and_then(Value::as_array).map(Vec::as_slice);
            let all = all.unwrap_or_default().iter();
            all.filter_map(|s| s.as_str().map(str::to_owned)).collect()
        };
        let kind = o.get("docType").and_then(whole);
        let kind = kind.or_else(|| whole(head?.get("docType")?)).unwrap_or(0);
        let at = |k: &str| real(head.and_then(|h| h.get(k)));
        out.push(Doc {
            kind,
            title,
            head: (at("x"), at("y")),
            shapes: (shapes.iter())
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect(),
            layers: list(o.get("layers")),
        });
        return;
    }
    if let Some(Value::Array(all)) = o.get("schematics") {
        for v in all {
            gather(v, &title, deep + 1, out);
        }
    }
    for k in ["dataStr", "result", "packageDetail"] {
        if let Some(v) = o.get(k) {
            gather(v, &title, deep + 1, out);
        }
    }
}

type Fields<'a> = &'a [&'a str];

fn at<'a>(f: Fields<'a>, i: usize) -> &'a str {
    f.get(i).copied().unwrap_or_default().trim()
}

fn num(f: Fields<'_>, i: usize) -> Option<f64> {
    let n: f64 = at(f, i).trim_end_matches("px").parse().ok()?;
    n.is_finite().then_some(n)
}

fn len(f: Fields<'_>, i: usize) -> f64 {
    num(f, i).unwrap_or(0.0)
}

fn spot(f: Fields<'_>, i: usize) -> Option<Point> {
    Some(Point::new(num(f, i)?, num(f, i + 1)?))
}

fn points(s: &str) -> Vec<Point> {
    let all: Vec<f64> = s
        .split([' ', ','])
        .filter(|w| !w.is_empty())
        .map_while(|w| w.parse().ok())
        .collect();
    (all.as_chunks::<2>().0.iter())
        .map(|[x, y]| Point::new(*x, *y))
        .collect()
}

fn path(s: &str) -> Option<BezPath> {
    let p = BezPath::from_svg(s.trim()).ok()?;
    (!p.elements().is_empty()).then_some(p)
}

/// Height of capitals, in units: `9pt`, `12px` or a number.
fn cap(s: &str) -> f64 {
    let s = s.trim();
    let (n, k) = match s.strip_suffix("pt") {
        Some(n) => (n, 4.0 / 3.0),
        None => (s.trim_end_matches("px"), 1.0),
    };
    let em = n.trim().parse().ok().filter(|n: &f64| *n > 0.0);
    em.unwrap_or(9.0) * k * 0.72
}

fn side(s: &str) -> HAlign {
    match s.trim() {
        "middle" => HAlign::Center,
        "end" => HAlign::Right,
        _ => HAlign::Left,
    }
}

/// The matrix of `scale(1,-1) translate(…) rotate(…)`, as SVG has it.
fn moved(s: &str) -> Affine {
    let mut m = Affine::IDENTITY;
    for part in s.split(')') {
        let Some((name, n)) = part.split_once('(') else {
            continue;
        };
        let n: Vec<f64> = n
            .split([',', ' '])
            .filter(|w| !w.is_empty())
            .map_while(|w| w.parse().ok())
            .collect();
        let name = name.trim_matches([' ', ',']);
        m *= match (name, &n[..]) {
            ("translate", [x]) => Affine::translate((*x, 0.0)),
            ("translate", [x, y, ..]) => Affine::translate((*x, *y)),
            ("scale", [k]) => Affine::scale(*k),
            ("scale", [x, y, ..]) => Affine::scale_non_uniform(*x, *y),
            ("rotate", [a, x, y, ..]) => Affine::rotate_about(a.to_radians(), Point::new(*x, *y)),
            ("rotate", [a, ..]) => Affine::rotate(a.to_radians()),
            ("matrix", [a, b, c, d, e, f, ..]) => Affine::new([*a, *b, *c, *d, *e, *f]),
            _ => Affine::IDENTITY,
        };
    }
    m
}

struct Reader {
    all: Pages,
    /// Units of the page to millimetres, y up.
    to: Affine,
    nets: HashSet<String>,
}

/// The JSON of a schematic, a symbol, a board or a footprint.
pub fn scene(data: &[u8], limits: &Limits) -> Result<VectorScene, Error> {
    if !is_standard(data) {
        return Err(Error::NotThisFormat);
    }
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    let root: Value = serde_json::from_slice(data)
        .map_err(|e| Error::Truncated(format!("the JSON does not hold together: {e}")))?;
    let mut docs = Vec::new();
    gather(&root, "", 0, &mut docs);
    if docs.is_empty() {
        return Err(Error::NotThisFormat);
    }
    let mut r = Reader {
        all: Pages::new(limits, Edition::Standard),
        to: Affine::IDENTITY,
        nets: HashSet::new(),
    };
    let title = root.get("title").and_then(Value::as_str);
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    let several = docs.len() > 1;
    for d in docs.iter().take(limits.sheets) {
        let name = |plain: &str| match d.title.is_empty() || !several {
            true => plain.to_owned(),
            false => d.title.clone(),
        };
        let (x, y) = d.head;
        match d.kind {
            3 | 4 | 14 => {
                r.to = Affine::scale_non_uniform(TEN_MILS, -TEN_MILS) * Affine::translate((-x, -y));
                r.layers(&d.layers);
                for s in &d.shapes {
                    r.board(s);
                }
                r.all
                    .board(&name(if d.kind == 3 { "Board" } else { "Footprint" }));
            }
            _ => {
                r.to = Affine::scale_non_uniform(TEN_MILS, -TEN_MILS);
                for s in &d.shapes {
                    r.sheet(s);
                }
                let plain = if d.kind == 2 { "Symbol" } else { "Schematic" };
                r.all.end(&name(plain), SheetKind::Layout);
            }
        }
    }
    if docs.len() > limits.sheets {
        r.all.p.warn("too many sheets: the rest is left out");
    }
    r.all.scene(title.map(str::to_owned), r.nets.len())
}

impl Reader {
    fn net(&mut self, name: &str) {
        if !name.trim().is_empty() && !self.nets.contains(name.trim()) {
            self.nets.insert(name.trim().to_owned());
        }
    }

    // ---- schematics and symbols

    fn sheet(&mut self, record: &str) {
        let whole = record.trim_start().starts_with("LIB~");
        for (i, line) in record.split("#@$").enumerate() {
            if self.all.p.full() {
                return;
            }
            let line = line.trim();
            if i == 0 && whole {
                self.all.p.count("component");
            } else if !line.is_empty() {
                self.drawing(line, if whole { PARTS } else { DRAWN });
            }
        }
    }

    /// A shape of a schematic. `own`: the layer of what is only drawn.
    fn drawing(&mut self, line: &str, own: u32) {
        let f: Vec<&str> = line.split('~').collect();
        let f = &f[..];
        let done = match f[0] {
            "PL" | "PG" => {
                let q = points(at(f, 1));
                let p = match f[0] {
                    "PG" => polygon(&q),
                    _ => through(&q),
                };
                self.styled(own, p, f, 2);
                true
            }
            "PT" => path(at(f, 1)).map(|p| self.styled(own, p, f, 2)).is_some(),
            "A" => path(at(f, 1)).map(|p| self.styled(own, p, f, 3)).is_some(),
            "R" => self.rect(own, f).is_some(),
            "E" => self.ellipse(own, f).is_some(),
            "AR" => {
                let i = f.iter().position(|s| s.trim().starts_with('M'));
                i.and_then(|i| {
                    let c = colour(at(f, i + 1)).unwrap_or(Color::Foreground);
                    self.painted(own, path(at(f, i))?, Some(c), 0.0, None, Some(c));
                    Some(())
                })
                .is_some()
            }
            "W" => {
                self.all.p.count("wire");
                self.styled(WIRES, through(&points(at(f, 1))), f, 2);
                true
            }
            "B" => {
                self.styled(WIRES, through(&points(at(f, 1))), f, 2);
                true
            }
            "BE" => match (spot(f, 2), spot(f, 4)) {
                (Some(a), Some(b)) => {
                    let c = self.all.p.color(WIRES);
                    self.painted(WIRES, through(&[a, b]), Some(c), 1.0, None, None);
                    true
                }
                _ => false,
            },
            "J" => spot(f, 1)
                .map(|c| {
                    let r = num(f, 3).filter(|r| *r > 0.0).unwrap_or(2.5);
                    let dot = Circle::new(c, r).to_path(TOLERANCE);
                    let color = colour(at(f, 4)).unwrap_or(self.all.p.color(JOINTS));
                    self.painted(JOINTS, dot, None, 0.0, None, Some(color));
                })
                .is_some(),
            "O" => spot(f, 1)
                .map(|c| {
                    let cross = path(at(f, 4)).unwrap_or_else(|| {
                        let d = |x: f64, y: f64| c + Vec2::new(x, y) * 4.0;
                        let mut p = through(&[d(-1.0, -1.0), d(1.0, 1.0)]);
                        p.extend(through(&[d(-1.0, 1.0), d(1.0, -1.0)]));
                        p
                    });
                    let color = colour(at(f, 5)).unwrap_or(Color::Rgb(51, 204, 51));
                    self.painted(WIRES, cross, Some(color), 1.0, None, None);
                })
                .is_some(),
            "N" => self.label(f).is_some(),
            "T" => self.text(own, f).is_some(),
            "F" => self.flag(line).is_some(),
            "P" => self.pin(line).is_some(),
            "I" => self.image(f, [1, 3, 6], 9).is_some(),
            "Pimage" => self.image(f, [6, 8, 10], usize::MAX).is_some(),
            _ => false,
        };
        if !done {
            self.all.unknown += 1;
        }
    }

    /// `p` with the colour, width, dashes and filling of the fields from `i`.
    fn styled(&mut self, layer: u32, p: BezPath, f: Fields<'_>, i: usize) {
        let line = colour(at(f, i)).map(seen);
        let width = num(f, i + 1).unwrap_or(1.0);
        let dash: Option<&[f64]> = match at(f, i + 2) {
            "1" | "dashed" => Some(&[8.0, 5.0]),
            "2" | "dotted" => Some(&[2.0, 3.0]),
            "3" | "dashdot" => Some(&[8.0, 4.0, 2.0, 4.0]),
            _ => None,
        };
        let inside = colour(at(f, i + 3));
        self.painted(layer, p, line, width, dash, inside);
    }

    fn painted(
        &mut self,
        layer: u32,
        p: BezPath,
        line: Option<Color>,
        width: f64,
        dash: Option<&[f64]>,
        inside: Option<Color>,
    ) {
        let p = self.to * p;
        if let Some(c) = inside {
            self.all.p.fill(layer, c, p.clone());
        }
        if let Some(c) = line {
            self.all.p.line(layer, c, p, width * TEN_MILS, dash);
        }
    }

    fn rect(&mut self, layer: u32, f: Fields<'_>) -> Option<()> {
        let (a, w, h) = (spot(f, 1)?, num(f, 5)?, num(f, 6)?);
        let r = len(f, 3).max(len(f, 4));
        let middle = Affine::translate(a.to_vec2() + Vec2::new(w, h) / 2.0);
        let p = middle * round_rect(w.abs(), h.abs(), r);
        self.styled(layer, p, f, 7);
        Some(())
    }

    fn ellipse(&mut self, layer: u32, f: Fields<'_>) -> Option<()> {
        let (c, rx) = (spot(f, 1)?, num(f, 3)?);
        let ry = num(f, 4).filter(|r| *r > 0.0).unwrap_or(rx);
        let p = Ellipse::new(c, (rx, ry), 0.0).to_path(TOLERANCE);
        self.styled(layer, p, f, 5);
        Some(())
    }

    /// A text turned clockwise by `deg`, as SVG counts.
    #[expect(clippy::too_many_arguments, reason = "all that a text is")]
    fn write(
        &mut self,
        layer: u32,
        color: Color,
        text: &str,
        at: Point,
        deg: f64,
        side: (HAlign, VAlign),
        face: &Face,
    ) {
        let stand = Stand {
            to: place(self.to * at, -deg),
            h: side.0,
            v: side.1,
            wrap: 0.0,
        };
        self.all
            .p
            .text(layer, seen(color), &written(text), stand, face);
    }

    fn text(&mut self, own: u32, f: Fields<'_>) -> Option<()> {
        let p = spot(f, 2)?;
        if at(f, 13) == "0" {
            return Some(());
        }
        let layer = match at(f, 1) {
            "P" | "N" => LABELS,
            _ => own,
        };
        let line = match at(f, 10) {
            "middle" | "central" => VAlign::Middle,
            "hanging" | "text-before-edge" | "before-edge" => VAlign::Top,
            _ => VAlign::Baseline,
        };
        let mut face = face(cap(at(f, 7)) * TEN_MILS, at(f, 6));
        face.bold = at(f, 8).eq_ignore_ascii_case("bold");
        face.italic = at(f, 9).eq_ignore_ascii_case("italic");
        let color = colour(at(f, 5)).unwrap_or(self.all.p.color(LABELS));
        let how = (side(at(f, 14)), line);
        self.write(layer, color, at(f, 12), p, len(f, 4), how, &face);
        Some(())
    }

    fn label(&mut self, f: Fields<'_>) -> Option<()> {
        let p = spot(f, 8).or_else(|| spot(f, 1))?;
        self.net(at(f, 5));
        let face = face(cap(at(f, 11)) * TEN_MILS, at(f, 10));
        let color = colour(at(f, 4)).unwrap_or(self.all.p.color(LABELS));
        let how = (side(at(f, 7)), VAlign::Baseline);
        // Its turn is counted the other way round.
        self.write(LABELS, color, at(f, 5), p, -len(f, 3), how, &face);
        Some(())
    }

    /// A name with a sign: supply, ground, port. Its drawing comes with it.
    fn flag(&mut self, line: &str) -> Option<()> {
        let parts: Vec<&str> = line.split("^^").collect();
        let f: Vec<&str> = parts.get(2)?.split('~').collect();
        let f = &f[..];
        self.net(at(f, 0));
        for shape in parts.iter().skip(3).filter(|s| !s.trim().is_empty()) {
            self.drawing(shape.trim(), LABELS);
        }
        if at(f, 6) != "0"
            && let Some(p) = spot(f, 2)
        {
            let face = face(cap(at(f, 8)) * TEN_MILS, at(f, 7));
            let color = colour(at(f, 1)).unwrap_or(self.all.p.color(LABELS));
            let how = (side(at(f, 5)), VAlign::Baseline);
            self.write(LABELS, color, at(f, 0), p, len(f, 4), how, &face);
        }
        Some(())
    }

    fn pin(&mut self, line: &str) -> Option<()> {
        let parts: Vec<Vec<&str>> = line.split("^^").map(|s| s.split('~').collect()).collect();
        let part = |i: usize| parts.get(i).map(Vec::as_slice).unwrap_or_default();
        let f = part(2);
        let color = colour(at(f, 1)).unwrap_or(self.all.p.color(PINS));
        self.painted(PINS, path(at(f, 0))?, Some(seen(color)), 1.0, None, None);
        for i in [3, 4] {
            let f = part(i);
            if at(f, 0) != "1" {
                continue;
            }
            if let Some(p) = spot(f, 1) {
                let face = face(cap(at(f, 7)) * TEN_MILS, at(f, 6));
                let color = colour(at(f, 8)).unwrap_or(self.all.p.color(NAMES));
                let how = (side(at(f, 5)), VAlign::Baseline);
                self.write(NAMES, color, at(f, 4), p, len(f, 3), how, &face);
            }
        }
        if at(part(5), 0) == "1"
            && let Some(c) = spot(part(5), 1)
        {
            let ring = Circle::new(c, 3.0).to_path(TOLERANCE);
            self.painted(PINS, ring, Some(seen(color)), 1.0, None, None);
        }
        if at(part(6), 0) == "1"
            && let Some(p) = path(at(part(6), 1))
        {
            self.painted(PINS, p, Some(seen(color)), 1.0, None, None);
        }
        self.all.p.count("pin");
        Some(())
    }

    /// A picture: where the fields of its corner, its size and its address are, and that of
    /// how it is moved.
    fn image(&mut self, f: Fields<'_>, [p, size, url]: [usize; 3], how: usize) -> Option<()> {
        let (a, w, h) = (spot(f, p)?, num(f, size)?, num(f, size + 1)?);
        let own = Affine::new([w, 0.0, 0.0, h, a.x, a.y]);
        let to = self.to * moved(at(f, how)) * own;
        // An address holds none of the marks between fields.
        self.all.picture(DRAWN, at(f, url), to);
        Some(())
    }

    // ---- boards and footprints

    /// `1~TopLayer~#FF0000~true~…`: number, name, colour, whether it is shown.
    fn layers(&mut self, all: &[String]) {
        for l in all {
            let f: Vec<&str> = l.split('~').collect();
            let Some(n) = at(&f, 0).parse().ok().filter(|n| (1..1000).contains(n)) else {
                continue;
            };
            let had = self.all.p.coats.contains_key(&n);
            // Only that it is listed does not make copper of it.
            let copper = self.all.copper.contains(&n);
            self.all.layer(n);
            if !copper {
                self.all.copper.remove(&n);
            }
            if had {
                continue;
            }
            if let Some(coat) = self.all.p.coats.get_mut(&n) {
                if let Some(c) = colour(at(&f, 2)) {
                    coat.color = seen(c);
                }
                if self.all.edition.inner(n).is_some() && !at(&f, 1).is_empty() {
                    at(&f, 1).clone_into(&mut coat.name);
                }
                if at(&f, 3) == "false" {
                    coat.on = false;
                }
            }
        }
    }

    fn board(&mut self, record: &str) {
        for (i, line) in record.split("#@$").enumerate() {
            if self.all.p.full() {
                return;
            }
            let line = line.trim();
            if i == 0 && line.starts_with("LIB~") {
                self.all.p.count("component");
                continue;
            }
            if line.is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split('~').collect();
            if self.item(&f, line).is_none() {
                self.all.unknown += 1;
            }
        }
    }

    fn item(&mut self, f: Fields<'_>, line: &str) -> Option<()> {
        let layer = |i: usize| at(f, i).parse::<u32>().ok().filter(|n| *n < 1000);
        let mm = |i: usize| len(f, i).abs() * TEN_MILS;
        match f[0] {
            "TRACK" => {
                let p = self.to * through(&points(at(f, 4)));
                self.all.line(layer(2)?, p, mm(1));
                self.net(at(f, 3));
                self.all.p.count("track");
            }
            "ARC" => {
                let p = self.to * path(at(f, 4))?;
                self.all.line(layer(2)?, p, mm(1));
                self.net(at(f, 3));
            }
            "CIRCLE" => {
                let c = Circle::new(spot(f, 1)?, num(f, 3)?.abs());
                let p = self.to * c.to_path(TOLERANCE);
                self.all.line(layer(5)?, p, mm(4));
            }
            "RECT" => {
                let (a, w, h) = (spot(f, 1)?, num(f, 3)?, num(f, 4)?);
                let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
                let p = self.to * polygon(&corners.map(|c| a + Vec2::from(c)));
                if at(f, 9) != "none" {
                    self.all.fill(layer(5)?, p.clone());
                }
                if at(f, 9) == "none" || mm(8) > 0.0 {
                    self.all.line(layer(5)?, p, mm(8));
                }
            }
            "DIMENSION" => {
                let width = num(f, 7).unwrap_or(0.4) * TEN_MILS;
                let p = self.to * path(at(f, 2))?;
                self.all.line(layer(1)?, p, width);
            }
            "SOLIDREGION" => {
                let p = self.to * path(at(f, 3))?;
                match at(f, 4) {
                    "cutout" | "npth" => self.all.line(self.all.edition.outline(), p, 0.0),
                    _ => self.all.fill(layer(1)?, p),
                }
                self.net(at(f, 2));
            }
            "COPPERAREA" => self.pour(f)?,
            "SVGNODE" => self.node(line.split_once('~')?.1)?,
            "TEXT" => self.words(f)?,
            "VIA" => {
                let (c, d, r) = (spot(f, 1)?, num(f, 3)?.abs(), len(f, 5).abs());
                let mut p = Circle::new(c, d / 2.0).to_path(TOLERANCE);
                p.extend(Circle::new(c, r).to_path(TOLERANCE));
                self.all.fill(self.all.edition.multi(), self.to * p);
                self.net(at(f, 4));
                self.all.p.count("via");
                self.all.hole(r * 2.0 * TEN_MILS);
            }
            "HOLE" => {
                let r = num(f, 3)?.abs();
                let p = self.to * Circle::new(spot(f, 1)?, r).to_path(TOLERANCE);
                self.all.line(self.all.edition.multi(), p, 0.0);
                self.all.hole(r * 2.0 * TEN_MILS);
            }
            "PAD" => self.pad(f)?,
            "IMAGE" => {
                let (a, w, h) = (spot(f, 1)?, num(f, 3)?, num(f, 4)?);
                let n = self.all.layer(layer(5)?);
                let to = self.to * Affine::new([w, 0.0, 0.0, h, a.x, a.y]);
                self.all.picture(n, at(f, 6), to);
            }
            _ => return None,
        }
        Some(())
    }

    /// Poured copper: the areas as they were filled, or its outline.
    fn pour(&mut self, f: Fields<'_>) -> Option<()> {
        let n = at(f, 2).parse().ok()?;
        self.net(at(f, 3));
        let filled: Option<Vec<Vec<String>>> = serde_json::from_str(at(f, 10)).ok();
        let filled = filled.filter(|a| a.iter().any(|a| !a.is_empty()));
        if let Some(all) = filled {
            for area in all {
                let mut p = BezPath::new();
                for s in &area {
                    p.extend(path(s).unwrap_or_default());
                }
                self.all.fill(n, self.to * p);
            }
            return Some(());
        }
        let p = self.to * path(at(f, 4))?;
        self.all.line(n, p, 0.0);
        self.all.p.warn("Copper pours are drawn as outlines");
        Some(())
    }

    /// `{"gId", "nodeType": 1, "layerid": "3", "attrs": {"d": …}}`: something drawn
    /// elsewhere, or the outline of a model.
    fn node(&mut self, json: &str) -> Option<()> {
        let v: Value = serde_json::from_str(json).ok()?;
        let n = v.get("layerid").and_then(whole)?;
        if n == 19 {
            return Some(());
        }
        let d = v.get("attrs")?.get("d")?.as_str()?;
        let p = self.to * path(d)?;
        self.all.fill(u32::try_from(n).ok()?, p);
        Some(())
    }

    /// A text: its strokes are in the file.
    fn words(&mut self, f: Fields<'_>) -> Option<()> {
        if at(f, 12) == "none" {
            return Some(());
        }
        let n = at(f, 7).parse().ok()?;
        let width = len(f, 4).abs() * TEN_MILS;
        if let Some(p) = path(at(f, 11)) {
            let p = self.to * p;
            let closed = at(f, 11).contains(['Z', 'z']);
            if closed && !at(f, 14).is_empty() {
                self.all.fill(n, p);
            } else {
                self.all.line(n, p, width);
            }
            return Some(());
        }
        let n = self.all.layer(n);
        let turn = place(self.to * spot(f, 2)?, len(f, 5));
        let stand = Stand {
            to: match at(f, 6) {
                "1" => turn * Affine::scale_non_uniform(-1.0, 1.0),
                _ => turn,
            },
            h: HAlign::Left,
            v: VAlign::Baseline,
            wrap: 0.0,
        };
        let face = face(len(f, 9).abs() * 0.8 * TEN_MILS, at(f, 14));
        let color = self.all.p.color(n);
        self.all.p.text(n, color, &written(at(f, 10)), stand, &face);
        Some(())
    }

    fn pad(&mut self, f: Fields<'_>) -> Option<()> {
        let (c, w, h) = (spot(f, 2)?, num(f, 4)?.abs(), num(f, 5)?.abs());
        let layer: u32 = at(f, 6).parse().ok()?;
        self.net(at(f, 7));
        // Its turn is counted counter-clockwise, the page's y goes down.
        let own = Affine::translate(c.to_vec2()) * Affine::rotate(-len(f, 11).to_radians());
        let mut p = match at(f, 1) {
            "RECT" => own * round_rect(w, h, 0.0),
            "ELLIPSE" | "OVAL" => own * oval(w, h),
            "POLYGON" => polygon(&points(at(f, 10))),
            _ => return None,
        };
        let r = len(f, 9).abs();
        if r > 0.0 {
            let long = len(f, 13).abs();
            let ends = points(at(f, 14));
            let hole = match ends[..] {
                [a, b, ..] if long > 0.0 => crate::geom::capsule(a, b, r * 2.0),
                _ if long > r * 2.0 => {
                    let (x, y) = if w >= h {
                        (long, r * 2.0)
                    } else {
                        (r * 2.0, long)
                    };
                    own * oval(x, y)
                }
                _ => Circle::new(c, r).to_path(TOLERANCE),
            };
            p.extend(hole);
            self.all.hole(r * 2.0 * TEN_MILS);
        }
        self.all.fill(layer, self.to * p);
        self.all.p.count("pad");
        Some(())
    }
}
