//! Boards and footprint libraries. Lengths are in ten-thousandths of a mil, angles in
//! degrees counter-clockwise, y upwards.

use std::collections::{HashMap, HashSet};

use specular_vector::kurbo::{Affine, Arc, BezPath, Circle, Point, Rect, Shape as _, Vec2};
use specular_vector::{Color, HAlign, PcbInfo, PcbKind, SheetKind, VAlign, VectorScene};

use super::paint::{Coat, Face, Painter, Stand, through};
use super::{Cursor, Props, Streams, words};
use crate::geom::{TOLERANCE, oval, place, polygon, round_rect};
use crate::{Error, Limits};

/// A ten-thousandth of a mil in millimetres.
const UNIT: f64 = 2.54e-6;
/// No component, no polygon.
const NONE: u16 = 0xffff;
/// Belongs to the outline of the board.
const EDGE: u16 = 0xfffe;

const TOP: u32 = 1;
const BOTTOM: u32 = 32;
const PLANES: std::ops::RangeInclusive<u32> = 39..=54;
const KEEP_OUT: u32 = 56;
const MULTI: u32 = 74;
/// Mechanical layers past the sixteenth, and the outline of the board: numbers of our own.
const MECHANICAL: u32 = 1000;
const OUTLINE: u32 = 900;

/// The colours are Altium's, toned so that they show on a light and on a dark ground.
fn colour(n: u32) -> Color {
    let (r, g, b) = match n {
        TOP => (215, 50, 45),
        BOTTOM => (55, 85, 225),
        2..=31 => {
            const INNER: [(u8, u8, u8); 6] = [
                (190, 145, 30),
                (75, 165, 200),
                (40, 170, 95),
                (150, 105, 225),
                (35, 165, 165),
                (200, 95, 40),
            ];
            INNER[(n as usize - 2) % INNER.len()]
        }
        33 => (200, 170, 25),
        34 => (145, 130, 40),
        35 | 36 => (130, 130, 130),
        37 | 38 => (165, 60, 165),
        39..=54 => (45, 140, 60),
        KEEP_OUT => (215, 60, 200),
        58 => (150, 70, 170),
        59 => (45, 150, 45),
        60 => (150, 140, 40),
        55 | 73 => (185, 60, 70),
        MULTI => (150, 150, 155),
        OUTLINE => return Color::Foreground,
        _ => (190, 80, 180),
    };
    Color::Rgb(r, g, b)
}

fn rank(n: u32) -> u32 {
    match n {
        38 | 36 => 50 + n,
        34 => 150,
        BOTTOM => 200,
        2..=31 => 330 - n,
        39..=54 => 300 - (n - 39),
        TOP => 400,
        35 | 37 => 420 + n,
        33 => 480,
        MULTI => 500,
        OUTLINE => 700,
        n => 600 + n,
    }
}

fn plain_name(n: u32) -> String {
    match n {
        TOP => "Top Layer".into(),
        2..=31 => format!("Mid-Layer {}", n - 1),
        BOTTOM => "Bottom Layer".into(),
        33 => "Top Overlay".into(),
        34 => "Bottom Overlay".into(),
        35 => "Top Paste".into(),
        36 => "Bottom Paste".into(),
        37 => "Top Solder".into(),
        38 => "Bottom Solder".into(),
        39..=54 => format!("Internal Plane {}", n - 38),
        55 => "Drill Guide".into(),
        KEEP_OUT => "Keep-Out Layer".into(),
        57..=72 => format!("Mechanical {}", n - 56),
        73 => "Drill Drawing".into(),
        MULTI => "Multi-Layer".into(),
        OUTLINE => "Board Shape".into(),
        n if n > MECHANICAL => format!("Mechanical {}", n - MECHANICAL),
        n => n.to_string(),
    }
}

/// The layer a property names (`TOP`, `MID3`, `MECHANICAL14`).
fn named(s: &str) -> Option<u32> {
    let s = s.trim().to_uppercase();
    let tail = |word: &str| s.strip_prefix(word)?.parse::<u32>().ok();
    Some(match s.as_str() {
        "TOP" => TOP,
        "BOTTOM" => BOTTOM,
        "TOPOVERLAY" => 33,
        "BOTTOMOVERLAY" => 34,
        "TOPPASTE" => 35,
        "BOTTOMPASTE" => 36,
        "TOPSOLDER" => 37,
        "BOTTOMSOLDER" => 38,
        "DRILLGUIDE" => 55,
        "KEEPOUT" => KEEP_OUT,
        "DRILLDRAWING" => 73,
        "MULTILAYER" => MULTI,
        _ => {
            if let Some(n) = tail("MID").filter(|n| (1..=30).contains(n)) {
                n + 1
            } else if let Some(n) = tail("PLANE").filter(|n| (1..=16).contains(n)) {
                n + 38
            } else {
                mechanical(tail("MECHANICAL").filter(|n| (1..=1024).contains(n))?)
            }
        }
    })
}

