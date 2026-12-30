//! EAGLE 4 and later boards (`.brd`) and schematics (`.sch`), which are XML from version 6
//! on: read into the same scenes as KiCad's, with EAGLE's own layers and colours.
//!
//! Boards and schematics share their primitives (wires, circles, rectangles, polygons,
//! texts), each with a layer number, so one painter draws both: a board places packages,
//! a schematic's sheets place symbols. Poured copper is not in the file, only the outlines
//! of the polygons it is poured into; like EAGLE itself before a ratsnest they are drawn
//! dashed. The binary files of EAGLE 4 and 5 ([`is_binary`]) are first written out as XML.

use std::collections::{BTreeMap, HashMap};

use roxmltree::{Document, Node, ParsingOptions};
use specular_vector::kurbo::{Affine, Arc, BezPath, Cap, Circle, Point, Rect, Shape as _, Vec2};
use specular_vector::{
    Color, FontSpec, HAlign, Item, Layer, PcbInfo, PcbKind, PcbLayer, Shape, Sheet, SheetKind,
    Span, TextBlock, Units, VAlign, VectorScene,
};

use crate::geom::{TOLERANCE, outline_dashed, place, polygon, round_rect, text_area};
use crate::{Error, Limits, warn};

mod binary;

/// What the warnings say about polygons ([`VectorScene::warnings`]).
pub const POURS: &str = "Copper pours are drawn as outlines: the file does not hold their fill";
const CUT: &str = "The file is cut short";

/// Whether `head` is an EAGLE file in XML.
pub fn is_eagle(head: &[u8]) -> bool {
    let s = &head[..head.len().min(2048)];
    let has = |w: &[u8]| s.windows(w.len()).any(|x| x == w);
    has(b"<eagle version=") || has(b"<!DOCTYPE eagle")
}

/// Whether `head` is a file of EAGLE 5 or before.
pub fn is_binary(head: &[u8]) -> bool {
    // A 24-byte record of kind 0x10 that says how many follow, then the version.
    matches!(head, [0x10, 0x00 | 0x80, ..]) && matches!(head.get(8), Some(3..=5))
}

/// Whether the file is a board, not a schematic or a library. `None`: no EAGLE file.
pub fn is_board(bytes: &[u8]) -> Option<bool> {
    if is_binary(bytes) {
        return Some(binary::is_board(bytes));
    }
    let at = |w: &[u8]| bytes.windows(w.len()).position(|x| x == w);
    match (at(b"<board"), at(b"<schematic")) {
        (Some(b), Some(s)) => Some(b < s),
        (Some(_), None) => Some(true),
        (None, Some(_)) => Some(false),
        (None, None) => at(b"<library").map(|_| false),
    }
}

type El<'a, 'i> = Node<'a, 'i>;

fn num(n: El<'_, '_>, name: &str) -> Option<f64> {
    let v: f64 = n.attribute(name)?.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

fn val(n: El<'_, '_>, name: &str) -> f64 {
    num(n, name).unwrap_or(0.0)
}

fn point(n: El<'_, '_>, x: &str, y: &str) -> Point {
    Point::new(val(n, x), val(n, y))
}

fn child<'a, 'i>(n: El<'a, 'i>, name: &str) -> Option<El<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

/// The elements in the list `list` of `n` (`<elements>`…).
fn within<'a, 'i>(n: El<'a, 'i>, list: &str) -> impl Iterator<Item = El<'a, 'i>> {
    child(n, list)
        .into_iter()
        .flat_map(|l| l.children())
        .filter(El::is_element)
}

/// `R90`, `MR180`, `SR270`: mirrored, spun (text may stand on its head), degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rot {
    mirror: bool,
    spin: bool,
    deg: f64,
}

impl Rot {
    fn of(n: El<'_, '_>) -> Rot {
        n.attribute("rot").map_or(Rot::default(), Rot::read)
    }

    fn read(s: &str) -> Rot {
        let (flags, deg) = s.split_at(s.find('R').map_or(s.len(), |i| i + 1));
        Rot {
            mirror: flags.contains('M'),
            spin: flags.contains('S'),
            deg: deg.trim().parse().unwrap_or(0.0),
        }
    }

    /// Mirrored first, then turned, then moved to `p`.
    fn at(self, p: Point) -> Affine {
        let m = place(p, self.deg);
        match self.mirror {
            true => m * Affine::FLIP_X,
            false => m,
        }
    }
}

/// The layer a mirrored package's layer `n` lands on.
fn flipped(n: u32) -> u32 {
    match n {
        1..=16 => 17 - n,
        21 | 23 | 25 | 27 | 29 | 31 | 33 | 35 | 37 | 39 | 41 | 51 => n + 1,
        22 | 24 | 26 | 28 | 30 | 32 | 34 | 36 | 38 | 40 | 42 | 52 => n - 1,
        n => n,
    }
}

/// Bottom first.
fn rank(n: u32) -> u32 {
    match n {
        // The parts' own symbols and names go over the wires of a schematic.
        91 => 900,
        92 => 890,
        94 => 910,
        93 | 95..=99 => 920 + n,
        1 => 400,
        2..=15 => 300 + (16 - n),
        16 => 200,
        17 => 500,
        18 => 510,
        44 | 45 => 520,
        20 => 600,
        21 | 23 | 25 | 27 | 29 | 31 | 33 | 35 | 37 | 39 | 41 | 51 => 420 + n,
        22 | 24 | 26 | 28 | 30 | 32 | 34 | 36 | 38 | 40 | 42 | 52 => 100 + n,
        n => n.saturating_add(1000),
    }
}

/// EAGLE's palette, toned so that it shows on a light and on a dark ground.
fn colour(n: u32) -> Color {
    const ALL: [[u8; 3]; 16] = [
        [0, 0, 0],
        [60, 80, 205],
        [40, 160, 50],
        [30, 160, 165],
        [205, 50, 50],
        [185, 50, 185],
        [170, 150, 30],
        [150, 150, 150],
        [110, 110, 110],
        [70, 100, 240],
        [40, 185, 60],
        [25, 175, 200],
        [230, 60, 60],
        [215, 70, 215],
        [200, 170, 30],
        [0, 0, 0],
    ];
    match n % 16 {
        0 | 15 => Color::Foreground,
        k => {
            let [r, g, b] = ALL[k as usize];
            Color::Rgb(r, g, b)
        }
    }
}

struct LayerOf {
    name: String,
    color: u32,
    on: bool,
}

/// Names a text's placeholder stands for (`>NAME`).
type Names<'a> = dyn Fn(&str) -> Option<String> + 'a;

