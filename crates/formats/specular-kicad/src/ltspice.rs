//! LTspice schematics (`.asc`) and symbols (`.asy`), both lists of commands in lines of text.
//!
//! A schematic names its symbols; the files they are in come with LTspice or lie beside the
//! schematic, and are read through `resolve`. For the common parts of circuits there are
//! drawings here, with their pins where LTspice's have them, so that a schematic looks right
//! where LTspice is not installed.

use std::collections::HashMap;
use std::rc::Rc;

use specular_vector::kurbo::{Affine, Arc, BezPath, Ellipse, Point, Rect, Shape as _, Vec2};
use specular_vector::{Color, HAlign, PcbInfo, PcbKind, SheetKind, VAlign, VectorScene};

use crate::altium::paint::{Coat, Face, Painter, Stand, through};
use crate::geom::TOLERANCE;
use crate::{Error, Limits};

/// Millimetres of one unit of the drawing's grid.
const UNIT: f64 = 50.0 / 16.0 * 0.0254;
/// Heights of the capitals of the eight sizes of text, in units.
const SIZES: [f64; 8] = [6.4, 11.5, 13.4, 16.0, 19.2, 23.0, 28.2, 34.6];
const THIN: f64 = 1.6;
const WIDE: f64 = 4.8;

const WIRES: u32 = 1;
const PARTS: u32 = 2;
const NAMES: u32 = 3;
const LABELS: u32 = 4;
const COMMANDS: u32 = 5;
const NOTES: u32 = 6;

const COATS: [(u32, &str, [u8; 3]); 6] = [
    (WIRES, "Wires", [0, 0, 160]),
    (PARTS, "Components", [0, 0, 0]),
    (NAMES, "Names", [60, 60, 60]),
    (LABELS, "Labels", [0, 0, 160]),
    (COMMANDS, "SPICE directives", [150, 0, 0]),
    (NOTES, "Comments", [0, 90, 170]),
];