fn mechanical(n: u32) -> u32 {
    if n <= 16 { 56 + n } else { MECHANICAL + n }
}

/// The layer of a binary record: a byte, and in newer files a number after it that knows
/// more mechanical layers.
fn numbered(old: u8, new: Option<u32>) -> u32 {
    match new.and_then(|n| n.checked_sub(0x0102_0000)) {
        Some(n @ 17..=1024) => mechanical(n),
        _ => u32::from(old),
    }
}

/// The body of a binary record. What it is too short for reads as nought.
#[derive(Clone, Copy)]
struct Body<'a>(&'a [u8]);

impl Body<'_> {
    fn bytes<const N: usize>(self, at: usize) -> Option<[u8; N]> {
        self.0.get(at..at.checked_add(N)?)?.try_into().ok()
    }

    fn u8(self, at: usize) -> u8 {
        self.0.get(at).copied().unwrap_or(0)
    }

    fn u16(self, at: usize) -> u16 {
        self.bytes(at).map_or(0, u16::from_le_bytes)
    }

    fn u32(self, at: usize) -> u32 {
        self.bytes(at).map_or(0, u32::from_le_bytes)
    }

    fn mm(self, at: usize) -> f64 {
        f64::from(self.bytes(at).map_or(0, i32::from_le_bytes)) * UNIT
    }

    fn point(self, at: usize) -> Point {
        Point::new(self.mm(at), self.mm(at + 4))
    }

    fn real(self, at: usize) -> f64 {
        let v = self.bytes(at).map_or(0.0, f64::from_le_bytes);
        if v.is_finite() { v } else { 0.0 }
    }

    fn len(self) -> usize {
        self.0.len()
    }
}

/// A corner of an outline: straight on to it, or round about a centre.
struct Corner {
    at: Point,
    round: Option<(Point, f64, f64, f64)>,
}

fn outline(corners: &[Corner]) -> BezPath {
    let mut path = BezPath::new();
    let mut go = |p: Point| match path.elements().is_empty() {
        true => path.move_to(p),
        false => path.line_to(p),
    };
    for c in corners {
        let Some((o, r, from, to)) = c.round else {
            go(c.at);
            continue;
        };
        let on = |deg: f64| o + Vec2::from_angle(deg.to_radians()) * r;
        let mut sweep = (to - from).rem_euclid(360.0);
        if sweep < 1e-9 {
            sweep = 360.0;
        }
        // It runs from the corner's own point, whichever end that is.
        let (a, by) = match on(from).distance(c.at) <= on(to).distance(c.at) {
            true => (from, sweep),
            false => (to, -sweep),
        };
        let steps = (by.abs() / 5.0).ceil().max(1.0) as u32;
        for i in 0..=steps {
            go(on(a + by * f64::from(i) / f64::from(steps)));
        }
    }
    if !path.elements().is_empty() {
        path.close_path();
    }
    path
}

/// The outline a list of properties holds: `VX0`, `VY0`, `KIND0` …
fn described(p: &Props) -> Vec<Corner> {
    let mut out = Vec::new();
    for i in 0..100_000 {
        let get = |k: &str| p.length(&format!("{k}{i}"));
        let (Some(x), Some(y)) = (get("VX"), get("VY")) else {
            break;
        };
        let deg = |k: &str| p.num(&format!("{k}{i}")).unwrap_or(0.0);
        let round = (deg("KIND") != 0.0).then(|| {
            let c = Point::new(get("CX").unwrap_or(0.0), get("CY").unwrap_or(0.0));
            (c, get("R").unwrap_or(0.0), deg("SA"), deg("EA"))
        });
        out.push(Corner {
            at: Point::new(x, y),
            round,
        });
    }
    out
}

/// What a board says about one of its parts.
struct Part {
    named: bool,
    commented: bool,
    designator: String,
    comment: String,
}

struct Reader {
    p: Painter,
    /// The texts by number, letters of every script in them.
    wide: HashMap<u32, String>,
    parts: Vec<Part>,
    drills: HashSet<u64>,
    /// Pours with copper of their own in the file.
    poured: HashSet<u16>,
    copper: HashSet<u32>,
    edge: Option<Rect>,
}

/// One kind of object after another: its bodies, `n` of them.
fn bodies<'a>(d: &'a [u8], at: &mut usize, n: usize) -> Option<Vec<Body<'a>>> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let head: [u8; 4] = d.get(*at..*at + 4)?.try_into().ok()?;
        let long = u32::from_le_bytes(head) as usize;
        let from = *at + 4;
        let body = d.get(from..from.checked_add(long)?)?;
        *at = from + long;
        out.push(Body(body));
    }
    Some(out)
}

