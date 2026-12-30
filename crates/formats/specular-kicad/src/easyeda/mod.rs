//! EasyEDA (LCEDA): the documents of the standard edition ([`standard`], JSON) and the
//! projects and libraries of the professional one ([`pro`], lines of JSON in a package).
//!
//! Schematics, symbols, boards and footprints, a page each. The formats are not written down
//! by their maker; what the fields mean is known from other programs that read them. No file
//! of the programs themselves was at hand to check the drawing against.

mod pro;
mod raw;
mod standard;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use specular_vector::kurbo::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use specular_vector::{
    Color, HAlign, Item, PcbInfo, PcbKind, Picture, Shape, SheetKind, VAlign, VectorScene,
};

use crate::altium::paint::{Coat, Face, Page, Painter, Stand};
use crate::geom::TOLERANCE;
use crate::{Error, Limits};

pub use pro::{is_pro, scene as pro};
pub use standard::{is_standard, scene as standard};

/// Ten mils, in millimetres.
const TEN_MILS: f64 = 0.254;
/// One mil, in millimetres.
const MIL: f64 = 0.0254;

/// The layers of schematics; those of boards have the numbers the files give them.
const WIRES: u32 = 10_001;
const PARTS: u32 = 10_002;
const PINS: u32 = 10_003;
const NAMES: u32 = 10_004;
const LABELS: u32 = 10_005;
const DRAWN: u32 = 10_006;
const JOINTS: u32 = 10_007;

/// What the numbers of a board's layers mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edition {
    Standard,
    Pro,
}

impl Edition {
    /// Name, colour, how far up it lies, whether it is shown at first.
    fn layer(self, n: u32) -> (String, [u8; 3], u32, bool) {
        let one = |s: &str, c: [u8; 3], place: u32, on: bool| (s.to_owned(), c, place, on);
        match (n, self) {
            (1, _) => one("Top Layer", [255, 0, 0], 400, true),
            (2, _) => one("Bottom Layer", [0, 0, 255], 200, true),
            (3, _) => one("Top Silkscreen Layer", [255, 204, 0], 480, true),
            (4, _) => one("Bottom Silkscreen Layer", [102, 204, 51], 150, true),
            (5, Edition::Standard) | (7, Edition::Pro) => {
                one("Top Paste Mask Layer", [128, 128, 128], 460, false)
            }
            (6, Edition::Standard) | (8, Edition::Pro) => {
                one("Bottom Paste Mask Layer", [128, 0, 0], 90, false)
            }
            (7, Edition::Standard) | (5, Edition::Pro) => {
                one("Top Solder Mask Layer", [128, 0, 128], 450, false)
            }
            (8, Edition::Standard) | (6, Edition::Pro) => {
                one("Bottom Solder Mask Layer", [170, 0, 255], 80, false)
            }
            (10, Edition::Standard) | (11, Edition::Pro) => {
                one("Board Outline Layer", [255, 0, 255], 700, true)
            }
            (11, Edition::Standard) | (12, Edition::Pro) => {
                one("Multi-Layer", [160, 160, 160], 500, true)
            }
            (12, Edition::Standard) | (13, Edition::Pro) => {
                one("Document Layer", [150, 150, 150], 600, true)
            }
            (13, Edition::Standard) | (9, Edition::Pro) => {
                one("Top Assembly Layer", [51, 204, 153], 470, false)
            }
            (14, Edition::Standard) | (10, Edition::Pro) => {
                one("Bottom Assembly Layer", [85, 85, 255], 100, false)
            }
            (15 | 14, _) if n == self.mechanical() => {
                one("Mechanical Layer", [240, 34, 240], 610, true)
            }
            _ => match self.inner(n) {
                Some(i) => {
                    const ALL: [[u8; 3]; 6] = [
                        [153, 153, 102],
                        [0, 128, 0],
                        [0, 200, 120],
                        [188, 142, 0],
                        [112, 219, 250],
                        [0, 204, 102],
                    ];
                    let color = ALL[(i as usize - 1) % ALL.len()];
                    one(&format!("Inner Layer {i}"), color, 330 - i, true)
                }
                None => one(&format!("Layer {n}"), [150, 120, 150], 620 + n % 1000, true),
            },
        }
    }