struct Painter {
    limits: Limits,
    layers: BTreeMap<u32, LayerOf>,
    items: Vec<(u32, Item)>,
    truncated: bool,
    pours: bool,
    warnings: Vec<String>,
    counts: BTreeMap<&'static str, u64>,
    bounds: Option<Rect>,
    /// The outline of the board alone.
    edge: Option<Rect>,
    drills: std::collections::BTreeSet<u64>,
    /// How pads and vias without a diameter get theirs, from the design rules.
    pad_ring: (f64, f64, f64),
    via_ring: (f64, f64, f64),
}

/// Where a part's primitives go.
#[derive(Clone, Copy)]
struct Place {
    to: Affine,
    deg: f64,
    mirror: bool,
    spin: bool,
    /// On a board a mirrored package is on the other side: layers swap, text reads from
    /// behind. A schematic's symbol only turns round and its text stays readable.
    board: bool,
}

impl Place {
    const HERE: Place = Place {
        to: Affine::IDENTITY,
        deg: 0.0,
        mirror: false,
        spin: false,
        board: true,
    };

    fn of(n: El<'_, '_>, board: bool) -> Place {
        let r = Rot::of(n);
        Place {
            to: r.at(point(n, "x", "y")),
            deg: r.deg,
            mirror: r.mirror,
            spin: r.spin,
            board,
        }
    }

    fn layer(&self, n: u32) -> u32 {
        match self.mirror && self.board {
            true => flipped(n),
            false => n,
        }
    }
}

/// A run of text: `!` starts and ends a bar over it.
fn spans(line: &str, h: f64, bars: bool, fixed: bool) -> Vec<Span> {
    let mut out = Vec::new();
    let mut over = false;
    let mut now = String::new();
    let mut put = |now: &mut String, over: bool| {
        if !now.is_empty() {
            let mut s = Span::new(std::mem::take(now), u32::from(fixed), h);
            s.overline = over;
            out.push(s);
        }
    };
    let mut all = line.chars().peekable();
    while let Some(c) = all.next() {
        match c {
            '\\' if all.peek() == Some(&'!') => now.extend(all.next()),
            '!' if bars => {
                put(&mut now, over);
                over = !over;
            }
            c => now.push(c),
        }
    }
    put(&mut now, over);
    if out.is_empty() {
        out.push(Span::new(String::new(), 0, h));
    }
    out
}

/// Where a text's point is in it.
fn aligned(s: Option<&str>) -> (i8, i8) {
    let s = s.unwrap_or("bottom-left");
    let h = match s {
        s if s.ends_with("left") => -1,
        s if s.ends_with("right") => 1,
        _ => 0,
    };
    let v = match s {
        s if s.starts_with("bottom") => -1,
        s if s.starts_with("top") => 1,
        _ => 0,
    };
    (h, v)
}

impl Painter {
    fn new(drawing: El<'_, '_>, limits: Limits) -> Painter {
        let mut layers = BTreeMap::new();
        for l in within(drawing, "layers") {
            let Some(n) = l.attribute("number").and_then(|n| n.parse().ok()) else {
                continue;
            };
            layers.insert(
                n,
                LayerOf {
                    name: l.attribute("name").unwrap_or_default().to_owned(),
                    color: val(l, "color") as u32,
                    on: l.attribute("visible") != Some("no"),
                },
            );
        }
        Painter {
            limits,
            layers,
            items: Vec::new(),
            truncated: false,
            pours: false,
            warnings: Vec::new(),
            counts: BTreeMap::new(),
            bounds: None,
            edge: None,
            drills: std::collections::BTreeSet::new(),
            pad_ring: (0.25, 0.254, 0.508),
            via_ring: (0.25, 0.2032, 0.508),
        }
    }

    fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    fn put(&mut self, layer: u32, shape: Shape) {
        if self.items.len() >= self.limits.items {
            self.truncated = true;
            return;
        }
        let around = match &shape {
            Shape::Fill { path, .. } | Shape::Stroke { path, .. } => path.bounding_box(),
            Shape::Text(t) => text_area(t),
            _ => return,
        };
        if [around.x0, around.y0, around.x1, around.y1]
            .iter()
            .any(|v| !v.is_finite())
        {
            return;
        }
        let shown = self.layers.get(&layer).is_none_or(|l| l.on);
        if shown {
            self.bounds = Some(self.bounds.map_or(around, |b| b.union(around)));
        }
        if layer == 20 {
            self.edge = Some(self.edge.map_or(around, |b| b.union(around)));
        }
        let color = self
            .layers
            .get(&layer)
            .map_or(Color::Rgb(150, 150, 150), |l| colour(l.color));
        self.items.push((
            layer,
            Item {
                layer,
                outer: layer,
                color,
                shape,
            },
        ));
    }

    /// `path` as a line `width` wide (0: a hairline).
    fn line(&mut self, layer: u32, path: BezPath, width: f64, dash: Option<&[f64]>, cap: Cap) {
        if width > 0.0 {
            let path = match (cap, dash) {
                (Cap::Butt, None) => flat_ended(&path, width),
                _ => outline_dashed(&path, width, dash),
            };
            let shape = Shape::Fill {
                path,
                even_odd: false,
            };
            return self.put(layer, shape);
        }
        let shape = Shape::Stroke {
            path,
            weight: 0,
            dash: None,
        };
        self.put(layer, shape);
    }

    fn fill(&mut self, layer: u32, path: BezPath) {
        let shape = Shape::Fill {
            path,
            even_odd: false,
        };
        self.put(layer, shape);
    }

    /// One primitive of a package, a symbol, or straight on the board or sheet. `false`: it
    /// is something else.
    fn draw(&mut self, n: El<'_, '_>, at: Place, names: &Names<'_>) -> bool {
        let layer = at.layer(val(n, "layer") as u32);
        match n.tag_name().name() {
            "wire" => {
                self.wire(n, at, layer);
            }
            "circle" => {
                let c = Circle::new(point(n, "x", "y"), val(n, "radius").abs());
                let path = at.to * c.to_path(TOLERANCE);
                match val(n, "width") {
                    // As thick as it is wide, or of no line: a disc.
                    w if w <= 0.0 => self.fill(layer, path),
                    w => self.line(layer, path, w, None, Cap::Round),
                }
            }
            "rectangle" => {
                let r = Rect::from_points(point(n, "x1", "y1"), point(n, "x2", "y2"));
                let turn = Rot::of(n);
                let path = Affine::rotate_about(turn.deg.to_radians(), r.center()) * r.to_path(0.1);
                self.fill(layer, at.to * path);
            }
            "polygon" => {
                let path = at.to * vertices(n);
                let w = val(n, "width");
                if n.attribute("pour") == Some("cutout") {
                    self.line(layer, path, w.min(0.1), Some(DOTS), Cap::Round);
                } else {
                    if w > 0.0 {
                        self.line(layer, path.clone(), w, None, Cap::Round);
                    }
                    self.fill(layer, path);
                }
            }
            "text" => {
                let text = n.text().unwrap_or_default();
                self.text(n, text, at, names);
                self.count("text");
            }
            "frame" => self.frame(n, at, layer),
            "hole" => {
                let r = val(n, "drill") / 2.0;
                let c = Circle::new(point(n, "x", "y"), r).to_path(TOLERANCE);
                self.fill(45, at.to * c);
                self.drilled(r * 2.0);
            }
            "pad" => self.pad(n, at),
            "smd" => {
                let (w, h) = (val(n, "dx"), val(n, "dy"));
                let r = val(n, "roundness") / 100.0 * w.min(h) / 2.0;
                let own = Rot::of(n).at(point(n, "x", "y"));
                self.fill(layer, at.to * own * round_rect(w, h, r));
                self.count("pad");
            }
            _ => return false,
        }
        true
    }