const ARC: u8 = 1;
const PAD: u8 = 2;
const VIA: u8 = 3;
const TRACK: u8 = 4;
const TEXT: u8 = 5;
const FILL: u8 = 6;
const REGION: u8 = 11;
const SOLID: u8 = 12;

/// How the regions of a stream are to be taken.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Regions {
    /// With straight sides, of pours only: the others come again with their arcs.
    Poured,
    /// With arcs: all but the pours that have come already.
    Round,
    /// All of them, with straight sides.
    All,
}

impl Reader {
    fn new(limits: Limits, layers: &Props) -> Reader {
        let mut coats = HashMap::new();
        let mut add = |n: u32, name: Option<&str>| {
            let name = name.map(str::trim).filter(|s| !s.is_empty());
            coats.insert(
                n,
                Coat {
                    name: name.map_or_else(|| plain_name(n), str::to_owned),
                    color: colour(n),
                    place: rank(n),
                    // What only the factory needs, and what lies over everything else.
                    on: !matches!(n, 35..=38 | 55 | 73),
                    opacity: match n {
                        1..=32 | 39..=54 => 0.85,
                        _ => 1.0,
                    },
                },
            );
        };
        for n in 1..=82u32 {
            add(n, layers.get(&format!("LAYER{n}NAME")));
        }
        add(OUTLINE, None);
        for i in 0..1100 {
            let Some(name) = layers.get(&format!("LAYERV7_{i}NAME")) else {
                break;
            };
            let id = layers.int(&format!("LAYERV7_{i}LAYERID"));
            if let Ok(n @ 17..=1024) = u32::try_from(id - 0x0102_0000) {
                add(mechanical(n), Some(name));
            }
        }
        for n in 17..=1024 {
            let n = mechanical(n);
            coats.entry(n).or_insert_with(|| Coat {
                name: plain_name(n),
                color: colour(n),
                place: rank(n),
                on: true,
                opacity: 1.0,
            });
        }
        Reader {
            p: Painter::new(limits, coats),
            wide: HashMap::new(),
            parts: Vec::new(),
            drills: HashSet::new(),
            poured: HashSet::new(),
            copper: HashSet::new(),
            edge: None,
        }
    }

    /// Reads the records of a stream; `false` when it breaks off.
    fn records(&mut self, d: &[u8], from: usize, regions: Regions) -> bool {
        let mut at = from;
        while at + 5 <= d.len() && !self.p.full() {
            let kind = d[at];
            at += 1;
            let n = match kind {
                PAD => 6,
                TEXT => 2,
                ARC | VIA | TRACK | FILL | REGION | SOLID => 1,
                _ => return false,
            };
            let Some(b) = bodies(d, &mut at, n) else {
                return false;
            };
            match kind {
                ARC => self.arc(b[0]),
                PAD => self.pad(b[4], b[5]),
                VIA => self.via(b[0]),
                TRACK => self.track(b[0]),
                TEXT => self.text(b[0], b[1]),
                FILL => self.patch(b[0]),
                REGION => self.region(b[0], regions),
                _ => {}
            }
        }
        true
    }

    /// The layer something is on: what is only there to keep copper out goes to its own.
    fn layer(&mut self, b: Body<'_>, new: Option<usize>) -> u32 {
        if b.u8(2) == 2 {
            return KEEP_OUT;
        }
        let layer = numbered(
            b.u8(0),
            new.filter(|at| b.len() >= at + 4).map(|at| b.u32(at)),
        );
        if (1..=32).contains(&layer) {
            self.copper.insert(layer);
        }
        layer
    }

    fn track(&mut self, b: Body<'_>) {
        if b.u16(5) == EDGE {
            return;
        }
        let layer = self.layer(b, Some(41));
        self.note(b.u16(5), layer);
        let path = through(&[b.point(13), b.point(21)]);
        let color = self.p.color(layer);
        self.p.line(layer, color, path, b.mm(29).abs(), None);
        if (1..=32).contains(&layer) && b.u16(7) == NONE {
            self.p.count("track");
        }
    }

    /// Copper of a pour, wherever it comes from.
    fn note(&mut self, pour: u16, layer: u32) {
        if pour < EDGE && (1..=32).contains(&layer) {
            self.poured.insert(pour);
        }
    }

    fn arc(&mut self, b: Body<'_>) {
        if b.u16(5) == EDGE {
            return;
        }
        let layer = self.layer(b, Some(52));
        self.note(b.u16(5), layer);
        let (from, to) = (b.real(25), b.real(33));
        let mut sweep = (to - from).rem_euclid(360.0);
        if sweep < 1e-6 {
            sweep = 360.0;
        }
        let r = b.mm(21).abs();
        let arc = Arc::new(
            b.point(13),
            (r, r),
            from.to_radians(),
            sweep.to_radians(),
            0.0,
        );
        let color = self.p.color(layer);
        let path = arc.to_path(TOLERANCE);
        self.p.line(layer, color, path, b.mm(41).abs(), None);
        if (1..=32).contains(&layer) && b.u16(7) == NONE {
            self.p.count("track");
        }
    }