    fn mechanical(self) -> u32 {
        match self {
            Edition::Standard => 15,
            Edition::Pro => 14,
        }
    }

    /// Which inner layer of copper it is, from 1.
    fn inner(self, n: u32) -> Option<u32> {
        let first = match self {
            Edition::Standard => 21,
            Edition::Pro => 15,
        };
        (first..first + 32).contains(&n).then(|| n - first + 1)
    }

    fn copper(self, n: u32) -> bool {
        matches!(n, 1 | 2) || self.inner(n).is_some()
    }

    fn outline(self) -> u32 {
        match self {
            Edition::Standard => 10,
            Edition::Pro => 11,
        }
    }

    /// All copper layers: where the pads with a hole are.
    fn multi(self) -> u32 {
        self.outline() + 1
    }

    /// The layer seen from the other side of the board.
    fn under(self, n: u32) -> u32 {
        match (n, self) {
            (1, _) => 2,
            (2, _) => 1,
            (3, _) => 4,
            (4, _) => 3,
            (5, _) => 6,
            (6, _) => 5,
            (7, _) => 8,
            (8, _) => 7,
            (9, Edition::Pro) => 10,
            (10, Edition::Pro) => 9,
            (13, Edition::Standard) => 14,
            (14, Edition::Standard) => 13,
            _ => n,
        }
    }
}

/// What all pages of a file are drawn with.
struct Pages {
    p: Painter,
    edition: Edition,
    pages: Vec<Page>,
    /// Of each page, what it is, and what of it is shown at first if not all.
    kinds: Vec<(SheetKind, Option<Rect>)>,
    /// Copper layers something lies on.
    copper: std::collections::BTreeSet<u32>,
    drills: std::collections::BTreeSet<u64>,
    /// Size of the first board.
    size: Option<(f64, f64)>,
    boards: u32,
    /// Records of kinds that are not known.
    unknown: u64,
}

impl Pages {
    fn new(limits: &Limits, edition: Edition) -> Pages {
        let coat = |n, name: &str, c, place| {
            let coat = Coat {
                name: name.to_owned(),
                color: c,
                place,
                on: true,
                opacity: 1.0,
            };
            (n, coat)
        };
        let coats = [
            coat(DRAWN, "Graphics", Color::Foreground, 1),
            coat(WIRES, "Wires", Color::Rgb(0, 136, 0), 2),
            coat(PARTS, "Symbols", Color::Rgb(136, 0, 0), 3),
            coat(PINS, "Pins", Color::Rgb(136, 0, 0), 4),
            coat(NAMES, "Pin names", Color::Rgb(0, 0, 200), 5),
            coat(LABELS, "Labels", Color::Rgb(0, 0, 128), 6),
            coat(JOINTS, "Junctions", Color::Rgb(204, 0, 0), 7),
        ];
        Pages {
            p: Painter::new(*limits, HashMap::from(coats)),
            edition,
            pages: Vec::new(),
            kinds: Vec::new(),
            copper: std::collections::BTreeSet::new(),
            drills: std::collections::BTreeSet::new(),
            size: None,
            boards: 0,
            unknown: 0,
        }
    }

    /// Notes that there is a layer `n` of a board.
    fn layer(&mut self, n: u32) -> u32 {
        if n < WIRES && !self.p.coats.contains_key(&n) {
            let (name, [r, g, b], place, on) = self.edition.layer(n);
            let coat = Coat {
                name,
                color: Color::Rgb(r, g, b),
                place,
                on,
                opacity: 1.0,
            };
            self.p.coats.insert(n, coat);
        }
        if self.edition.copper(n) {
            self.copper.insert(n);
        }
        n
    }

    /// A shape in the colour of its layer.
    fn fill(&mut self, n: u32, path: BezPath) {
        let n = self.layer(n);
        let color = self.p.color(n);
        self.p.fill(n, color, path);
    }

    fn line(&mut self, n: u32, path: BezPath, width: f64) {
        let n = self.layer(n);
        let color = self.p.color(n);
        self.p.line(n, color, path, width, None);
    }