    fn wire(&mut self, n: El<'_, '_>, at: Place, layer: u32) {
        let (a, b) = (point(n, "x1", "y1"), point(n, "x2", "y2"));
        let mut path = BezPath::new();
        path.move_to(a);
        bend(&mut path, a, b, val(n, "curve"));
        let dash: Option<&[f64]> = match n.attribute("style") {
            Some("longdash") => Some(&[12.0, 6.0]),
            Some("shortdash") => Some(&[5.0, 5.0]),
            Some("dashdot") => Some(&[12.0, 4.0, 1.0, 4.0]),
            _ => None,
        };
        let cap = match n.attribute("cap") {
            Some("flat") => Cap::Butt,
            _ => Cap::Round,
        };
        self.line(layer, at.to * path, val(n, "width"), dash, cap);
    }

    fn drilled(&mut self, d: f64) {
        self.count("hole");
        if d > 0.0 {
            self.drills.insert((d * 1000.0).round() as u64);
        }
    }

    /// The diameter of the copper round a hole `drill` wide.
    fn ring((part, least, most): (f64, f64, f64), drill: f64) -> f64 {
        drill + 2.0 * (drill * part).clamp(least, most.max(least))
    }

    fn pad(&mut self, n: El<'_, '_>, at: Place) {
        let drill = val(n, "drill");
        let d = num(n, "diameter")
            .filter(|d| *d > drill)
            .unwrap_or_else(|| Painter::ring(self.pad_ring, drill));
        let shape = match n.attribute("shape") {
            Some("square") => round_rect(d, d, 0.0),
            Some("octagon") => octagon(d, d),
            Some("long") => crate::geom::oval(d * 2.0, d),
            Some("offset") => Affine::translate((d / 2.0, 0.0)) * crate::geom::oval(d * 2.0, d),
            _ => Circle::new(Point::ORIGIN, d / 2.0).to_path(TOLERANCE),
        };
        let own = at.to * Rot::of(n).at(point(n, "x", "y"));
        self.pierced(17, own * shape, own * Point::ORIGIN, drill);
        self.count("pad");
        self.drilled(drill);
    }

    /// Copper with a hole in it.
    fn pierced(&mut self, layer: u32, mut path: BezPath, c: Point, drill: f64) {
        path.extend(Circle::new(c, drill / 2.0).to_path(TOLERANCE));
        let shape = Shape::Fill {
            path,
            even_odd: true,
        };
        self.put(layer, shape);
    }

    fn via(&mut self, n: El<'_, '_>) {
        let c = point(n, "x", "y");
        let drill = val(n, "drill");
        let d = num(n, "diameter")
            .filter(|d| *d > drill)
            .unwrap_or_else(|| Painter::ring(self.via_ring, drill));
        let shape = match n.attribute("shape") {
            Some("square") => round_rect(d, d, 0.0),
            Some("octagon") => octagon(d, d),
            _ => Circle::new(Point::ORIGIN, d / 2.0).to_path(TOLERANCE),
        };
        self.pierced(18, Affine::translate(c.to_vec2()) * shape, c, drill);
        self.count("via");
        self.drilled(drill);
    }

    fn text(&mut self, n: El<'_, '_>, text: &str, at: Place, names: &Names<'_>) {
        let named = text
            .strip_prefix('>')
            .and_then(|w| names(&w.trim().to_ascii_uppercase()));
        let text = named.as_deref().unwrap_or(text);
        if text.trim().is_empty() {
            return;
        }
        let own = Rot::of(n);
        let p = at.to * point(n, "x", "y");
        let layer = at.layer(val(n, "layer") as u32);
        let look = Look {
            size: val(n, "size"),
            align: aligned(n.attribute("align")),
            bars: false,
            fixed: n.attribute("font") == Some("fixed"),
            bold: val(n, "ratio") > 16.0,
        };
        // A mirrored part turns its text the other way round.
        let (mirror, deg) = match at.mirror {
            true => (!own.mirror, at.deg - own.deg),
            false => (own.mirror, at.deg + own.deg),
        };
        let spin = own.spin || at.spin;
        self.write(layer, text, p, (mirror, deg, spin, at.board), look);
    }

    /// `text` at `p`: mirrored or not, turned by `deg` counter-clockwise.
    fn write(
        &mut self,
        layer: u32,
        text: &str,
        p: Point,
        (mirror, deg, spin, board): (bool, f64, bool, bool),
        look: Look,
    ) {
        let (mut h, mut v) = look.align;
        let mut deg = deg.rem_euclid(360.0);
        let mut mirror = mirror;
        if mirror && !board {
            // Readable all the same; it goes the other way from its point.
            mirror = false;
            h = -h;
        }
        // EAGLE never stands text on its head unless told to.
        let over = match mirror {
            false => deg > 90.0 + 1e-6 && deg <= 270.0 + 1e-6,
            true => (90.0 - 1e-6..270.0 - 1e-6).contains(&deg),
        };
        if over && !spin {
            deg -= 180.0;
            (h, v) = (-h, -v);
        }
        let mut transform = place(p, deg);
        if mirror {
            transform *= Affine::FLIP_X;
        }
        let height = look.size.abs().max(1e-3);
        let mut paragraphs: Vec<specular_vector::Paragraph> = text
            .trim_end_matches(['\n', '\r'])
            .split('\n')
            .map(|l| specular_vector::Paragraph {
                spans: spans(
                    l.trim_end_matches('\r'),
                    height * 0.72,
                    look.bars,
                    look.fixed,
                ),
                align: None,
            })
            .collect();
        for s in paragraphs.iter_mut().flat_map(|p| &mut p.spans) {
            s.bold = look.bold;
        }
        let block = TextBlock {
            transform,
            halign: match h {
                -1 => HAlign::Left,
                0 => HAlign::Center,
                _ => HAlign::Right,
            },
            valign: match v {
                -1 if paragraphs.len() < 2 => VAlign::Baseline,
                -1 => VAlign::Bottom,
                0 => VAlign::Middle,
                _ => VAlign::Top,
            },
            wrap: 0.0,
            fit: None,
            line_spacing: 1.0,
            paragraphs,
        };
        self.put(layer, Shape::Text(Box::new(block)));
    }