    fn patch(&mut self, b: Body<'_>) {
        let layer = self.layer(b, Some(42));
        let r = Rect::from_points(b.point(13), b.point(21));
        let turn = Affine::rotate_about(b.real(29).to_radians(), r.center());
        let color = self.p.color(layer);
        self.p.fill(layer, color, turn * r.to_path(TOLERANCE));
        self.p.count("fill");
    }

    fn region(&mut self, b: Body<'_>, how: Regions) {
        let pour = b.u16(5);
        let wanted = match how {
            Regions::Poured => pour < EDGE,
            Regions::Round => pour != EDGE && !self.poured.contains(&pour),
            Regions::All => pour != EDGE,
        };
        if !wanted {
            return;
        }
        let long = (b.u32(18) & 0xff_ffff) as usize;
        let from = 22 + long;
        let Some(list) = b.0.get(22..from) else {
            return;
        };
        let about = Props::parse(list);
        let layer = match about.get("V7_LAYER").and_then(named) {
            Some(n) if b.u8(2) != 2 => {
                if (1..=32).contains(&n) {
                    self.copper.insert(n);
                }
                n
            }
            _ => self.layer(b, None),
        };
        let mut c = Cursor { d: b.0, at: from };
        let round = how == Regions::Round;
        let Some(first) = ring(&mut c, round) else {
            return;
        };
        let mut path = outline(&first);
        for _ in 0..b.u16(14) {
            let Some(hole) = ring(&mut c, false) else {
                break;
            };
            path.extend(outline(&hole));
        }
        let color = self.p.color(layer);
        match about.int("KIND") {
            // A hole through the board.
            0 if about.yes("ISBOARDCUTOUT") => {
                let color = self.p.color(OUTLINE);
                self.p.line(OUTLINE, color, path, 0.1, None);
            }
            0 => {
                if how == Regions::Poured || pour != NONE {
                    self.note(pour, layer);
                }
                self.p.fill(layer, color, path);
                self.p.count("region");
            }
            2 => self.p.line(layer, color, path, 0.1, Some(&[4.0, 4.0])),
            // Where a pour leaves room, and hollows for parts: no copper.
            _ => {}
        }
    }

    fn hole(&mut self, d: f64) {
        self.p.count("hole");
        if d > 0.0 {
            self.drills.insert((d * 1000.0).round() as u64);
        }
    }

    fn pad(&mut self, b: Body<'_>, more: Body<'_>) {
        if b.len() < 110 {
            return;
        }
        let layer = self.layer(b, None);
        let own = place(b.point(13), b.real(52));
        let drill = b.mm(45).max(0.0);
        // Its hole, seen from the pad: round, square or long.
        let mut hole = (drill > 0.0 && layer == MULTI).then(|| {
            let turn = Affine::rotate(more.real(more_at::SLOT_TURN).to_radians());
            match more.u8(more_at::HOLE) {
                _ if more.len() < more_at::ALL => {
                    Circle::new(Point::ORIGIN, drill / 2.0).to_path(TOLERANCE)
                }
                1 => turn * round_rect(drill, drill, 0.0),
                2 => turn * oval(more.mm(more_at::SLOT).max(drill), drill),
                _ => Circle::new(Point::ORIGIN, drill / 2.0).to_path(TOLERANCE),
            }
        });
        let shape = |side: usize| {
            // Upper, middle, lower; in the longer list one for each of 32 layers.
            let (w, h) = (b.mm(21 + side * 8).abs(), b.mm(25 + side * 8).abs());
            let deep = [0, 1, 31][side];
            let long = more.len() >= more_at::ALL;
            let kind = match more.u8(more_at::SHAPES + deep) {
                9 if long => 9,
                _ => b.u8(49 + side),
            };
            let path = match kind {
                2 => round_rect(w, h, 0.0),
                3 => cut(w, h, w.min(h) / 4.0),
                9 => {
                    let part = f64::from(more.u8(more_at::CORNERS + deep).min(100)) / 100.0;
                    round_rect(w, h, w.min(h) / 2.0 * part)
                }
                _ => oval(w, h),
            };
            let off = match long {
                true => Vec2::new(
                    more.mm(more_at::OFF_X + deep * 4),
                    more.mm(more_at::OFF_Y + deep * 4),
                ),
                false => Vec2::ZERO,
            };
            Affine::translate(off) * path
        };
        let color = self.p.color(layer);
        if layer == MULTI {
            let mut top = own * shape(0);
            if b.u8(62) != 0 {
                // Another shape on the other side.
                let mut low = own * shape(2);
                low.extend(hole.iter().flat_map(|h| own * h.clone()));
                let color = self.p.color(BOTTOM);
                self.p.fill(BOTTOM, color, low);
            }
            if let Some(h) = hole.take() {
                top.extend(own * h);
            }
            self.p.fill(MULTI, color, top);
        } else {
            let side = if layer == BOTTOM { 2 } else { 0 };
            let side = if b.u8(62) == 0 { 0 } else { side };
            self.p.fill(layer, color, own * shape(side));
        }
        self.p.count("pad");
        if drill > 0.0 && layer == MULTI {
            self.hole(drill);
        }
    }