    fn hole(&mut self, d: f64) {
        self.p.count("hole");
        if d > 0.0 {
            self.drills.insert((d * 1000.0).round() as u64);
        }
    }

    /// A picture in the unit square (y down) of `to`; `false`: it is not in the file, and
    /// only its frame is drawn.
    fn picture(&mut self, layer: u32, url: &str, to: Affine) {
        let path = to * specular_vector::kurbo::Rect::new(0.0, 0.0, 1.0, 1.0).to_path(TOLERANCE);
        match inside(url) {
            Some(data) => {
                let shape = Shape::Picture {
                    path,
                    to,
                    picture: std::sync::Arc::new(Picture::embedded(data)),
                    opacity: 255,
                };
                self.p.put(layer, Color::Foreground, shape);
            }
            None => {
                self.p.count("picture");
                self.p.line(layer, Color::Foreground, path, 0.0, None);
            }
        }
    }

    /// Ends a page. Nothing on it: there is none.
    fn end(&mut self, name: &str, kind: SheetKind) {
        let mut page = self.p.page(name);
        if page.items.is_empty() {
            return;
        }
        if kind == SheetKind::Layout {
            page.bounds = page.bounds.map(|b| b.inflate(4.0, 4.0));
        }
        self.pages.push(page);
        self.kinds.push((kind, None));
    }

    /// Ends the page of a board: how large it is says its outline.
    fn board(&mut self, name: &str) {
        let outline = self.edition.outline();
        let page = self.p.page(name);
        let of = |i: &Item| match &i.shape {
            Shape::Fill { path, .. } | Shape::Stroke { path, .. } => Some(path.bounding_box()),
            _ => None,
        };
        let edge = (page.items.iter())
            .filter(|(l, _)| *l == outline)
            .filter_map(|(_, i)| of(i))
            .reduce(|a, b| a.union(b));
        // What parts have on their layers for notes can lie far off the board.
        let core = (page.items.iter())
            .filter(|(l, _)| *l == outline || self.edition.copper(*l))
            .filter_map(|(_, i)| of(i))
            .reduce(|a, b| a.union(b));
        let shown = page.bounds.zip(core).and_then(|(all, core)| {
            let far = all.width() > core.width() * 4.0 || all.height() > core.height() * 4.0;
            let room = core.width().max(core.height()) * 0.1;
            far.then(|| all.intersect(core.inflate(room, room)))
        });
        if page.items.is_empty() {
            return;
        }
        self.boards += 1;
        let whole = edge.or(page.bounds);
        self.size = self.size.or(whole.map(|e| (e.width(), e.height())));
        self.pages.push(page);
        self.kinds.push((SheetKind::Model, shown));
    }

    fn scene(mut self, project: Option<String>, nets: usize) -> Result<VectorScene, Error> {
        if self.pages.is_empty() {
            return Err(Error::Malformed("There is nothing in the file.".into()));
        }
        if self.unknown > 0 {
            let n = self.unknown;
            self.p
                .warn(format!("{n} objects of other kinds are not drawn"));
        }
        let frames = self.p.counted("picture");
        if frames > 0 {
            self.p
                .warn(format!("{frames} images are drawn as their frames"));
        }
        let sheets = self.kinds.iter().filter(|k| k.0 == SheetKind::Layout);
        let info = PcbInfo {
            kind: match self.boards {
                0 => PcbKind::KicadSchematic,
                _ => PcbKind::KicadBoard,
            },
            generator: Some("EasyEDA".into()),
            project,
            size_mm: self.size,
            copper_layers: self.copper.len() as u32,
            components: self.p.counted("component"),
            nets: nets as u64,
            tracks: self.p.counted("track") + self.p.counted("wire"),
            vias: self.p.counted("via"),
            holes: self.p.counted("hole"),
            drill_sizes: self.drills.len() as u32,
            sheets: sheets.count() as u32,
            ..PcbInfo::default()
        };
        let kinds = self.kinds;
        let mut s = self.p.scene(self.pages, SheetKind::Layout, info);
        for (sheet, (kind, shown)) in s.sheets.iter_mut().zip(kinds) {
            (sheet.kind, sheet.shown) = (kind, shown);
        }
        s.format = "EasyEDA".into();
        s.release = None;
        Ok(s)
    }
}