    /// A drawing frame: two lines round it with columns numbered and rows lettered between.
    fn frame(&mut self, n: El<'_, '_>, at: Place, layer: u32) {
        let r = Rect::from_points(point(n, "x1", "y1"), point(n, "x2", "y2"));
        const GAP: f64 = 3.81;
        let side = |s: &str| n.attribute(s) != Some("no");
        let inner = Rect::new(
            r.x0 + if side("border-left") { GAP } else { 0.0 },
            r.y0 + if side("border-bottom") { GAP } else { 0.0 },
            r.x1 - if side("border-right") { GAP } else { 0.0 },
            r.y1 - if side("border-top") { GAP } else { 0.0 },
        );
        for r in [r, inner] {
            self.line(layer, at.to * r.to_path(0.1), 0.0, None, Cap::Butt);
        }
        let look = Look {
            size: 1.778,
            align: (0, 0),
            bars: false,
            fixed: false,
            bold: false,
        };
        let (cols, rows) = (val(n, "columns") as u32, val(n, "rows") as u32);
        let tick = |p: &mut Painter, a: Point, b: Point| {
            let mut path = BezPath::new();
            path.move_to(a);
            path.line_to(b);
            p.line(layer, at.to * path, 0.0, None, Cap::Butt);
        };
        let here = (false, 0.0, false, at.board);
        for (on, y, z) in [
            (side("border-top"), r.y1, inner.y1),
            (side("border-bottom"), r.y0, inner.y0),
        ] {
            for k in 0..cols.min(100) {
                let step = r.width() / f64::from(cols);
                let x = r.x0 + step * f64::from(k);
                if on && k > 0 {
                    tick(self, Point::new(x, y), Point::new(x, z));
                }
                if on {
                    let c = at.to * Point::new(x + step / 2.0, (y + z) / 2.0);
                    self.write(layer, &(k + 1).to_string(), c, here, look);
                }
            }
        }
        for (on, x, z) in [
            (side("border-left"), r.x0, inner.x0),
            (side("border-right"), r.x1, inner.x1),
        ] {
            for k in 0..rows.min(26) {
                let step = r.height() / f64::from(rows);
                let y = r.y1 - step * f64::from(k);
                if on && k > 0 {
                    tick(self, Point::new(x, y), Point::new(z, y));
                }
                if on {
                    let c = at.to * Point::new((x + z) / 2.0, y - step / 2.0);
                    let name = char::from(b'A' + k as u8).to_string();
                    self.write(layer, &name, c, here, look);
                }
            }
        }
    }

    /// The layers in use, bottom first, and the items on them in that order.
    fn sorted(&mut self, items: Vec<(u32, Item)>, order: &[u32]) -> Vec<Item> {
        let mut items = items;
        items.sort_by_key(|(l, _)| order.iter().position(|o| o == l));
        items
            .into_iter()
            .map(|(l, mut it)| {
                let at = order.iter().position(|o| *o == l).unwrap_or(0) as u32;
                (it.layer, it.outer) = (at, at);
                it
            })
            .collect()
    }

    fn scene(mut self, sheets: Vec<Drawn>, info: PcbInfo, version: &str) -> VectorScene {
        let mut order: Vec<u32> = Vec::new();
        let mut used: HashMap<u32, u64> = HashMap::new();
        for (l, _) in sheets.iter().flat_map(|s| &s.items) {
            *used.entry(*l).or_default() += 1;
        }
        order.extend(used.keys());
        order.sort_by_key(|l| (rank(*l), *l));
        let layers: Vec<Layer> = order
            .iter()
            .map(|l| {
                let own = self.layers.get(l);
                Layer {
                    name: own.map_or_else(|| l.to_string(), |o| o.name.clone()),
                    generated: None,
                    color: own.map_or(Color::Rgb(150, 150, 150), |o| colour(o.color)),
                    linetype: None,
                    lineweight: 0,
                    on: own.is_none_or(|o| o.on),
                    frozen: false,
                    plot: true,
                    items: used[l],
                }
            })
            .collect();
        if self.pours {
            warn(&mut self.warnings, POURS);
        }
        if self.truncated {
            let most = self.limits.items;
            warn(
                &mut self.warnings,
                format!("More than {most} shapes: the rest is left out"),
            );
        }
        let board = info.kind == PcbKind::KicadBoard;
        let opacity = order.iter().map(|l| match l {
            1..=16 if board => 0.85,
            _ => 1.0,
        });
        let layer_opacity = opacity.collect();
        let sheets = sheets
            .into_iter()
            .map(|d| {
                let kind = match board {
                    true => SheetKind::Model,
                    false => SheetKind::Layout,
                };
                let mut s = Sheet::new(&d.name, kind);
                s.items = self.sorted(d.items, &order);
                s.extents = d.bounds;
                s
            })
            .collect();
        let mut info = info;
        info.layers = layers
            .iter()
            .map(|l| PcbLayer {
                name: l.name.clone(),
                role: String::new(),
                from_x2: false,
            })
            .collect();
        info.holes = self.counts.get("hole").copied().unwrap_or(0);
        info.drill_sizes = self.drills.len() as u32;
        let mono = FontSpec {
            family: Some("Consolas".into()),
            ..FontSpec::default()
        };
        VectorScene {
            format: "EAGLE".into(),
            version: version.to_owned(),
            release: Some(format!("EAGLE {version}")),
            units: Units { code: 4 },
            layers,
            fonts: vec![FontSpec::default(), mono],
            sheets,
            counts: (self.counts.iter())
                .map(|(k, n)| ((*k).to_owned(), *n))
                .collect(),
            warnings: self.warnings,
            layer_opacity,
            pcb: Some(Box::new(info)),
            ..VectorScene::default()
        }
    }
}

/// One finished sheet.
struct Drawn {
    name: String,
    items: Vec<(u32, Item)>,
    bounds: Option<Rect>,
}

#[derive(Clone, Copy)]
struct Look {
    size: f64,
    align: (i8, i8),
    bars: bool,
    fixed: bool,
    bold: bool,
}

/// Short dots, in line widths.
const DOTS: &[f64] = &[0.2, 3.0];

/// `path` stroked with straight ends.
fn flat_ended(path: &BezPath, width: f64) -> BezPath {
    use specular_vector::kurbo::{Join, Stroke, StrokeOpts, stroke};
    let style = Stroke::new(width)
        .with_caps(Cap::Butt)
        .with_join(Join::Round);
    stroke(path.iter(), &style, &StrokeOpts::default(), TOLERANCE)
}

fn octagon(w: f64, h: f64) -> BezPath {
    let (x, y) = (w / 2.0, h / 2.0);
    let c = w.min(h) * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
    polygon(&[
        Point::new(-x + c, -y),
        Point::new(x - c, -y),
        Point::new(x, -y + c),
        Point::new(x, y - c),
        Point::new(x - c, y),
        Point::new(-x + c, y),
        Point::new(-x, y - c),
        Point::new(-x, -y + c),
    ])
}