    fn via(&mut self, b: Body<'_>) {
        let (c, d, drill) = (b.point(13), b.mm(21).abs(), b.mm(25).abs());
        let mut path = Circle::new(c, d / 2.0).to_path(TOLERANCE);
        path.extend(Circle::new(c, drill / 2.0).to_path(TOLERANCE));
        let color = self.p.color(MULTI);
        self.p.fill(MULTI, color, path);
        self.p.count("via");
        self.hole(drill);
    }

    fn text(&mut self, b: Body<'_>, own: Body<'_>) {
        let long = b.len() >= 123;
        let text = match self.wide.get(&b.u32(115)).filter(|_| long) {
            Some(t) => t.clone(),
            None => {
                let n = usize::from(own.u8(0));
                words(own.0.get(1..1 + n).unwrap_or_default())
            }
        };
        let (comment, designator) = (long && b.u8(40) != 0, long && b.u8(41) != 0);
        let part = self.parts.get(usize::from(b.u16(7)));
        if part.is_some_and(|p| comment && !p.commented || designator && !p.named) {
            return;
        }
        let text = match (text.to_ascii_lowercase().as_str(), part) {
            (".designator", Some(p)) => p.designator.clone(),
            (".comment", Some(p)) => p.comment.clone(),
            (".layer_name", _) => {
                let n = u32::from(b.u8(0));
                (self.p.coats.get(&n)).map_or_else(|| plain_name(n), |c| c.name.clone())
            }
            _ => text.replace("\r\n", "\n"),
        };
        let new = (b.len() >= 230).then_some(226);
        let layer = self.layer(b, new);
        let mut kind = if long { b.u8(43) } else { 0 };
        if long && b.len() >= 230 {
            kind = b.u8(160);
        }
        let outlines = kind == 1;
        let height = b.mm(21).abs();
        let family = outlines.then(|| {
            let units: Vec<u16> = (0..32).map(|i| b.u16(46 + i * 2)).collect();
            let end = units.iter().position(|u| *u == 0).unwrap_or(32);
            String::from_utf16_lossy(&units[..end])
        });
        let face = Face {
            // The height of a font is that of its whole line.
            cap: if outlines { height * 0.62 } else { height },
            family: family.filter(|f| !f.is_empty()),
            bold: match outlines {
                true => b.u8(44) != 0,
                false => b.mm(36) > height * 0.2,
            },
            italic: outlines && b.u8(45) != 0,
            ..Face::default()
        };
        let mirror = b.u8(35) != 0;
        let mut to = place(b.point(13), b.real(27));
        if mirror {
            to *= Affine::FLIP_X;
        }
        if kind == 2 {
            self.p.warn("Barcodes are drawn as text");
        }
        let (w, h) = (b.mm(124).abs(), b.mm(128).abs());
        let framed = match b.len() {
            n if n >= 232 => b.u8(230) != 0,
            n => n >= 133 && w > 0.0 && h > 0.0,
        };
        let (mut across, mut up) = (HAlign::Left, VAlign::Baseline);
        let mut wrap = 0.0;
        if framed && w > 0.0 && h > 0.0 {
            // Nine places in the frame, down one column after the other.
            let n = b.u8(132);
            let (col, row) = match n {
                1..=9 => ((n - 1) / 3, (n - 1) % 3),
                _ => (0, 0),
            };
            let m = b.mm(111).clamp(0.0, w.min(h) / 4.0);
            let x = [m, w / 2.0, w - m][usize::from(col)];
            let y = [h - m, h / 2.0, m][usize::from(row)];
            across = [HAlign::Left, HAlign::Center, HAlign::Right][usize::from(col)];
            up = [VAlign::Top, VAlign::Middle, VAlign::Bottom][usize::from(row)];
            to *= Affine::translate((x, y));
            wrap = w - 2.0 * m;
        }
        let mut color = self.p.color(layer);
        if outlines && b.u8(110) != 0 {
            // White on a bar of the layer's colour.
            let m = b.mm(111).max(0.0);
            let (w, h) = match b.u8(123) != 0 && w > 0.0 && h > 0.0 {
                true => (w, h),
                false => {
                    let n = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
                    let lines = text.lines().count().max(1);
                    let w = n as f64 * height * 0.5 + 2.0 * m;
                    (w, lines as f64 * height + 2.0 * m)
                }
            };
            let around = Rect::new(-m, -m, w - m, h - m).to_path(TOLERANCE);
            let mut base = place(b.point(13), b.real(27));
            if mirror {
                base *= Affine::FLIP_X;
            }
            self.p.fill(layer, color, base * around);
            color = Color::Clear;
        }
        let at = Stand {
            to,
            h: across,
            v: up,
            wrap,
        };
        self.p.text(layer, color, &text, at, &face);
        self.p.count("text");
    }