/// The text of a file: UTF-16 with its mark, UTF-8, else Latin-1.
fn text_of(b: &[u8]) -> String {
    if let Some(b) = b.strip_prefix(b"\xFF\xFE") {
        let units: Vec<u16> = (b.as_chunks::<2>().0.iter())
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    // Without the mark too: every second byte of ASCII is zero.
    if matches!(b, [_, 0, _, 0, ..]) {
        let units: Vec<u16> = (b.as_chunks::<2>().0.iter())
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.trim_start_matches('\u{FEFF}').to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(b).0.into_owned(),
    }
}

/// The first word of the second line.
fn second(head: &[u8]) -> Option<String> {
    let text = text_of(&head[..head.len().min(256)]);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next()?;
    let version = first.strip_prefix("Version ")?.trim();
    version.parse::<f64>().ok()?;
    Some(lines.next()?.split_whitespace().next()?.to_owned())
}

/// Whether `head` starts a schematic or a symbol.
pub fn is_ltspice(head: &[u8]) -> bool {
    matches!(second(head).as_deref(), Some("SHEET" | "SymbolType"))
}

/// One of the eight ways to turn a symbol, as a map of its units (y down).
fn turn(s: &str) -> Affine {
    let mirror = Affine::new([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    // A quarter clockwise on the sheet.
    let quarter = Affine::new([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]);
    let (kind, angle) = s.split_at_checked(1).unwrap_or(("R", "0"));
    let times = angle
        .parse::<i32>()
        .unwrap_or(0)
        .div_euclid(90)
        .rem_euclid(4);
    let mut to = Affine::IDENTITY;
    for _ in 0..times {
        to = quarter * to;
    }
    if kind == "M" { mirror * to } else { to }
}

fn num(w: &[&str], i: usize) -> Option<f64> {
    let v: f64 = w.get(i)?.parse().ok()?;
    (v.is_finite() && v.abs() < 1e7).then_some(v)
}

fn point(w: &[&str], i: usize) -> Option<Point> {
    Some(Point::new(num(w, i)?, num(w, i + 1)?))
}

/// What is left of `line` after its first `n` words.
fn rest(line: &str, n: usize) -> &str {
    let mut s = line.trim_start();
    for _ in 0..n {
        let end = s.find(char::is_whitespace).unwrap_or(s.len());
        s = s[end..].trim_start();
    }
    s.trim_end()
}

/// Where an attribute is shown: its place, justification and size.
#[derive(Clone, Debug)]
struct Window {
    at: Point,
    side: String,
    size: usize,
}

impl Window {
    /// From the words `x y justification size` at `i`.
    fn read(w: &[&str], i: usize) -> Option<Window> {
        Some(Window {
            at: point(w, i)?,
            side: (*w.get(i + 2)?).to_owned(),
            size: w.get(i + 3)?.parse().unwrap_or(2),
        })
    }
}

/// The attributes shown by a `WINDOW`'s number.
const SHOWN: [(&str, u32); 6] = [
    ("instname", 0),
    ("value", 3),
    ("value2", 123),
    ("spicemodel", 38),
    ("spiceline", 39),
    ("spiceline2", 40),
];

/// A symbol's file.
#[derive(Default)]
struct Symbol {
    /// Lines that draw something.
    drawing: Vec<String>,
    windows: HashMap<u32, Window>,
    attributes: HashMap<String, String>,
    pins: Vec<Pin>,
}

struct Pin {
    at: Point,
    side: String,
    away: f64,
    name: String,
}

impl Symbol {
    fn read(text: &str) -> Symbol {
        let mut s = Symbol::default();
        for line in text.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            match w.first().copied() {
                Some("LINE" | "RECTANGLE" | "CIRCLE" | "ARC" | "TEXT") => {
                    s.drawing.push(line.to_owned());
                }
                Some("WINDOW") => {
                    let n = w.get(1).and_then(|n| n.parse().ok());
                    if let (Some(n), Some(own)) = (n, Window::read(&w, 2)) {
                        s.windows.insert(n, own);
                    }
                }
                Some("SYMATTR") if w.len() > 1 => {
                    let own = rest(line, 2).to_owned();
                    s.attributes.insert(w[1].to_ascii_lowercase(), own);
                }
                Some("PIN") => {
                    if let Some(at) = point(&w, 1) {
                        s.pins.push(Pin {
                            at,
                            side: w.get(3).copied().unwrap_or("NONE").to_ascii_uppercase(),
                            away: num(&w, 4).unwrap_or(0.0),
                            name: String::new(),
                        });
                    }
                }
                Some("PINATTR") if w.get(1).is_some_and(|k| k.eq_ignore_ascii_case("PinName")) => {
                    if let Some(p) = s.pins.last_mut() {
                        rest(line, 2).clone_into(&mut p.name);
                    }
                }
                _ => {}
            }
        }
        s
    }
}

/// A placed symbol and the lines that belong to it.
struct Part {
    kind: String,
    to: Affine,
    windows: HashMap<u32, Window>,
    attributes: Vec<(String, String)>,
}

struct Reader<'r> {
    p: Painter,
    resolve: &'r dyn Fn(&str) -> Option<Vec<u8>>,
    symbols: HashMap<String, Option<Rc<Symbol>>>,
}

/// Units (y down) to the drawing (y up, millimetres).
fn sheet() -> Affine {
    Affine::new([UNIT, 0.0, 0.0, -UNIT, 0.0, 0.0])
}

fn color(layer: u32) -> Color {
    let own = COATS.iter().find(|c| c.0 == layer);
    let [r, g, b] = own.map_or([0; 3], |c| c.2);
    Color::Rgb(r, g, b)
}

/// Reads a schematic or a symbol; `resolve` gives the file of a symbol by its name.
pub fn scene(
    bytes: &[u8],
    resolve: &dyn Fn(&str) -> Option<Vec<u8>>,
    limits: &Limits,
) -> Result<VectorScene, Error> {
    let kind = second(bytes).ok_or(Error::NotThisFormat)?;
    let text = text_of(bytes);
    let coats = COATS.iter().map(|(n, name, [r, g, b])| {
        let coat = Coat {
            name: (*name).to_owned(),
            color: Color::Rgb(*r, *g, *b),
            place: *n,
            on: true,
            opacity: 1.0,
        };
        (*n, coat)
    });
    let mut r = Reader {
        p: Painter::new(*limits, coats.collect()),
        resolve,
        symbols: HashMap::new(),
    };
    let name = match &*kind {
        "SHEET" => {
            r.schematic(&text);
            "Schematic"
        }
        "SymbolType" => {
            let s = Symbol::read(&text);
            r.symbol(&s, Affine::IDENTITY);
            r.shown(&s, Affine::IDENTITY, &HashMap::new(), &[]);
            "Symbol"
        }
        _ => return Err(Error::NotThisFormat),
    };
    let mut page = r.p.page(name);
    page.bounds = page.bounds.map(|b| b.inflate(16.0 * UNIT, 16.0 * UNIT));
    let info = PcbInfo {
        kind: PcbKind::KicadSchematic,
        generator: Some("LTspice".into()),
        sheets: 1,
        components: r.p.counted("component"),
        tracks: r.p.counted("wire"),
        ..PcbInfo::default()
    };
    let mut s = crate::library::roomy(r.p.scene(vec![page], SheetKind::Layout, info));
    s.format = "LTspice".into();
    s.release = None;
    Ok(s)
}

impl Reader<'_> {
    fn schematic(&mut self, text: &str) {
        let mut wires: Vec<(Point, Point)> = Vec::new();
        let mut flags: Vec<(Point, String, Option<String>)> = Vec::new();
        let mut part: Option<Part> = None;
        for line in text.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let Some(first) = w.first().copied() else {
                continue;
            };
            if !matches!(first, "WINDOW" | "SYMATTR")
                && let Some(p) = part.take()
            {
                self.part(p);
            }
            match first {
                "WIRE" => {
                    if let (Some(a), Some(b)) = (point(&w, 1), point(&w, 3)) {
                        wires.push((a, b));
                    }
                }
                "FLAG" => {
                    if let Some(p) = point(&w, 1) {
                        flags.push((p, rest(line, 3).to_owned(), None));
                    }
                }
                "IOPIN" => {
                    if let (Some(p), Some(f)) = (point(&w, 1), flags.last_mut())
                        && f.0 == p
                    {
                        f.2 = w.get(3).map(|s| (*s).to_owned());
                    }
                }
                "DATAFLAG" => {
                    if let Some(p) = point(&w, 1) {
                        let own = rest(line, 3).trim_matches('"').to_owned();
                        let side = (HAlign::Center, VAlign::Bottom);
                        let up = Affine::translate((p.x, p.y - 4.0));
                        self.text(LABELS, &own, up, side, 2);
                    }
                }
                "SYMBOL" if w.len() >= 5 => {
                    // The name may have spaces.
                    let n = w.len();
                    let Some(at) = point(&w, n - 3) else { continue };
                    part = Some(Part {
                        kind: w[1..n - 3].join(" "),
                        to: Affine::translate(at.to_vec2()) * turn(w[n - 1]),
                        windows: HashMap::new(),
                        attributes: Vec::new(),
                    });
                }
                "WINDOW" => {
                    let n = w.get(1).and_then(|n| n.parse().ok());
                    if let (Some(p), Some(n), Some(own)) = (&mut part, n, Window::read(&w, 2)) {
                        p.windows.insert(n, own);
                    }
                }
                "SYMATTR" if w.len() > 1 => {
                    if let Some(p) = &mut part {
                        let own = (w[1].to_ascii_lowercase(), rest(line, 2).to_owned());
                        p.attributes.push(own);
                    }
                }
                "TEXT" => {
                    let Some(at) = Window::read(&w, 1) else {
                        continue;
                    };
                    let own = rest(line, 5);
                    let (layer, own) = match own.split_at_checked(1) {
                        Some(("!", t)) => (COMMANDS, t),
                        Some((";", t)) => (NOTES, t),
                        _ => (NOTES, own),
                    };
                    let own = own.replace("\\n", "\n");
                    self.p.count(match layer {
                        COMMANDS => "directive",
                        _ => "text",
                    });
                    self.justified(layer, &own, &at, Affine::IDENTITY);
                }
                "LINE" | "RECTANGLE" | "CIRCLE" | "ARC" => {
                    self.draw(line, Affine::IDENTITY, NOTES);
                }
                "BUSTAP" => {
                    if let (Some(a), Some(b)) = (point(&w, 1), point(&w, 3)) {
                        self.line(WIRES, &[a, b], WIDE);
                    }
                }
                _ => {}
            }
        }
        if let Some(p) = part.take() {
            self.part(p);
        }
        for (a, b) in &wires {
            self.p.count("wire");
            self.line(WIRES, &[*a, *b], THIN);
        }
        self.joints(&wires);
        for (at, name, way) in flags {
            self.flag(at, &name, way.as_deref(), &wires);
        }
    }

    /// Dots where three wires or more meet.
    fn joints(&mut self, wires: &[(Point, Point)]) {
        let key = |p: Point| (p.x as i64, p.y as i64);
        let mut ends: HashMap<(i64, i64), u32> = HashMap::new();
        for (a, b) in wires {
            *ends.entry(key(*a)).or_default() += 1;
            *ends.entry(key(*b)).or_default() += 1;
        }
        // The wires along each line of the grid, for the ends that lie on the middle of one.
        type Along = HashMap<i64, Vec<(i64, i64)>>;
        let (mut flat, mut upright) = (Along::new(), Along::new());
        for (a, b) in wires {
            let (a, b) = (key(*a), key(*b));
            if a.1 == b.1 {
                let own = (a.0.min(b.0), a.0.max(b.0));
                flat.entry(a.1).or_default().push(own);
            } else if a.0 == b.0 {
                let own = (a.1.min(b.1), a.1.max(b.1));
                upright.entry(a.0).or_default().push(own);
            }
        }
        let over = |all: &Along, line: i64, at: i64| {
            all.get(&line)
                .is_some_and(|l| l.iter().any(|(a, b)| *a < at && at < *b))
        };
        let mut dots: Vec<(i64, i64)> = ends
            .iter()
            .filter(|(p, n)| **n >= 3 || over(&flat, p.1, p.0) || over(&upright, p.0, p.1))
            .map(|(p, _)| *p)
            .collect();
        dots.sort_unstable();
        for (x, y) in dots {
            let r = Vec2::new(4.0, 4.0) * UNIT;
            let dot = Ellipse::new(sheet() * Point::new(x as f64, y as f64), r, 0.0);
            self.p.fill(WIRES, color(WIRES), dot.to_path(TOLERANCE));
        }
    }

    fn line(&mut self, layer: u32, points: &[Point], width: f64) {
        self.styled(layer, through(points), width, None);
    }

    fn styled(&mut self, layer: u32, path: BezPath, width: f64, style: Option<&str>) {
        let dash: Option<&[f64]> = match style {
            Some("1") => Some(&[6.0, 4.0]),
            Some("2") => Some(&[0.2, 3.0]),
            Some("3") => Some(&[6.0, 3.0, 0.2, 3.0]),
            Some("4") => Some(&[6.0, 3.0, 0.2, 3.0, 0.2, 3.0]),
            _ => None,
        };
        self.p
            .line(layer, color(layer), sheet() * path, width * UNIT, dash);
    }

    /// `LINE`, `RECTANGLE`, `CIRCLE`, `ARC` and a symbol's `TEXT`.
    fn draw(&mut self, line: &str, to: Affine, layer: u32) {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w[0] == "TEXT" {
            if let Some(at) = Window::read(&w, 1) {
                let own = rest(line, 5).replace("\\n", "\n");
                self.justified(layer, &own, &at, to);
            }
            return;
        }
        let (Some(a), Some(b)) = (point(&w, 2), point(&w, 4)) else {
            return;
        };
        let width = match w.get(1) {
            Some(s) if s.eq_ignore_ascii_case("Wide") => WIDE,
            _ => THIN,
        };
        let box_ = Rect::from_points(a, b);
        let round = Ellipse::new(
            box_.center(),
            (box_.width() / 2.0, box_.height() / 2.0),
            0.0,
        );
        let (path, style) = match w[0] {
            "LINE" => (through(&[a, b]), 6),
            "RECTANGLE" => (box_.to_path(TOLERANCE), 6),
            "CIRCLE" => (round.to_path(TOLERANCE), 6),
            _ => {
                let (Some(c), Some(d)) = (point(&w, 6), point(&w, 8)) else {
                    return;
                };
                let r = round.radii();
                if r.x <= 0.0 || r.y <= 0.0 {
                    return;
                }
                let angle = |p: Point| {
                    let v = p - box_.center();
                    (v.y / r.y).atan2(v.x / r.x)
                };
                // From the first to the second, counter-clockwise on the sheet.
                let (from, end) = (angle(c), angle(d));
                let mut sweep = (from - end).rem_euclid(std::f64::consts::TAU);
                if sweep < 1e-9 {
                    sweep = std::f64::consts::TAU;
                }
                let arc = Arc::new(box_.center(), r, from, -sweep, 0.0);
                (arc.to_path(TOLERANCE), 10)
            }
        };
        self.styled(layer, to * path, width, w.get(style).copied());
    }

    /// `text` upright or lying where a `Window` in a symbol placed by `to` says.
    fn justified(&mut self, layer: u32, text: &str, at: &Window, to: Affine) {
        let side = at.side.to_ascii_lowercase();
        let (upright, side) = match side.strip_prefix('v') {
            Some(s) => (true, s),
            None => (false, &*side),
        };
        if side == "invisible" {
            return;
        }
        // Along the text, and up from its line; y runs down.
        let (along, up) = match upright {
            true => (Vec2::new(0.0, -1.0), Vec2::new(-1.0, 0.0)),
            false => (Vec2::new(1.0, 0.0), Vec2::new(0.0, -1.0)),
        };
        let turned = |v: Vec2| (to * v.to_point()) - (to * Point::ORIGIN);
        let (along, up) = (turned(along), turned(up));
        // It is always read from the left or from the right-hand side.
        let lies = along.x.abs() > along.y.abs();
        let backwards = if lies { along.x < 0.0 } else { along.y > 0.0 };
        let over = if lies { up.y > 0.0 } else { up.x > 0.0 };
        let h = match (side, backwards) {
            ("left", false) | ("right", true) => HAlign::Left,
            ("right", false) | ("left", true) => HAlign::Right,
            _ => HAlign::Center,
        };
        let v = match (side, over) {
            ("bottom", false) | ("top", true) => VAlign::Bottom,
            ("top", false) | ("bottom", true) => VAlign::Top,
            _ => VAlign::Middle,
        };
        let p = to * at.at;
        let mut here = Affine::translate(p.to_vec2());
        if !lies {
            here *= Affine::rotate(-std::f64::consts::FRAC_PI_2);
        }
        self.text(layer, text, here, (h, v), at.size);
    }

    /// `at` in units (y down).
    fn text(&mut self, layer: u32, text: &str, at: Affine, (h, v): (HAlign, VAlign), size: usize) {
        let flip = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 0.0]);
        // A text is laid out in the drawing's own lengths.
        let to = sheet() * at * flip * Affine::scale(1.0 / UNIT);
        let face = Face {
            cap: SIZES.get(size).unwrap_or(&SIZES[2]) * UNIT,
            ..Face::default()
        };
        let stand = Stand {
            to,
            h,
            v,
            wrap: 0.0,
        };
        self.p.text(layer, color(layer), text, stand, &face);
    }

    /// The file of the symbol `name`, else the drawing here.
    fn find(&mut self, name: &str) -> Option<Rc<Symbol>> {
        if let Some(s) = self.symbols.get(name) {
            return s.clone();
        }
        let file = (self.resolve)(name).filter(|b| is_ltspice(b));
        let own = file.map(|b| Symbol::read(&text_of(&b)));
        let own = own.or_else(|| {
            let text = stock(name)?;
            // Several commands in one line there.
            Some(Symbol::read(&text.replace(';', "\n")))
        });
        let own = own.map(Rc::new);
        self.symbols.insert(name.to_owned(), own.clone());
        own
    }

    fn part(&mut self, part: Part) {
        self.p.count("component");
        let own = self.find(&part.kind);
        let own = own.unwrap_or_else(|| {
            self.p.warn(
                "Some symbols are missing from the schematic's folder and are drawn as boxes",
            );
            let name = part.kind.rsplit(['\\', '/']).next().unwrap_or_default();
            // Size and pins are not known: a box around its point.
            Rc::new(Symbol::read(&format!(
                "RECTANGLE Normal -32 -32 32 32 1\nTEXT 0 0 Center 1 {name}\n\
                 WINDOW 0 0 -36 Bottom 2\nWINDOW 3 0 36 Top 2"
            )))
        });
        self.symbol(&own, part.to);
        self.shown(&own, part.to, &part.windows, &part.attributes);
    }

    fn symbol(&mut self, s: &Symbol, to: Affine) {
        for line in &s.drawing {
            self.draw(line, to, PARTS);
        }
        for pin in &s.pins {
            if pin.side == "NONE" || pin.name.is_empty() {
                continue;
            }
            // Where the name is from the pin.
            let way = match pin.side.trim_start_matches('V') {
                "LEFT" => Vec2::new(1.0, 0.0),
                "RIGHT" => Vec2::new(-1.0, 0.0),
                "TOP" => Vec2::new(0.0, 1.0),
                _ => Vec2::new(0.0, -1.0),
            };
            let upright = pin.side.starts_with('V');
            let way = if upright {
                Vec2::new(way.y, -way.x)
            } else {
                way
            };
            let at = Window {
                at: pin.at + way * pin.away,
                side: pin.side.clone(),
                size: 1,
            };
            self.justified(NAMES, &pin.name, &at, to);
        }
    }

    /// The attributes of a part that have a place to be shown in.
    fn shown(
        &mut self,
        s: &Symbol,
        to: Affine,
        windows: &HashMap<u32, Window>,
        attributes: &[(String, String)],
    ) {
        for (key, n) in SHOWN {
            // A symbol's own file says where; a part may say otherwise.
            let Some(at) = windows.get(&n).or_else(|| s.windows.get(&n)) else {
                continue;
            };
            let own = attributes.iter().find(|a| a.0 == key).map(|a| &*a.1);
            let own = own.or_else(|| s.attributes.get(key).map(String::as_str));
            if let Some(own) = own.filter(|t| !matches!(*t, "" | "\"\"")) {
                self.justified(NAMES, own, at, to);
            }
        }
    }

    /// The name of a net; `0` is the ground.
    fn flag(&mut self, at: Point, name: &str, way: Option<&str>, wires: &[(Point, Point)]) {
        let on = |x: f64, y: f64| at + Vec2::new(x, y);
        if name == "0" {
            self.p.count("ground");
            let all = [on(-16.0, 0.0), on(16.0, 0.0), on(0.0, 16.0), on(-16.0, 0.0)];
            self.line(LABELS, &all, THIN);
            return;
        }
        self.p.count("label");
        // Which way the first wire here goes; the name stands on the other side.
        let wire = wires.iter().find_map(|(a, b)| match () {
            () if *a == at => Some(*b - *a),
            () if *b == at => Some(*a - *b),
            () => None,
        });
        let wire = wire.unwrap_or(Vec2::new(0.0, 1.0));
        let away = match wire.x.abs() > wire.y.abs() {
            true => Vec2::new(-wire.x.signum(), 0.0),
            false => Vec2::new(0.0, -wire.y.signum()),
        };
        let mut gap = 4.0;
        if let Some(kind) = way {
            // A port: an arrow the way the signal goes.
            let side = Vec2::new(-away.y, away.x) * 8.0;
            let p = |k: f64, s: f64| at + away * k + side * s;
            let all = match kind {
                "In" | "I" | "IN" => [
                    p(0.0, 0.0),
                    p(8.0, 1.0),
                    p(24.0, 1.0),
                    p(24.0, -1.0),
                    p(8.0, -1.0),
                    p(0.0, 0.0),
                ],
                "Out" | "O" | "OUT" => [
                    p(0.0, 1.0),
                    p(16.0, 1.0),
                    p(24.0, 0.0),
                    p(16.0, -1.0),
                    p(0.0, -1.0),
                    p(0.0, 1.0),
                ],
                _ => [
                    p(0.0, 0.0),
                    p(8.0, 1.0),
                    p(16.0, 1.0),
                    p(24.0, 0.0),
                    p(12.0, -1.0),
                    p(0.0, 0.0),
                ],
            };
            self.line(LABELS, &all, THIN);
            gap = 30.0;
        }
        let side = match (away.x, away.y) {
            (x, _) if x > 0.0 => "Left",
            (x, _) if x < 0.0 => "Right",
            (_, y) if y > 0.0 => "Top",
            _ => "Bottom",
        };
        let own = Window {
            at: at + away * gap,
            side: side.to_owned(),
            size: 2,
        };
        self.justified(LABELS, name, &own, Affine::IDENTITY);
    }
}