/// From `a`, the current point, to `b`: an arc of `deg` degrees (counter-clockwise).
fn bend(path: &mut BezPath, a: Point, b: Point, deg: f64) {
    let d = b - a;
    let half = (deg / 2.0).to_radians();
    if deg.abs() < 1e-3 || deg.abs() >= 360.0 || d.hypot() < 1e-9 {
        path.line_to(b);
        return;
    }
    // The centre lies on the chord's bisector, to its left for a counter-clockwise arc of
    // less than half a turn.
    let c = a.midpoint(b) + Vec2::new(-d.y, d.x) / (2.0 * half.tan());
    let r = (a - c).hypot();
    let start = (a - c).atan2();
    path.extend(Arc::new(c, (r, r), start, deg.to_radians(), 0.0).append_iter(TOLERANCE));
}

/// A polygon's outline.
fn vertices(n: El<'_, '_>) -> BezPath {
    let all: Vec<(Point, f64)> = n
        .children()
        .filter(|v| v.has_tag_name("vertex"))
        .map(|v| (point(v, "x", "y"), val(v, "curve")))
        .collect();
    let mut path = BezPath::new();
    let Some(first) = all.first() else {
        return path;
    };
    path.move_to(first.0);
    for (i, (p, curve)) in all.iter().enumerate() {
        let next = all.get(i + 1).unwrap_or(first).0;
        bend(&mut path, *p, next, *curve);
    }
    path.close_path();
    path
}

/// Reads a board or a schematic.
pub fn scene(bytes: &[u8], limits: &Limits) -> Result<VectorScene, Error> {
    if is_binary(bytes) {
        let (text, complete) = binary::to_xml(bytes)?;
        let mut scene = drawing(&text, limits)?;
        if !complete {
            warn(&mut scene.warnings, CUT);
        }
        return Ok(scene);
    }
    if !is_eagle(bytes) {
        return Err(Error::NotThisFormat);
    }
    drawing(&crate::text_of(bytes), limits)
}

fn drawing(text: &str, limits: &Limits) -> Result<VectorScene, Error> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc =
        Document::parse_with_options(text, options).map_err(|e| Error::Malformed(e.to_string()))?;
    let root = doc.root_element();
    let version = root.attribute("version").unwrap_or_default().to_owned();
    let drawing = child(root, "drawing").ok_or(Error::NotThisFormat)?;
    let p = Painter::new(drawing, *limits);
    if let Some(b) = child(drawing, "board") {
        return Ok(board(b, p, &version));
    }
    if let Some(s) = child(drawing, "schematic") {
        return Ok(schematic(s, p, &version));
    }
    let own = child(drawing, "library").ok_or(Error::NotThisFormat)?;
    library(own, p, &version, limits)
}

/// The symbols of a library and its packages, a page each.
fn library(
    n: El<'_, '_>,
    mut p: Painter,
    version: &str,
    limits: &Limits,
) -> Result<VectorScene, Error> {
    let symbols = within(n, "symbols").map(|s| (s, false));
    let packages = within(n, "packages").map(|s| (s, true));
    let mut pages = Vec::new();
    for (own, board) in symbols.chain(packages) {
        if pages.len() >= limits.sheets {
            warn(&mut p.warnings, "too many parts: the rest is left out");
            break;
        }
        let at = Place {
            board,
            ..Place::HERE
        };
        let name = own.attribute("name").unwrap_or_default();
        let gate = Gate {
            symbol: own,
            pads: HashMap::new(),
        };
        // What a part will be called stands as the placeholder says it.
        let names = |w: &str| Some(format!(">{w}"));
        for e in own.children().filter(El::is_element) {
            match e.has_tag_name("pin") {
                true => pin(&mut p, e, at, &gate),
                false => {
                    p.draw(e, at, &names);
                }
            }
        }
        p.count(if board { "package" } else { "symbol" });
        pages.push(Drawn {
            name: name.to_owned(),
            items: std::mem::take(&mut p.items),
            bounds: p.bounds.take().map(|b| b.inflate(1.27, 1.27)),
        });
    }
    if pages.is_empty() {
        return Err(Error::Malformed("The library holds no parts".into()));
    }
    let info = PcbInfo {
        kind: PcbKind::KicadSchematic,
        sheets: pages.len() as u32,
        components: pages.len() as u64,
        ..PcbInfo::default()
    };
    Ok(crate::library::roomy(p.scene(pages, info, version)))
}

/// `library` and its `urn`, `name`: how a part names what it is made from.
type Key<'a> = (&'a str, &'a str, &'a str);

fn libraries<'a, 'i>(
    n: El<'a, 'i>,
    list: &'static str,
) -> impl Iterator<Item = (Key<'a>, El<'a, 'i>)> {
    within(n, "libraries").flat_map(move |l| {
        let name = l.attribute("name").unwrap_or_default();
        let urn = l.attribute("urn").unwrap_or_default();
        within(l, list).map(move |p| ((name, urn, p.attribute("name").unwrap_or_default()), p))
    })
}

fn key<'a>(n: El<'a, '_>, what: &str) -> Key<'a> {
    let get = |k: &str| n.attribute(k).unwrap_or_default();
    (get("library"), get("library_urn"), get(what))
}

/// A length in the design rules: `10mil`, `0.254mm`, or a plain factor.
fn length(s: &str) -> Option<f64> {
    let end = s.find(|c: char| c.is_ascii_alphabetic());
    let (v, unit) = s.split_at(end.unwrap_or(s.len()));
    let v: f64 = v.trim().parse().ok()?;
    Some(match unit {
        "mil" => v * 0.0254,
        "inch" => v * 25.4,
        "mic" => v * 0.001,
        _ => v,
    })
}

/// What `<attribute>`s and settings say, by name in capitals.
fn attributes(n: El<'_, '_>) -> HashMap<String, String> {
    within(n, "attributes")
        .chain(n.children().filter(|c| c.has_tag_name("attribute")))
        .filter_map(|a| {
            let name = a.attribute("name")?.to_ascii_uppercase();
            Some((name, a.attribute("value")?.to_owned()))
        })
        .collect()
}