    /// Pours without copper in the file: only where they would be.
    fn pour(&mut self, i: usize, p: &Props) {
        let known = u16::try_from(i).is_ok_and(|i| self.poured.contains(&i));
        let Some(layer) = p.get("LAYER").and_then(named) else {
            return;
        };
        if known || p.text("HATCHSTYLE") == "None" || PLANES.contains(&layer) {
            return;
        }
        let path = outline(&described(p));
        if path.elements().is_empty() {
            return;
        }
        let color = self.p.color(layer);
        self.p.line(layer, color, path, 0.0, None);
        self.p.warn("Copper pours are drawn as outlines");
    }

    fn dimension(&mut self, p: &Props) {
        let layer = match (p.get("LAYER_V7"), p.get("LAYER")) {
            (Some(a), b) => named(a).or_else(|| named(b?)),
            (None, b) => b.and_then(named),
        };
        let layer = layer.unwrap_or(57);
        let at = |x: &str, y: &str| Some(Point::new(p.length(x)?, p.length(y)?));
        let pick = |i: u32| {
            at(
                &format!("REFERENCE{i}POINTX"),
                &format!("REFERENCE{i}POINTY"),
            )
        };
        let spot = at("X1", "Y1");
        let width = p.length("LINEWIDTH").unwrap_or(0.254);
        let color = self.p.color(layer);
        self.p.count("dimension");
        match (p.int("DIMENSIONKIND"), pick(0), pick(1), spot) {
            (1, Some(a), Some(b), Some(on)) => {
                let away = on - a;
                let turn = p.num("ANGLE").unwrap_or(0.0).to_radians();
                let along = match away.hypot() > 1e-6 {
                    true => Vec2::new(-away.y, away.x) / away.hypot(),
                    false => Vec2::from_angle(turn),
                };
                let end = on + along * (b - on).dot(along);
                for (from, to) in [(a, on), (b, end)] {
                    self.p.line(layer, color, through(&[from, to]), width, None);
                }
                self.arrow(layer, on, end, width, p);
                let long = (end - on).hypot();
                self.length(layer, on.midpoint(end), along, long, p);
            }
            (4, Some(a), Some(b), _) => {
                let mut points = vec![a, b];
                points.extend((2..200).map_while(pick));
                self.p.line(layer, color, through(&points), width, None);
                self.tip(layer, a, b, p);
                let text = p.text("TEXTFORMAT").to_owned();
                let last = points[points.len() - 1];
                self.words(layer, last, Vec2::new(1.0, 0.0), HAlign::Left, &text, p);
            }
            (7, _, _, Some(c)) => {
                let r = p.length("HEIGHT").unwrap_or(0.0).abs();
                let turn = p.num("ANGLE").unwrap_or(0.0).to_radians();
                for a in [turn, turn + std::f64::consts::FRAC_PI_2] {
                    let v = Vec2::from_angle(a) * r;
                    self.p
                        .line(layer, color, through(&[c - v, c + v]), width, None);
                }
            }
            _ => self.p.warn("a dimension was not drawn"),
        }
    }

    /// The line of a dimension with a head at both ends.
    fn arrow(&mut self, layer: u32, a: Point, b: Point, width: f64, p: &Props) {
        let color = self.p.color(layer);
        self.p.line(layer, color, through(&[a, b]), width, None);
        self.tip(layer, a, b, p);
        self.tip(layer, b, a, p);
    }

    /// A head at `a` for a line that comes from `b`.
    fn tip(&mut self, layer: u32, a: Point, b: Point, p: &Props) {
        let d = b - a;
        if d.hypot() < 1e-6 {
            return;
        }
        let size = p.length("ARROWSIZE").unwrap_or(1.5).min(d.hypot());
        let (d, n) = (
            d / d.hypot() * size,
            Vec2::new(-d.y, d.x) / d.hypot() * size,
        );
        let color = self.p.color(layer);
        let path = polygon(&[a, a + d + n * 0.2, a + d - n * 0.2]);
        self.p.fill(layer, color, path);
    }