/// The bytes of a picture kept in its address.
fn inside(url: &str) -> Option<Vec<u8>> {
    let (head, data) = url.trim().strip_prefix("data:")?.split_once(',')?;
    if !head.contains("base64") {
        return None;
    }
    let bare: Vec<u8> = (data.bytes())
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    crate::geom::base64(&bare).filter(|d| !d.is_empty())
}

/// `#rrggbb` or `#rgb`; `None`: there is no colour.
fn colour(s: &str) -> Option<Color> {
    let h = s.trim().strip_prefix('#')?;
    let n = u32::from_str_radix(h, 16).ok()?;
    let [_, r, g, b] = n.to_be_bytes();
    match h.len() {
        6 => Some(Color::Rgb(r, g, b)),
        3 => {
            let wide = |s: u32| ((n >> s & 15) * 17) as u8;
            Some(Color::Rgb(wide(8), wide(4), wide(0)))
        }
        _ => None,
    }
}

/// White and black things are seen on any background.
fn seen(c: Color) -> Color {
    match c {
        Color::Rgb(r, g, b) if r.min(g).min(b) > 235 || r.max(g).max(b) < 20 => Color::Foreground,
        c => c,
    }
}

/// Text in the pages' own way of writing: `&lt;` and the like, `\n` for a new line.
fn written(s: &str) -> String {
    let mut t = s.replace("\\n", "\n").replace("\r\n", "\n");
    if t.contains('&') {
        for (from, to) in [
            ("&nbsp;", " "),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&#39;", "'"),
            ("&#039;", "'"),
            ("&amp;", "&"),
        ] {
            t = t.replace(from, to);
        }
    }
    t
}

fn other(v: VAlign) -> VAlign {
    match v {
        VAlign::Top => VAlign::Baseline,
        VAlign::Middle => VAlign::Middle,
        VAlign::Baseline | VAlign::Bottom => VAlign::Top,
    }
}

fn across(h: HAlign) -> HAlign {
    match h {
        HAlign::Left => HAlign::Right,
        HAlign::Right => HAlign::Left,
        h => h,
    }
}

/// Where a text of a turned or mirrored part stands: it is never mirrored or upside down,
/// but lies on the same side of its point as in the part.
fn upright(t: Affine, at: Point, deg: f64, h: HAlign, v: VAlign) -> Stand {
    let [a, b, c, d, ..] = t.as_coeffs();
    let (sin, cos) = deg.to_radians().sin_cos();
    let along = Vec2::new(a * cos + c * sin, b * cos + d * sin);
    let up = Vec2::new(c * cos - a * sin, d * cos - b * sin);
    let (mut h, mut v) = (h, v);
    if along.cross(up) < 0.0 {
        v = other(v);
    }
    let mut turn = along.y.atan2(along.x).to_degrees().rem_euclid(360.0);
    if turn > 90.5 && turn < 270.5 {
        turn -= 180.0;
        (h, v) = (across(h), other(v));
    }
    Stand {
        to: crate::geom::place(t * at, turn),
        h,
        v,
        wrap: 0.0,
    }
}

/// A plain face; `family` empty or `default`: none is asked for.
fn face(cap: f64, family: &str) -> Face {
    let family = family.trim();
    let own = !family.is_empty() && !family.eq_ignore_ascii_case("default");
    Face {
        cap,
        family: own.then(|| family.to_owned()),
        ..Face::default()
    }
}

/// The arc from `a` to `b` that turns by `deg`, counter-clockwise.
fn bent(a: Point, b: Point, deg: f64) -> BezPath {
    let d = b - a;
    let half = deg.to_radians() / 2.0;
    if d.hypot() < 1e-9 || half.sin().abs() < 1e-6 {
        return crate::altium::paint::through(&[a, b]);
    }
    let c = a.midpoint(b) + Vec2::new(-d.y, d.x) / 2.0 / half.tan();
    crate::geom::arc_angle(c, a, deg)
}