fn board(b: El<'_, '_>, mut p: Painter, version: &str) -> VectorScene {
    let rules: HashMap<&str, f64> = within(b, "designrules")
        .filter_map(|r| Some((r.attribute("name")?, length(r.attribute("value")?)?)))
        .collect();
    let rule = |name: &str, usual: f64| rules.get(name).copied().unwrap_or(usual);
    p.pad_ring = (
        rule("rvPadTop", 0.25),
        rule("rlMinPadTop", 0.254),
        rule("rlMaxPadTop", 0.508),
    );
    p.via_ring = (
        rule("rvViaOuter", 0.25),
        rule("rlMinViaOuter", 0.2032),
        rule("rlMaxViaOuter", 0.508),
    );
    let packages: HashMap<Key<'_>, El<'_, '_>> = libraries(b, "packages").collect();
    let own = attributes(b);
    let shared = |w: &str| own.get(w).cloned();
    for n in within(b, "plain") {
        if n.has_tag_name("dimension") {
            dimension(&mut p, n, Place::HERE);
        } else {
            p.draw(n, Place::HERE, &shared);
        }
    }
    let (mut parts, mut nets, mut tracks, mut lost) = (0, 0, 0, 0u64);
    let mut copper: Vec<u32> = Vec::new();
    for s in within(b, "signals") {
        nets += 1;
        for n in s.children().filter(El::is_element) {
            match n.tag_name().name() {
                "via" => p.via(n),
                "polygon" => {
                    let layer = val(n, "layer") as u32;
                    let path = vertices(n);
                    let w = val(n, "width").clamp(0.05, 0.4);
                    p.line(layer, path, w, Some(&[4.0, 4.0]), Cap::Round);
                    p.pours |= n.attribute("pour") != Some("cutout");
                    p.count("polygon");
                }
                "wire" => {
                    let layer = val(n, "layer") as u32;
                    // Layer 19: not routed yet.
                    if layer != 19 {
                        tracks += 1;
                        copper.push(layer);
                    }
                    p.draw(n, Place::HERE, &shared);
                }
                _ => {}
            }
        }
    }
    for e in within(b, "elements") {
        parts += 1;
        let Some(package) = packages.get(&key(e, "package")).or_else(|| {
            let (l, _, w) = key(e, "package");
            packages
                .iter()
                .find(|(k, _)| k.0 == l && k.2 == w)
                .map(|f| f.1)
        }) else {
            lost += 1;
            continue;
        };
        let at = Place::of(e, true);
        let more = attributes(e);
        let names = |w: &str| {
            let of = |k: &str| e.attribute(k).map(str::to_owned);
            match w {
                "NAME" => of("name"),
                "VALUE" => of("value").or(Some(String::new())),
                _ => more.get(w).cloned().or_else(|| shared(w)),
            }
        };
        let smashed = e.attribute("smashed") == Some("yes");
        for n in package.children().filter(El::is_element) {
            // Texts taken apart from the part have a place of their own.
            if smashed && placed_apart(n) {
                continue;
            }
            p.draw(n, at, &names);
        }
        if smashed {
            apart(&mut p, e, &names, true);
        }
    }
    if lost > 0 {
        warn(&mut p.warnings, format!("{lost} parts without a package"));
    }
    copper.sort_unstable();
    copper.dedup();
    let edge = p.edge.or(p.bounds);
    let info = PcbInfo {
        kind: PcbKind::KicadBoard,
        size_mm: edge.map(|r| (r.width(), r.height())),
        copper_layers: copper.iter().filter(|l| (1..=16).contains(*l)).count() as u32,
        components: parts,
        nets,
        tracks,
        vias: p.counts.get("via").copied().unwrap_or(0),
        ..PcbInfo::default()
    };
    let one = Drawn {
        name: "Board".into(),
        items: std::mem::take(&mut p.items),
        bounds: p.bounds,
    };
    p.scene(vec![one], info, version)
}

/// `>NAME` or `>VALUE` in a package or a symbol.
fn placed_apart(n: El<'_, '_>) -> bool {
    let text = n.text().unwrap_or_default().trim();
    n.has_tag_name("text") && text.starts_with('>')
}

/// The texts of a smashed part, each at its own place on the sheet.
fn apart(p: &mut Painter, e: El<'_, '_>, names: &Names<'_>, board: bool) {
    for a in e.children().filter(|c| c.has_tag_name("attribute")) {
        let (Some(name), true) = (a.attribute("name"), a.attribute("x").is_some()) else {
            continue;
        };
        let value = names(&name.to_ascii_uppercase()).unwrap_or_default();
        let text = match a.attribute("display") {
            Some("off") => continue,
            Some("name") => name.to_owned(),
            Some("both") => format!("{name}={value}"),
            _ => value,
        };
        let here = Place {
            board,
            ..Place::HERE
        };
        p.text(a, &text, here, &|_| None);
    }
}

/// A dimension: its line, the two lines that lead to what is measured, and the length.
fn dimension(p: &mut Painter, n: El<'_, '_>, at: Place) {
    let layer = val(n, "layer") as u32;
    let (a, b, c) = (
        point(n, "x1", "y1"),
        point(n, "x2", "y2"),
        point(n, "x3", "y3"),
    );
    let width = val(n, "width").max(0.0);
    let size = num(n, "textsize").unwrap_or(1.778);
    // Which way the dimension line runs.
    let way = match n.attribute("dtype") {
        Some("horizontal") => Vec2::new(1.0, 0.0),
        Some("vertical") => Vec2::new(0.0, 1.0),
        Some("radius" | "diameter" | "leader") | None | Some(_) => {
            let d = b - a;
            if d.hypot() < 1e-9 {
                return;
            } else {
                d / d.hypot()
            }
        }
    };
    let round = matches!(n.attribute("dtype"), Some("radius" | "diameter" | "leader"));
    let on = |q: Point| match round {
        true => q,
        false => c + way * (q - c).dot(way),
    };
    let (u, v) = (on(a), on(b));
    let line = |p: &mut Painter, from: Point, to: Point| {
        let mut path = BezPath::new();
        path.move_to(from);
        path.line_to(to);
        p.line(layer, at.to * path, width, None, Cap::Round);
    };
    if !round {
        line(p, a, u);
        line(p, b, v);
    }
    line(p, u, v);
    let long = (v - u).hypot();
    let head = (size * 0.8).min(long / 3.0);
    for (tip, back) in [(u, way), (v, -way)] {
        let side = Vec2::new(-way.y, way.x) * head * 0.2;
        let path = polygon(&[tip, tip + back * head + side, tip + back * head - side]);
        p.fill(layer, at.to * path);
    }
    if n.attribute("dtype") != Some("leader") {
        let inch = n.attribute("unit") == Some("inch");
        let digits = num(n, "precision").unwrap_or(2.0).clamp(0.0, 6.0) as usize;
        let v = if inch { long / 25.4 } else { long };
        let up = way.y.atan2(way.x).to_degrees();
        let look = Look {
            size,
            align: (0, -1),
            bars: false,
            fixed: false,
            bold: false,
        };
        let side = Vec2::new(-way.y, way.x) * size * 0.3;
        let middle = at.to * (u.midpoint(on(b)) + side);
        p.write(
            layer,
            &format!("{v:.digits$}"),
            middle,
            (false, up, false, true),
            look,
        );
    }
    p.count("dimension");
}

/// A gate of a device: its symbol and the pads its pins go to.
struct Gate<'a, 'i> {
    symbol: El<'a, 'i>,
    pads: HashMap<&'a str, &'a str>,
}