    fn length(&mut self, layer: u32, at: Point, along: Vec2, mm: f64, p: &Props) {
        let (v, unit) = match p.text("TEXTDIMENSIONUNIT") {
            "Inches" => (mm / 25.4, "in"),
            "Mils" => (mm / 0.0254, "mil"),
            "Centimeters" => (mm / 10.0, "cm"),
            _ => (mm, "mm"),
        };
        let digits = p.num("TEXTPRECISION").unwrap_or(2.0).clamp(0.0, 6.0) as usize;
        let text = format!("{v:.digits$} {unit}");
        self.words(layer, at, along, HAlign::Center, &text, p);
    }

    fn words(&mut self, layer: u32, at: Point, along: Vec2, h: HAlign, text: &str, p: &Props) {
        let mut deg = along.atan2().to_degrees();
        if deg > 90.0 + 1e-6 || deg <= -90.0 + 1e-6 {
            deg += 180.0;
        }
        let cap = p.length("TEXTHEIGHT").unwrap_or(1.0).clamp(0.05, 100.0);
        let stand = Stand {
            to: place(at, deg) * Affine::translate((0.0, cap * 0.4)),
            h,
            v: VAlign::Baseline,
            wrap: 0.0,
        };
        let face = Face {
            cap,
            ..Face::default()
        };
        let color = self.p.color(layer);
        self.p.text(layer, color, text, stand, &face);
    }
}

/// Where things are in the longer list a pad may have.
mod more_at {
    /// After the sizes (29 × 2 lengths), the shapes (29) and a byte.
    pub const HOLE: usize = 262;
    pub const SLOT: usize = 263;
    pub const SLOT_TURN: usize = 267;
    pub const OFF_X: usize = 275;
    pub const OFF_Y: usize = 403;
    pub const SHAPES: usize = 532;
    pub const CORNERS: usize = 564;
    pub const ALL: usize = 596;
}

/// A rectangle with its corners cut off.
fn cut(w: f64, h: f64, c: f64) -> BezPath {
    let (x, y) = (w / 2.0, h / 2.0);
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

/// One outline of a region: corners in doubles, or in the longer form that knows arcs.
fn ring(c: &mut Cursor<'_>, round: bool) -> Option<Vec<Corner>> {
    let n = u32::try_from(c.i32()?).ok()? as usize + usize::from(round);
    let size = if round { 37 } else { 16 };
    let all = c.take(n.checked_mul(size)?)?;
    let one = |b: &[u8]| {
        let b = Body(b);
        match round {
            true => Corner {
                at: b.point(1),
                round: (b.u8(0) != 0).then(|| (b.point(9), b.mm(17), b.real(21), b.real(29))),
            },
            false => Corner {
                at: Point::new(b.real(0) * UNIT, b.real(8) * UNIT),
                round: None,
            },
        }
    };
    Some(all.chunks_exact(size).map(one).collect())
}

/// Property lists one after the other, `skip` bytes before each.
fn lists(d: &[u8], skip: usize) -> Vec<Props> {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        at += skip;
        let Some((_, b)) = super::framed(d, &mut at) else {
            return out;
        };
        out.push(Props::parse(b));
    }
}

/// The texts that need more than one code page: a number, how many bytes, UTF-16.
fn wide_texts(d: &[u8]) -> HashMap<u32, String> {
    let mut c = Cursor { d, at: 0 };
    let mut out = HashMap::new();
    while let (Some(i), Some(n)) = (c.i32(), c.i32()) {
        let Some(b) = usize::try_from(n).ok().and_then(|n| c.take(n)) else {
            break;
        };
        let units: Vec<u16> = (b.as_chunks::<2>().0.iter())
            .map(|b| u16::from_le_bytes(*b))
            .take_while(|u| *u != 0)
            .collect();
        out.insert(i as u32, String::from_utf16_lossy(&units));
    }
    out
}