const TWO_16: &str = "WINDOW 0 36 40 Left 2;WINDOW 3 36 76 Left 2";
const NEAR: &str = "WINDOW 0 24 16 Left 2;WINDOW 3 24 96 Left 2";

/// The drawing of a common part, its pins where LTspice's are.
fn stock(name: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    let own = |drawing: &str, windows: &str| Some(format!("{drawing};{windows}"));
    let beside = "WINDOW 0 56 32 Left 2;WINDOW 3 56 72 Left 2";
    let circle = "CIRCLE Normal -32 24 32 88;LINE Normal 0 16 0 24;LINE Normal 0 88 0 96";
    let diamond = "LINE Normal 0 24 -28 56;LINE Normal -28 56 0 88;LINE Normal 0 88 28 56;\
                   LINE Normal 28 56 0 24;LINE Normal 0 16 0 24;LINE Normal 0 88 0 96";
    let signs = "LINE Normal -5 42 5 42;LINE Normal 0 37 0 47;LINE Normal -5 72 5 72";
    let arrow = "LINE Normal 0 38 0 74;LINE Normal -6 64 0 74;LINE Normal 6 64 0 74";
    let sense = "LINE Normal -48 32 -36 32;LINE Normal -48 80 -36 80;LINE Normal -40 38 -32 38;\
                 LINE Normal -36 34 -36 42;LINE Normal -40 74 -32 74";
    let diode = "LINE Normal 16 0 16 22;LINE Normal 16 42 16 64;LINE Normal 2 22 30 22;\
                 LINE Normal 2 22 16 42;LINE Normal 30 22 16 42";
    let bar = "LINE Normal 2 42 30 42";
    let by_diode = "WINDOW 0 24 0 Left 2;WINDOW 3 24 64 Left 2";
    let bipolar = "LINE Normal 0 48 24 48;LINE Wide 24 20 24 76;LINE Normal 24 38 64 10;\
                   LINE Normal 24 58 64 86;LINE Normal 64 0 64 10;LINE Normal 64 86 64 96";
    let mos = "LINE Normal 0 80 14 80;LINE Normal 14 24 14 80;LINE Normal 20 20 20 36;\
               LINE Normal 20 40 20 56;LINE Normal 20 60 20 76;LINE Normal 20 28 48 28;\
               LINE Normal 48 0 48 28;LINE Normal 20 68 48 68;LINE Normal 48 68 48 96";
    let tied = "LINE Normal 20 48 48 48;LINE Normal 48 48 48 68";
    let field = "LINE Normal 24 16 24 80;LINE Normal 24 28 48 28;LINE Normal 48 0 48 28;\
                 LINE Normal 24 68 48 68;LINE Normal 48 68 48 96;LINE Normal 0 64 24 64";
    let amp = "LINE Normal -32 32 -32 96;LINE Normal -32 32 32 64;LINE Normal -32 96 32 64;\
               LINE Normal -28 48 -20 48;LINE Normal -28 80 -20 80;LINE Normal -24 76 -24 84";
    let rails = "LINE Normal 0 32 0 48;LINE Normal 0 80 0 96";
    let by_amp = "WINDOW 0 16 32 Left 2;WINDOW 3 16 96 Left 2";
    match name.rsplit(['\\', '/']).next()? {
        "res" | "res2" => own(
            "LINE Normal 16 16 16 30;LINE Normal 16 30 4 35;LINE Normal 4 35 28 45;\
             LINE Normal 28 45 4 55;LINE Normal 4 55 28 65;LINE Normal 28 65 4 75;\
             LINE Normal 4 75 16 80;LINE Normal 16 80 16 96",
            TWO_16,
        ),
        "cap" => own(
            "LINE Normal 16 0 16 28;LINE Normal 16 36 16 64;LINE Normal 0 28 32 28;\
             LINE Normal 0 36 32 36",
            "WINDOW 0 24 8 Left 2;WINDOW 3 24 56 Left 2",
        ),
        "polcap" => own(
            "LINE Normal 16 0 16 28;LINE Normal 16 36 16 64;LINE Normal 0 28 32 28;\
             LINE Normal 0 42 6 37;LINE Normal 6 37 26 37;LINE Normal 26 37 32 42;\
             LINE Normal 2 18 10 18;LINE Normal 6 14 6 22",
            "WINDOW 0 24 8 Left 2;WINDOW 3 24 56 Left 2",
        ),
        n @ ("ind" | "ind2") => own(
            &format!(
                "ARC Normal 4 16 28 42 16 42 16 16;ARC Normal 4 42 28 70 16 70 16 42;\
                 ARC Normal 4 70 28 96 16 96 16 70{}",
                if n == "ind2" {
                    ";CIRCLE Wide 4 18 8 22"
                } else {
                    ""
                }
            ),
            "WINDOW 0 36 40 Left 2;WINDOW 3 36 80 Left 2",
        ),
        "voltage" => own(&format!("{circle};{signs}"), NEAR),
        "bv" => own(&format!("{diamond};{signs}"), NEAR),
        "battery" => own(
            "LINE Normal 0 16 0 44;LINE Normal -16 44 16 44;LINE Normal -8 52 8 52;\
             LINE Normal -16 60 16 60;LINE Normal -8 68 8 68;LINE Normal 0 68 0 96;\
             LINE Normal 8 34 16 34;LINE Normal 12 30 12 38",
            NEAR,
        ),
        n @ ("current" | "bi" | "bi2") => {
            // Its pins are sixteen higher.
            let body = if n == "current" { circle } else { diamond };
            let all = format!("{body};{arrow}");
            let up: Vec<String> = all.split(';').map(|l| raised(l, -16.0)).collect();
            own(&up.join(";"), "WINDOW 0 24 0 Left 2;WINDOW 3 24 80 Left 2")
        }
        "e" | "e2" => own(&format!("{diamond};{signs};{sense}"), NEAR),
        "g" | "g2" => own(&format!("{diamond};{arrow};{sense}"), NEAR),
        "h" => own(&format!("{diamond};{signs}"), NEAR),
        "f" => own(&format!("{diamond};{arrow}"), NEAR),
        "diode" => own(&format!("{diode};{bar}"), by_diode),
        "schottky" => own(
            &format!("{diode};{bar};LINE Normal 2 42 2 48;LINE Normal 30 42 30 36"),
            by_diode,
        ),
        "zener" => own(
            &format!("{diode};{bar};LINE Normal 2 42 -3 37;LINE Normal 30 42 35 47"),
            by_diode,
        ),
        "led" => own(
            &format!(
                "{diode};{bar};LINE Normal 34 28 46 18;LINE Normal 40 18 46 18;\
                 LINE Normal 46 18 46 24;LINE Normal 34 40 46 30;LINE Normal 40 30 46 30;\
                 LINE Normal 46 30 46 36"
            ),
            "WINDOW 0 24 0 Left 2;WINDOW 3 24 64 Left 2",
        ),
        "varactor" => own(&format!("{diode};{bar};LINE Normal 2 48 30 48"), by_diode),
        "npn" | "npn2" | "npn3" | "npn4" => own(
            &format!("{bipolar};LINE Normal 52 86 64 86;LINE Normal 58 75 64 86"),
            beside,
        ),
        "pnp" | "pnp2" | "pnp4" | "lpnp" => own(
            &format!("{bipolar};LINE Normal 28 70 24 58;LINE Normal 37 59 24 58"),
            beside,
        ),
        "nmos" => own(
            &format!("{mos};{tied};LINE Normal 20 48 28 43;LINE Normal 20 48 28 53"),
            beside,
        ),
        "pmos" => own(
            &format!("{mos};{tied};LINE Normal 40 48 32 43;LINE Normal 40 48 32 53"),
            beside,
        ),
        "nmos4" => own(
            &format!(
                "{mos};LINE Normal 20 48 48 48;LINE Normal 20 48 28 43;LINE Normal 20 48 28 53"
            ),
            beside,
        ),
        "pmos4" => own(
            &format!(
                "{mos};LINE Normal 20 48 48 48;LINE Normal 40 48 32 43;LINE Normal 40 48 32 53"
            ),
            beside,
        ),
        "njf" => own(
            &format!("{field};LINE Normal 14 59 24 64;LINE Normal 14 69 24 64"),
            beside,
        ),
        "pjf" => own(
            &format!("{field};LINE Normal 12 59 2 64;LINE Normal 12 69 2 64"),
            beside,
        ),
        "sw" => own(
            &format!(
                "LINE Normal 0 16 0 36;CIRCLE Normal -3 36 3 42;LINE Normal 1 42 18 70;\
                 CIRCLE Normal -3 72 3 78;LINE Normal 0 78 0 96;{sense}"
            ),
            NEAR,
        ),
        "opamp" => own(amp, by_amp),
        "opamp2" => own(&format!("{amp};{rails}"), by_amp),
        _ => None,
    }
}