/// What the parts of a schematic (or of one of its modules) are.
struct Parts<'a, 'i> {
    symbols: HashMap<Key<'a>, El<'a, 'i>>,
    sets: HashMap<Key<'a>, El<'a, 'i>>,
}

impl<'a, 'i> Parts<'a, 'i> {
    fn gate(&self, part: El<'a, 'i>, gate: &str) -> Option<Gate<'a, 'i>> {
        let own = key(part, "deviceset");
        let find = |all: &HashMap<Key<'a>, El<'a, 'i>>, k: Key<'a>| {
            all.get(&k).copied().or_else(|| {
                let same = |o: &Key<'a>| o.0 == k.0 && o.2 == k.2;
                all.iter().find(|(o, _)| same(o)).map(|f| *f.1)
            })
        };
        let set = find(&self.sets, own)?;
        let g = within(set, "gates").find(|g| g.attribute("name") == Some(gate))?;
        let symbol = find(&self.symbols, (own.0, own.1, g.attribute("symbol")?))?;
        let device = part.attribute("device").unwrap_or_default();
        let pads = within(set, "devices")
            .find(|d| d.attribute("name").unwrap_or_default() == device)
            .into_iter()
            .flat_map(|d| within(d, "connects"))
            .filter(|c| c.attribute("gate") == Some(gate))
            .filter_map(|c| Some((c.attribute("pin")?, c.attribute("pad")?)))
            .collect();
        Some(Gate { symbol, pads })
    }
}

fn schematic(s: El<'_, '_>, mut p: Painter, version: &str) -> VectorScene {
    let parts = Parts {
        symbols: libraries(s, "symbols").collect(),
        sets: libraries(s, "devicesets").collect(),
    };
    let own = attributes(s);
    // The main sheets, then those of the modules they use.
    let mut groups: Vec<(String, El<'_, '_>)> = vec![(String::new(), s)];
    groups.extend(
        within(s, "modules").map(|m| (m.attribute("name").unwrap_or_default().to_owned(), m)),
    );
    let mut sheets = Vec::new();
    let (mut components, mut nets, mut tracks, mut lost) = (0u64, 0u64, 0u64, 0u64);
    for (module, holder) in &groups {
        let named: HashMap<&str, El<'_, '_>> = within(*holder, "parts")
            .filter_map(|n| Some((n.attribute("name")?, n)))
            .collect();
        components += named.len() as u64;
        let all = within(*holder, "sheets").count();
        for (i, sheet) in within(*holder, "sheets").enumerate() {
            if sheets.len() >= p.limits.sheets {
                p.truncated = true;
                break;
            }
            p.bounds = None;
            let number = format!("{}/{all}", i + 1);
            let shared = |w: &str| match w {
                "SHEET" => Some(number.clone()),
                "SHEETNR" => Some((i + 1).to_string()),
                "SHEETS" => Some(all.to_string()),
                _ => own.get(w).cloned(),
            };
            let here = Place {
                board: false,
                ..Place::HERE
            };
            for n in within(sheet, "plain") {
                if n.has_tag_name("dimension") {
                    dimension(&mut p, n, here);
                } else {
                    p.draw(n, here, &shared);
                }
            }
            for m in within(sheet, "moduleinsts") {
                module_box(&mut p, m, s);
            }
            for n in within(sheet, "instances") {
                let found = n.attribute("part").and_then(|k| named.get(k));
                let gate = n.attribute("gate").unwrap_or_default();
                match found.and_then(|part| Some((*part, parts.gate(*part, gate)?))) {
                    Some((part, g)) => symbol(&mut p, n, part, gate, &g, &shared),
                    None => lost += 1,
                }
            }
            for list in ["busses", "nets"] {
                for net in within(sheet, list) {
                    nets += u64::from(list == "nets");
                    tracks += segments(&mut p, net);
                }
            }
            let name = match module.is_empty() {
                true if all > 1 => (i + 1).to_string(),
                true => "Schematic".into(),
                false => format!("{module} {}", i + 1),
            };
            sheets.push(Drawn {
                name: match child(sheet, "description").and_then(|d| d.text()) {
                    Some(d) if !d.trim().is_empty() && !d.contains('<') => {
                        let d = d.trim().lines().next().unwrap_or_default();
                        d.chars().take(60).collect()
                    }
                    _ => name,
                },
                items: std::mem::take(&mut p.items),
                bounds: p.bounds,
            });
        }
    }
    if lost > 0 {
        warn(&mut p.warnings, format!("{lost} parts without a symbol"));
    }
    let info = PcbInfo {
        kind: PcbKind::KicadSchematic,
        sheets: sheets.len() as u32,
        components,
        nets,
        tracks,
        ..PcbInfo::default()
    };
    p.scene(sheets, info, version)
}

/// The wires, dots and labels of a net or a bus.
fn segments(p: &mut Painter, net: El<'_, '_>) -> u64 {
    let mut n = 0;
    let name = net.attribute("name").unwrap_or_default();
    let here = Place {
        board: false,
        ..Place::HERE
    };
    let parts = net.children().filter(|s| s.has_tag_name("segment"));
    for e in parts.flat_map(|s| s.children()).filter(El::is_element) {
        match e.tag_name().name() {
            "wire" => {
                n += 1;
                p.draw(e, here, &|_| None);
            }
            "junction" => {
                let c = Circle::new(point(e, "x", "y"), 0.508);
                p.fill(91, c.to_path(TOLERANCE));
            }
            "label" => {
                let own = Rot::of(e);
                let at = point(e, "x", "y");
                let size = val(e, "size");
                let layer = val(e, "layer") as u32;
                let look = Look {
                    size,
                    align: aligned(e.attribute("align")),
                    bars: true,
                    fixed: e.attribute("font") == Some("fixed"),
                    bold: false,
                };
                if e.attribute("xref") == Some("yes") {
                    flag(p, layer, name, at, own, look);
                } else {
                    let turned = (own.mirror, own.deg, own.spin, false);
                    p.write(layer, name, at, turned, look);
                }
            }
            _ => {}
        }
    }
    n
}

/// A label that stands for the same net elsewhere: the name in a flag.
fn flag(p: &mut Painter, layer: u32, name: &str, at: Point, rot: Rot, look: Look) {
    let h = look.size;
    let long = name.chars().filter(|c| *c != '!').count() as f64 * h * 0.62 + h;
    let to = rot.at(at);
    let path = polygon(&[
        Point::new(0.0, 0.0),
        Point::new(h * 0.7, h * 0.7),
        Point::new(h * 0.7 + long, h * 0.7),
        Point::new(h * 0.7 + long, -h * 0.7),
        Point::new(h * 0.7, -h * 0.7),
    ]);
    p.line(layer, to * path, 0.1524, None, Cap::Round);
    let middle = to * Point::new(h * 0.7 + long / 2.0, 0.0);
    let look = Look {
        align: (0, 0),
        ..look
    };
    p.write(layer, name, middle, (false, rot.deg, false, false), look);
}