pub(super) fn board(get: &Streams<'_>, limits: Limits) -> Result<VectorScene, Error> {
    let list = |name: &str, skip: usize| {
        let d = get(&format!("{name}/Data"));
        d.map(|d| lists(&d, skip)).unwrap_or_default()
    };
    let about = list("Board6", 0);
    let about = about.into_iter().next().unwrap_or_default();
    let mut r = Reader::new(limits, &about);
    r.wide = get("WideStrings6/Data").map_or_else(HashMap::new, |d| wide_texts(&d));
    for p in list("Components6", 0) {
        r.parts.push(Part {
            named: p.get("NAMEON").is_none_or(|v| v == "TRUE"),
            commented: p.yes("COMMENTON"),
            designator: p.text("SOURCEDESIGNATOR").to_owned(),
            comment: p.text("COMMENT").to_owned(),
        });
    }
    let edge = outline(&described(&about));
    if !edge.elements().is_empty() {
        r.edge = Some(edge.bounding_box());
        let color = r.p.color(OUTLINE);
        r.p.line(OUTLINE, color, edge, 0.1, None);
    }
    let round = get("ShapeBasedRegions6/Data").filter(|d| !d.is_empty());
    let straight = match round.is_some() {
        true => Regions::Poured,
        false => Regions::All,
    };
    let mut whole = true;
    for name in ["Regions6", "ShapeBasedRegions6"] {
        let how = match name {
            "Regions6" => straight,
            _ => Regions::Round,
        };
        if let Some(d) = get(&format!("{name}/Data")) {
            whole &= r.records(&d, 0, how);
        }
    }
    for name in ["Fills6", "Tracks6", "Arcs6", "Vias6", "Pads6", "Texts6"] {
        if let Some(d) = get(&format!("{name}/Data")) {
            whole &= r.records(&d, 0, Regions::All);
        }
    }
    for (i, p) in list("Polygons6", 0).iter().enumerate() {
        r.pour(i, p);
    }
    for p in list("Dimensions6", 2) {
        r.dimension(&p);
    }
    if !whole {
        r.p.warn("The file is damaged: some of its records can not be read");
    }
    if get("EmbeddedBoards6/Data").is_some_and(|d| d.len() > 4) {
        r.p.warn("Boards embedded in this one are not drawn");
    }
    let nets = list("Nets6", 0).len() as u64;
    let parts = r.parts.len() as u64;
    let page = r.p.page("Board");
    let edge = r.edge.or(page.bounds);
    let info = PcbInfo {
        kind: PcbKind::KicadBoard,
        generator: Some("Altium Designer".into()),
        size_mm: edge.map(|e| (e.width(), e.height())),
        copper_layers: stack(&about).unwrap_or(r.copper.len() as u32),
        components: parts,
        nets,
        ..facts(&r)
    };
    Ok(r.p.scene(vec![page], SheetKind::Model, info))
}

fn facts(r: &Reader) -> PcbInfo {
    PcbInfo {
        tracks: r.p.counted("track"),
        vias: r.p.counted("via"),
        holes: r.p.counted("hole"),
        drill_sizes: r.drills.len() as u32,
        ..PcbInfo::default()
    }
}

/// How many layers of copper follow on another from the top one down.
fn stack(about: &Props) -> Option<u32> {
    let mut seen = HashSet::new();
    let mut now = TOP;
    while (1..=54).contains(&now) && seen.insert(now) {
        if now == BOTTOM {
            return Some(seen.len() as u32);
        }
        now = u32::try_from(about.int(&format!("LAYER{now}NEXT"))).ok()?;
    }
    None
}

/// Every footprint of a library on a page of its own.
pub(super) fn footprints(
    get: &Streams<'_>,
    names: &[String],
    limits: Limits,
) -> Result<VectorScene, Error> {
    let about = get("Library/Data").map(|d| lists(&d, 0).into_iter().next().unwrap_or_default());
    let mut r = Reader::new(limits, &about.unwrap_or_default());
    let mut pages = Vec::new();
    let mut whole = true;
    for name in names {
        if pages.len() >= limits.sheets {
            r.p.warn("too many footprints: the rest is left out");
            break;
        }
        let Some(d) = get(&format!("{name}/Data")) else {
            continue;
        };
        let mut at = 0;
        let Some(head) = bodies(&d, &mut at, 1) else {
            whole = false;
            continue;
        };
        let n = usize::from(head[0].u8(0));
        let title = words(head[0].0.get(1..1 + n).unwrap_or_default());
        r.wide = get(&format!("{name}/WideStrings")).map_or_else(HashMap::new, |d| coded(&d));
        whole &= r.records(&d, at, Regions::All);
        pages.push(r.p.page(if title.is_empty() { name } else { &title }));
    }
    if pages.is_empty() {
        return Err(Error::Unsupported("a library without footprints".into()));
    }
    if !whole {
        r.p.warn("The file is damaged: some of its records can not be read");
    }
    let info = PcbInfo {
        kind: PcbKind::KicadBoard,
        generator: Some("Altium Designer".into()),
        components: pages.len() as u64,
        ..facts(&r)
    };
    Ok(crate::library::roomy(r.p.scene(
        pages,
        SheetKind::Layout,
        info,
    )))
}

/// The texts of a footprint: `ENCODEDTEXT0=65,66,67`.
fn coded(d: &[u8]) -> HashMap<u32, String> {
    let Some(p) = lists(d, 0).into_iter().next() else {
        return HashMap::new();
    };
    let one = |(k, v): (&String, &String)| {
        let i: u32 = k.strip_prefix("ENCODEDTEXT")?.parse().ok()?;
        let units: Vec<u16> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        Some((i, String::from_utf16_lossy(&units)))
    };
    p.0.iter().filter_map(one).collect()
}