/// A command with its points `by` lower.
fn raised(line: &str, by: f64) -> String {
    let mut w: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    for i in (3..w.len()).step_by(2) {
        if let Ok(v) = w[i].parse::<f64>() {
            w[i] = (v + by).to_string();
        }
    }
    w.join(" ")
}

#[cfg(test)]
mod tests {
    use specular_vector::{Item, Shape};

    use super::*;

    const DIVIDER: &str = "Version 4\nSHEET 1 880 680\nWIRE 64 96 -16 96\nWIRE 160 96 64 96\n\
        WIRE 64 112 64 96\nWIRE -16 128 -16 96\nFLAG -16 208 0\nFLAG 160 96 Out\nIOPIN 160 96 Out\n\
        SYMBOL voltage -16 112 R0\nWINDOW 123 0 0 Left 0\nSYMATTR InstName V1\nSYMATTR Value 5\n\
        SYMBOL res 144 80 R90\nWINDOW 0 0 56 VBottom 2\nWINDOW 3 32 56 VTop 2\nSYMATTR InstName R1\n\
        SYMATTR Value 10k\nSYMBOL My\\ Parts\\\\foo 0 0 M0\nSYMATTR InstName U1\n\
        TEXT -48 240 Left 2 !.tran 10m\nTEXT -48 280 Left 2 ;two\\nlines\n\
        ARC Normal 0 0 32 32 32 16 16 0 1\n";