/// A module's place on a sheet: a box with its name and its ports.
fn module_box(p: &mut Painter, m: El<'_, '_>, s: El<'_, '_>) {
    let kind = m.attribute("module").unwrap_or_default();
    let Some(own) = within(s, "modules").find(|n| n.attribute("name") == Some(kind)) else {
        return;
    };
    let to = Rot::of(m).at(point(m, "x", "y"));
    let (w, h) = (val(own, "dx"), val(own, "dy"));
    let r = Rect::from_center_size(Point::ORIGIN, (w, h));
    p.line(90, to * r.to_path(0.1), 0.254, None, Cap::Round);
    let look = Look {
        size: 1.778,
        align: (0, 0),
        bars: true,
        fixed: false,
        bold: false,
    };
    let here = (false, 0.0, false, false);
    let name = m.attribute("name").unwrap_or_default();
    p.write(90, name, to * Point::ORIGIN, here, look);
    for port in within(own, "ports") {
        let c = val(port, "coord");
        let (at, d) = match port.attribute("side") {
            Some("left") => (Point::new(-w / 2.0, c), Vec2::new(-1.0, 0.0)),
            Some("right") => (Point::new(w / 2.0, c), Vec2::new(1.0, 0.0)),
            Some("top") => (Point::new(c, h / 2.0), Vec2::new(0.0, 1.0)),
            _ => (Point::new(c, -h / 2.0), Vec2::new(0.0, -1.0)),
        };
        let mut path = BezPath::new();
        path.move_to(at);
        path.line_to(at + d * 5.08);
        p.line(90, to * path, 0.1524, None, Cap::Round);
        let inside = Look {
            align: ((d.x as i8), 0),
            ..look
        };
        let name = port.attribute("name").unwrap_or_default();
        let turn = (false, if d.x == 0.0 { 90.0 } else { 0.0 }, false, false);
        let inside = match d.x == 0.0 {
            true => Look {
                align: (d.y as i8, 0),
                ..look
            },
            false => inside,
        };
        p.write(90, name, to * (at - d * 0.8), turn, inside);
    }
}

fn symbol(
    p: &mut Painter,
    n: El<'_, '_>,
    part: El<'_, '_>,
    gate: &str,
    g: &Gate<'_, '_>,
    shared: &Names<'_>,
) {
    let at = Place::of(n, false);
    let more = attributes(part);
    let names = |w: &str| {
        let of = |k: &str| part.attribute(k).map(str::to_owned);
        match w {
            // Gates that are not alone carry their letter.
            "NAME" => {
                let letter = Some(gate).filter(|g| !g.contains('$'));
                Some(of("name").unwrap_or_default() + letter.unwrap_or_default())
            }
            "PART" => of("name"),
            "GATE" => Some(gate.to_owned()),
            "VALUE" => of("value").or_else(|| {
                // What is not given a value goes by what it is.
                let set = of("deviceset")?.replace('*', &of("technology").unwrap_or_default());
                let device = of("device").unwrap_or_default();
                Some(match set.contains('?') {
                    true => set.replace('?', &device),
                    false => set + &device,
                })
            }),
            _ => more.get(w).cloned().or_else(|| shared(w)),
        }
    };
    let smashed = n.attribute("smashed") == Some("yes");
    for e in g.symbol.children().filter(El::is_element) {
        if e.has_tag_name("pin") {
            pin(p, e, at, g);
        } else if !(smashed && placed_apart(e)) {
            p.draw(e, at, &names);
        }
    }
    if smashed {
        apart(p, n, &names, false);
    }
}

/// A pin: a line from where nets join it to the symbol, its name inside and the number of
/// its pad above.
fn pin(p: &mut Painter, n: El<'_, '_>, at: Place, g: &Gate<'_, '_>) {
    const SYMBOLS: u32 = 94;
    const NAMES: u32 = 95;
    let long = match n.attribute("length") {
        Some("point") => 0.0,
        Some("short") => 2.54,
        Some("middle") => 5.08,
        _ => 7.62,
    };
    let own = Rot::of(n);
    let to = at.to * own.at(point(n, "x", "y"));
    let function = n.attribute("function").unwrap_or_default();
    let dot = if function.starts_with("dot") {
        1.27
    } else {
        0.0
    };
    if long > dot {
        let mut path = BezPath::new();
        path.move_to(Point::ORIGIN);
        path.line_to(Point::new(long - dot, 0.0));
        p.line(SYMBOLS, to * path, 0.1524, None, Cap::Round);
    }
    if dot > 0.0 {
        let c = Circle::new(Point::new(long - dot / 2.0, 0.0), dot / 2.0);
        p.line(SYMBOLS, to * c.to_path(TOLERANCE), 0.1524, None, Cap::Round);
    }
    if function.ends_with("clk") {
        let mut path = BezPath::new();
        path.move_to(Point::new(long, 0.9));
        path.line_to(Point::new(long + 1.5, 0.0));
        path.line_to(Point::new(long, -0.9));
        p.line(SYMBOLS, to * path, 0.1524, None, Cap::Round);
    }
    let name = n.attribute("name").unwrap_or_default();
    let visible = n.attribute("visible").unwrap_or("both");
    // Which way the pin runs on the sheet.
    let d = to * Point::new(1.0, 0.0) - to * Point::ORIGIN;
    let deg = d.y.atan2(d.x).to_degrees();
    let look = Look {
        size: 1.778,
        align: (-1, 0),
        bars: true,
        fixed: false,
        bold: false,
    };
    let turned = (false, deg, false, false);
    if matches!(visible, "both" | "pin") {
        // `GND@2` is one of several pins of the name.
        let shown = name.split('@').next().unwrap_or(name);
        let gap = if function.ends_with("clk") { 2.2 } else { 1.27 };
        let from = to * Point::new(long + gap, 0.0);
        p.write(NAMES, shown, from, turned, look);
    }
    if matches!(visible, "both" | "pad")
        && let Some(pads) = g.pads.get(name)
    {
        let first = pads.split_whitespace().next().unwrap_or(pads);
        let small = Look {
            size: 1.524,
            align: (1, -1),
            bars: false,
            ..look
        };
        // Always over the line, however the pin runs.
        let up = match (deg.round() as i64).rem_euclid(180) {
            90 => Vec2::new(-0.35, 0.0),
            _ => Vec2::new(0.0, 0.35),
        };
        let back = deg > 90.5 || deg < -89.5;
        let flat = if back { deg + 180.0 } else { deg };
        let small = Look {
            align: (if back { -1 } else { 1 }, -1),
            ..small
        };
        let from = to * Point::new((long - 0.5).max(0.0), 0.0) + up;
        p.write(NAMES, first, from, (false, flat, false, false), small);
    }
}

#[cfg(test)]
mod tests;