    /// What a text says, where it is in units, its angle and alignment.
    type Said = (String, (i64, i64), i64, HAlign, VAlign);

    fn texts(items: &[Item]) -> Vec<Said> {
        let own = items.iter().filter_map(|i| match &i.shape {
            Shape::Text(t) => {
                let p = t.transform * Point::ORIGIN;
                let along = t.transform * Point::new(1.0, 0.0) - p;
                let at = ((p.x / UNIT).round() as i64, (-p.y / UNIT).round() as i64);
                let deg = along.y.atan2(along.x).to_degrees().round() as i64;
                Some((t.plain(), at, deg, t.halign, t.valign))
            }
            _ => None,
        });
        own.collect()
    }

    #[test]
    fn a_schematic() {
        assert!(is_ltspice(DIVIDER.as_bytes()));
        let s = scene(DIVIDER.as_bytes(), &|_| None, &Limits::default()).unwrap();
        let info = s.pcb.as_ref().unwrap();
        assert_eq!((info.components, info.tracks), (3, 4));
        assert!(s.warnings[0].starts_with("Some symbols are missing"));
        let all = texts(&s.sheets[0].items);
        let find = |w: &str| {
            all.iter()
                .find(|t| t.0 == w)
                .unwrap_or_else(|| panic!("{w} {all:?}"))
        };
        assert_eq!(find("V1").1, (8, 128));
        // Turned a quarter: its name lies over the resistor.
        let r = find("R1");
        assert_eq!(
            (r.1, r.2, r.3, r.4),
            ((88, 80), 0, HAlign::Center, VAlign::Bottom)
        );
        assert_eq!(find("10k").4, VAlign::Top);
        assert_eq!((find("Out").1, find("Out").3), ((190, 96), HAlign::Left));
        find(".tran 10m");
        find("two\nlines");
        find("foo");
        // UTF-16, as newer versions write it.
        let wide: Vec<u8> = DIVIDER.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(is_ltspice(&wide));
        assert!(scene(&wide, &|_| None, &Limits::default()).is_ok());
    }

    #[test]
    fn turns() {
        let p = Point::new(16.0, 96.0);
        let at = |s: &str| {
            let q = turn(s) * p;
            (q.x.round() as i64, q.y.round() as i64)
        };
        assert_eq!(at("R0"), (16, 96));
        assert_eq!(at("R90"), (-96, 16));
        assert_eq!(at("R180"), (-16, -96));
        assert_eq!(at("R270"), (96, -16));
        assert_eq!(at("M0"), (-16, 96));
        assert_eq!(at("M90"), (96, 16));
        assert_eq!(at("M180"), (16, -96));
        assert_eq!(at("M270"), (-96, -16));
    }

    #[test]
    fn symbols_from_files() {
        let own = "Version 4\nSymbolType BLOCK\nRECTANGLE Normal 64 64 -64 -64\nWINDOW 0 0 -64 Bottom 2\n\
                   SYMATTR Value Filter\nPIN -64 0 LEFT 8\nPINATTR PinName In\nPINATTR SpiceOrder 1\n";
        let sheet = "Version 4\nSHEET 1 100 100\nSYMBOL foo 100 0 R0\nSYMATTR InstName X1\n";
        let find = |n: &str| (n == "foo").then(|| own.as_bytes().to_vec());
        let s = scene(sheet.as_bytes(), &find, &Limits::default()).unwrap();
        assert!(s.warnings.is_empty());
        let all = texts(&s.sheets[0].items);
        assert_eq!(all[0].0, "In");
        assert_eq!((all[0].1, all[0].3), ((44, 0), HAlign::Left));
        assert_eq!(all[1].0, "X1");
        let s = scene(own.as_bytes(), &find, &Limits::default()).unwrap();
        assert_eq!(s.sheets[0].name, "Symbol");
        for n in 0..own.len() {
            let _ = scene(&own.as_bytes()[..n], &find, &Limits::default());
        }
    }

    #[test]
    fn stock_parts_have_their_pins() {
        let ends = |name: &str| {
            let s = Symbol::read(&stock(name).unwrap().replace(';', "\n"));
            let mut out = Vec::new();
            for l in &s.drawing {
                let w: Vec<&str> = l.split_whitespace().collect();
                let from = if w[0] == "ARC" { 6 } else { 2 };
                out.extend([point(&w, from), point(&w, from + 2)].into_iter().flatten());
            }
            out
        };
        for (name, pins) in [
            ("res", &[(16, 16), (16, 96)][..]),
            ("cap", &[(16, 0), (16, 64)]),
            ("ind", &[(16, 16), (16, 96)]),
            ("voltage", &[(0, 16), (0, 96)]),
            ("current", &[(0, 0), (0, 80)]),
            ("diode", &[(16, 0), (16, 64)]),
            ("npn", &[(64, 0), (0, 48), (64, 96)]),
            ("pmos", &[(48, 0), (0, 80), (48, 96)]),
            ("OpAmps\\\\opamp2", &[(0, 32), (0, 96), (32, 64)]),
        ] {
            let all = ends(name);
            for (x, y) in pins {
                let p = Point::new(f64::from(*x), f64::from(*y));
                assert!(all.contains(&p), "{name} {p:?}");
            }
        }
        assert!(stock("LT1001").is_none());
    }
}
