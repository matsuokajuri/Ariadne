//! Schematics and symbol libraries. One unit is a hundredth of an inch, y goes upwards; every
//! object says where it is on the sheet, also those that belong to a part.

use std::collections::HashMap;
use std::io::Read as _;

use specular_vector::kurbo::{Affine, Arc, BezPath, Circle, Point, Rect, Shape as _, Vec2};
use specular_vector::{
    Color, HAlign, PcbInfo, PcbKind, Picture, Shape, SheetKind, VAlign, VectorScene,
};

use super::paint::{Coat, Face, Painter, Stand, through};
use super::{Props, framed, words};
use crate::geom::{TOLERANCE, place, polygon, round_rect};
use crate::{Error, Limits};

/// A unit in millimetres.
const UNIT: f64 = 0.254;

// The layers of the drawing, bottom first.
const PAPER: u32 = 0;
const DRAWN: u32 = 1;
const PARTS: u32 = 2;
const BLOCKS: u32 = 3;
const WIRES: u32 = 4;
const NAMES: u32 = 5;

/// How long after its compressed form a picture may be.
const MAX_PICTURE: u64 = 256 << 20;

/// `n`'s bytes are red, green and blue, red the lowest.
fn colour(n: i64) -> Color {
    let [r, g, b, _] = (n.clamp(0, 0xff_ffff) as u32).to_le_bytes();
    Color::Rgb(r, g, b)
}

#[derive(Clone, Default)]
struct Font {
    family: String,
    size: f64,
    bold: bool,
    italic: bool,
    underline: bool,
}

struct Reader {
    p: Painter,
    fonts: Vec<Font>,
    pictures: HashMap<String, Vec<u8>>,
    /// Texts a sheet has for all its objects (`=Title`).
    shared: HashMap<String, String>,
    /// Pictures that are files of their own.
    apart: u64,
}

/// The place of an object.
fn at(p: &Props, x: &str, y: &str) -> Point {
    Point::new(p.whole(x), p.whole(y))
}

fn spot(p: &Props) -> Point {
    at(p, "LOCATION.X", "LOCATION.Y")
}

fn corner(p: &Props) -> Point {
    at(p, "CORNER.X", "CORNER.Y")
}

fn points(p: &Props) -> Vec<Point> {
    let n = p.int("LOCATIONCOUNT").clamp(0, 100_000);
    let mut all: Vec<Point> = (1..=n)
        .map(|i| at(p, &format!("X{i}"), &format!("Y{i}")))
        .collect();
    let more = p.int("EXTRALOCATIONCOUNT").clamp(0, 100_000);
    all.extend((n + 1..=n + more).map(|i| at(p, &format!("EX{i}"), &format!("EY{i}"))));
    all
}

fn width(p: &Props) -> f64 {
    match p.int("LINEWIDTH") {
        1 => 1.0,
        2 => 2.0,
        3 => 4.0,
        _ => 0.4,
    }
}

/// The marks and gaps of a line, in its widths.
fn dash(p: &Props) -> Option<&'static [f64]> {
    let kind = match p.int("LINESTYLEEXT") {
        0 => p.int("LINESTYLE"),
        n => n,
    };
    match kind {
        1 => Some(&[8.0, 5.0]),
        2 => Some(&[1.0, 4.0]),
        3 => Some(&[8.0, 4.0, 1.0, 4.0]),
        _ => None,
    }
}

/// A quarter turn counter-clockwise, `n` times.
fn way(n: i64) -> Vec2 {
    match n.rem_euclid(4) {
        0 => Vec2::new(1.0, 0.0),
        1 => Vec2::new(0.0, 1.0),
        2 => Vec2::new(-1.0, 0.0),
        _ => Vec2::new(0.0, -1.0),
    }
}

/// Where a text's point is in it, across and up: -1, 0, 1.
type Side = (i64, i64);

impl Reader {
    fn new(limits: Limits, sheet: &Props, pictures: &[u8]) -> Reader {
        let coat = |(place, name): (u32, &str)| {
            let coat = Coat {
                name: name.to_owned(),
                color: Color::Foreground,
                place,
                on: true,
                opacity: 1.0,
            };
            (place, coat)
        };
        let coats = [
            (PAPER, "Sheet"),
            (DRAWN, "Drawings"),
            (PARTS, "Parts"),
            (BLOCKS, "Sheet symbols and ports"),
            (WIRES, "Wires"),
            (NAMES, "Net names"),
        ];
        let n = sheet.int("FONTIDCOUNT").clamp(0, 10_000);
        let fonts = (1..=n)
            .map(|i| Font {
                family: sheet.text(&format!("FONTNAME{i}")).to_owned(),
                size: sheet.num(&format!("SIZE{i}")).unwrap_or(10.0),
                bold: sheet.yes(&format!("BOLD{i}")),
                italic: sheet.yes(&format!("ITALIC{i}")),
                underline: sheet.yes(&format!("UNDERLINE{i}")),
            })
            .collect();
        Reader {
            p: Painter::new(limits, coats.into_iter().map(coat).collect()),
            fonts,
            pictures: stored(pictures),
            shared: HashMap::new(),
            apart: 0,
        }
    }

    fn line(&mut self, layer: u32, color: Color, path: BezPath, width: f64) {
        self.dashed(layer, color, path, width, None);
    }

    fn dashed(
        &mut self,
        layer: u32,
        color: Color,
        path: BezPath,
        width: f64,
        dash: Option<&[f64]>,
    ) {
        let path = Affine::scale(UNIT) * path;
        self.p.line(layer, color, path, width * UNIT, dash);
    }

    fn fill(&mut self, layer: u32, color: Color, path: BezPath) {
        self.p.fill(layer, color, Affine::scale(UNIT) * path);
    }

    /// A closed shape: its inside where it has one, then its line.
    fn shape(&mut self, layer: u32, p: &Props, path: BezPath) {
        if p.yes("ISSOLID") {
            let inside = match (p.yes("TRANSPARENT"), colour(p.int("AREACOLOR"))) {
                (true, Color::Rgb(r, g, b)) => Color::Rgba(r, g, b, 128),
                (_, c) => c,
            };
            self.fill(layer, inside, path.clone());
        }
        let color = colour(p.int("COLOR"));
        self.dashed(layer, color, path, width(p), dash(p));
    }

    /// The font numbered `id`, or a sheet's usual one.
    fn face(&self, id: i64, bars: bool) -> Face {
        let i = usize::try_from(id.max(1) - 1).unwrap_or(0);
        let f = self.fonts.get(i).or(self.fonts.first());
        let f = f.cloned().unwrap_or_default();
        let size = if f.size > 0.0 { f.size } else { 10.0 };
        Face {
            // A font's size is that of its whole line.
            cap: size * 0.62 * UNIT,
            family: match f.family.is_empty() {
                true => Some("Times New Roman".into()),
                false => Some(f.family),
            },
            bold: f.bold,
            italic: f.italic,
            underline: f.underline,
            bars,
        }
    }

    /// `text` at `p`. What would stand on its head is read from the other side instead.
    fn write(&mut self, layer: u32, color: Color, text: &str, p: Point, how: How, face: &Face) {
        let mut turns = how.turns.rem_euclid(4);
        let (mut h, mut v) = how.side;
        if turns >= 2 {
            turns -= 2;
            (h, v) = (-h, -v);
        }
        let stand = Stand {
            to: place(Affine::scale(UNIT) * p, turns as f64 * 90.0),
            h: match h {
                -1 => HAlign::Left,
                0 => HAlign::Center,
                _ => HAlign::Right,
            },
            v: match v {
                -1 => VAlign::Bottom,
                0 => VAlign::Middle,
                _ => VAlign::Top,
            },
            wrap: how.wrap * UNIT,
        };
        self.p.text(layer, color, text, stand, face);
    }

    /// A text object: a label, a name, a parameter.
    fn label(&mut self, layer: u32, p: &Props, text: &str, bars: bool) {
        let n = p.int("JUSTIFICATION").clamp(0, 8);
        let mut side = (n % 3 - 1, n / 3 - 1);
        if p.yes("ISMIRRORED") {
            side.0 = -side.0;
        }
        let how = How {
            turns: p.int("ORIENTATION"),
            side,
            wrap: 0.0,
        };
        let face = self.face(p.int("FONTID"), bars);
        self.write(layer, colour(p.int("COLOR")), text, spot(p), how, &face);
        self.p.count("text");
    }

    fn pin(&mut self, p: &Props) {
        let bits = p.int("PINCONGLOMERATE");
        if bits & 4 != 0 {
            return;
        }
        let (from, turns) = (spot(p), bits & 3);
        let d = way(turns);
        let long = p.whole("PINLENGTH");
        let color = colour(p.int("COLOR"));
        let black = Color::Rgb(0, 0, 0);
        let mut near = from;
        if p.int("SYMBOL_OUTEREDGE") == 1 {
            // A small ring: what is there counts the other way round.
            let c = Circle::new(from + d * 3.0, 3.0);
            self.line(PARTS, color, c.to_path(TOLERANCE), 0.6);
            near = from + d * 6.0;
        }
        self.line(PARTS, color, through(&[near, from + d * long]), 1.0);
        if p.int("SYMBOL_INNEREDGE") == 3 {
            let n = Vec2::new(-d.y, d.x) * 4.0;
            let path = through(&[from + n, from - d * 6.0, from - n]);
            self.line(PARTS, color, path, 0.6);
        }
        // Names along an upright pin are read upwards.
        let ahead = turns == 0 || turns == 1;
        let upright = turns % 2;
        let own = |k: &str| match p.int(k) {
            0 => 1,
            n => n,
        };
        if bits & 8 != 0 {
            let how = How {
                turns: upright,
                side: (if ahead { 1 } else { -1 }, 0),
                wrap: 0.0,
            };
            let face = self.face(own("NAME_CUSTOMFONTID"), true);
            self.write(PARTS, black, p.text("NAME"), from - d * 7.0, how, &face);
        }
        if bits & 16 != 0 {
            let how = How {
                turns: upright,
                side: (if ahead { -1 } else { 1 }, -1),
                wrap: 0.0,
            };
            let face = self.face(own("DESIGNATOR_CUSTOMFONTID"), false);
            let up = Vec2::new(-(upright as f64), 1.0 - upright as f64) * 0.8;
            let on = from + d * 9.0 + up;
            self.write(PARTS, black, p.text("DESIGNATOR"), on, how, &face);
        }
        self.p.count("pin");
    }

    fn arc(p: &Props) -> BezPath {
        let r = p.whole("RADIUS").abs();
        let up = match p.get("SECONDARYRADIUS") {
            Some(_) => p.whole("SECONDARYRADIUS").abs(),
            None => r,
        };
        let from = p.num("STARTANGLE").unwrap_or(0.0);
        let to = p.num("ENDANGLE").unwrap_or(360.0);
        // Angles as seen from the centre; an ellipse counts its own way.
        let own = |deg: f64| {
            let (sin, cos) = deg.to_radians().sin_cos();
            (r * sin).atan2(up * cos)
        };
        let whole = std::f64::consts::TAU;
        let mut sweep = (own(to) - own(from)).rem_euclid(whole);
        if sweep < 1e-6 || (to - from).abs() >= 360.0 {
            sweep = whole;
        }
        Arc::new(spot(p), (r, up), own(from), sweep, 0.0).to_path(TOLERANCE)
    }

    /// Lines, shapes and pictures. `false`: it is something else.
    fn drawing(&mut self, layer: u32, kind: i64, p: &Props) -> bool {
        let color = colour(p.int("COLOR"));
        match kind {
            5 => {
                let q = points(p);
                let mut path = BezPath::new();
                if let Some(first) = q.first() {
                    path.move_to(*first);
                    for c in q[1..].chunks_exact(3) {
                        path.curve_to(c[0], c[1], c[2]);
                    }
                }
                self.dashed(layer, color, path, width(p), dash(p));
            }
            6 => {
                let q = points(p);
                self.dashed(layer, color, through(&q), width(p), dash(p));
                if let [first, second, ..] = q[..] {
                    self.end(layer, p, "STARTLINESHAPE", first, second);
                }
                if let [.., second, last] = q[..] {
                    self.end(layer, p, "ENDLINESHAPE", last, second);
                }
            }
            // A blanket, which gives rules to the nets below, is a polygon too.
            7 | 225 => self.shape(layer, p, polygon(&points(p))),
            8 => {
                let r = p.whole("RADIUS").abs();
                let up = match p.get("SECONDARYRADIUS") {
                    Some(_) => p.whole("SECONDARYRADIUS").abs(),
                    None => r,
                };
                let whole = std::f64::consts::TAU;
                let path = Arc::new(spot(p), (r, up), 0.0, whole, 0.0).to_path(TOLERANCE);
                self.shape(layer, p, path);
            }
            9 => {
                let mut path = Reader::arc(p);
                path.line_to(spot(p));
                path.close_path();
                self.shape(layer, p, path);
            }
            10 => {
                let r = Rect::from_points(spot(p), corner(p));
                let (rx, ry) = (p.whole("CORNERXRADIUS"), p.whole("CORNERYRADIUS"));
                let path = match rx > 0.0 && ry > 0.0 {
                    true => {
                        // Rounded evenly on a sheet drawn wider or higher.
                        let k = ry / rx;
                        let path = round_rect(r.width(), r.height() / k, rx);
                        let to = Affine::translate(r.center().to_vec2());
                        to * Affine::scale_non_uniform(1.0, k) * path
                    }
                    false => r.to_path(TOLERANCE),
                };
                self.shape(layer, p, path);
            }
            11 | 12 => self.dashed(layer, color, Reader::arc(p), width(p), dash(p)),
            13 => {
                let path = through(&[spot(p), corner(p)]);
                self.dashed(layer, color, path, width(p), dash(p));
            }
            // And a mask over what is not compiled a rectangle.
            14 | 211 => {
                let r = Rect::from_points(spot(p), corner(p));
                self.shape(layer, p, r.to_path(TOLERANCE));
            }
            28 | 209 => self.frame(layer, p),
            30 => self.picture(layer, p),
            _ => return false,
        }
        self.p.count("shape");
        true
    }

    /// What a line ends in at `a`, coming from `b`.
    fn end(&mut self, layer: u32, p: &Props, which: &str, a: Point, b: Point) {
        let kind = p.int(which);
        let d = b - a;
        if kind == 0 || d.hypot() < 1e-6 {
            return;
        }
        let size = [3.0, 5.0, 8.0, 12.0][p.int("LINESHAPESIZE").clamp(0, 3) as usize];
        let (d, n) = (
            d / d.hypot() * size,
            Vec2::new(-d.y, d.x) / d.hypot() * size,
        );
        let color = colour(p.int("COLOR"));
        let head = [a + d + n * 0.5, a, a + d - n * 0.5];
        match kind {
            1 => self.line(layer, color, through(&head), width(p)),
            2 => self.fill(layer, color, polygon(&head)),
            3 => {
                let tail = [a - d + n * 0.5, a, a - d - n * 0.5];
                self.line(layer, color, through(&tail), width(p));
            }
            4 => {
                let tail = [a + n * 0.5, a + d, a - n * 0.5, a - d * 0.4];
                self.fill(layer, color, polygon(&tail));
            }
            5 => self.fill(layer, color, Circle::new(a, size / 2.0).to_path(TOLERANCE)),
            _ => {
                let r = Rect::from_center_size(a, (size, size));
                self.fill(layer, color, r.to_path(TOLERANCE));
            }
        }
    }

    /// A box of text.
    fn frame(&mut self, layer: u32, p: &Props) {
        let r = Rect::from_points(spot(p), corner(p));
        if p.yes("ISSOLID") {
            let back = p.num("AREACOLOR").unwrap_or(16_777_215.0) as i64;
            self.fill(layer, colour(back), r.to_path(TOLERANCE));
        }
        if p.yes("SHOWBORDER") {
            let color = colour(p.int("COLOR"));
            self.line(layer, color, r.to_path(TOLERANCE), width(p));
        }
        let text = p.text("TEXT").replace("~1", "\n");
        let m = p.whole("TEXTMARGIN").clamp(0.0, r.width() / 4.0);
        let (x, h) = match p.int("ALIGNMENT") {
            0 => (r.center().x, 0),
            2 => (r.x1 - m, 1),
            _ => (r.x0 + m, -1),
        };
        let how = How {
            turns: 0,
            side: (h, 1),
            wrap: match p.yes("WORDWRAP") {
                true => r.width() - 2.0 * m,
                false => 0.0,
            },
        };
        let face = self.face(p.int("FONTID"), false);
        let color = colour(p.int("TEXTCOLOR"));
        // Letters are set by their capitals; accents and ideographs rise above.
        let top = r.y1 - m - face.cap / UNIT * 0.35;
        self.write(layer, color, &text, Point::new(x, top), how, &face);
    }

    fn picture(&mut self, layer: u32, p: &Props) {
        let r = Rect::from_points(spot(p), corner(p));
        let path = r.to_path(TOLERANCE);
        let name = p.text("FILENAME").to_lowercase();
        let short = name.rsplit(['\\', '/']).next().unwrap_or_default();
        let held = self
            .pictures
            .get(&name)
            .or_else(|| self.pictures.get(short));
        let Some(data) = held.filter(|_| p.yes("EMBEDIMAGE")).cloned() else {
            self.apart += 1;
            return self.line(layer, Color::Rgb(128, 128, 128), path, 0.4);
        };
        let to = Affine::scale(UNIT) * Affine::new([r.width(), 0.0, 0.0, -r.height(), r.x0, r.y1]);
        let shape = Shape::Picture {
            path: Affine::scale(UNIT) * path,
            picture: std::sync::Arc::new(Picture::embedded(data)),
            to,
            opacity: 255,
        };
        self.p.put(layer, Color::Foreground, shape);
        if p.yes("ISSOLID") {
            let color = colour(p.int("COLOR"));
            self.line(layer, color, r.to_path(TOLERANCE), width(p));
        }
    }

    /// The sign of a supply or of ground and the name of its net.
    fn power(&mut self, p: &Props) {
        let color = colour(p.int("COLOR"));
        let (o, turns) = (spot(p), p.int("ORIENTATION").rem_euclid(4));
        let d = way(turns);
        let n = Vec2::new(-d.y, d.x);
        let on = |along: f64, across: f64| o + d * along + n * across;
        let mut draw = |all: &[&[(f64, f64)]]| {
            for one in all {
                let q: Vec<Point> = one.iter().map(|(a, b)| on(*a, *b)).collect();
                self.line(WIRES, color, through(&q), 1.0);
            }
        };
        let stem: &[(f64, f64)] = &[(0.0, 0.0), (10.0, 0.0)];
        let mut far = 10.0;
        if p.yes("ISCROSSSHEETCONNECTOR") {
            draw(&[
                &[(5.0, 5.0), (0.0, 0.0), (5.0, -5.0)],
                &[(10.0, 5.0), (5.0, 0.0), (10.0, -5.0)],
            ]);
        } else {
            match p.int("STYLE") {
                0 => {
                    draw(&[&[(0.0, 0.0), (4.0, 0.0)]]);
                    let ring = Circle::new(on(7.0, 0.0), 3.0).to_path(TOLERANCE);
                    self.line(WIRES, color, ring, 1.0);
                }
                1 | 7 => draw(&[
                    &[(0.0, 0.0), (5.0, 0.0)],
                    &[(5.0, 2.5), (10.0, 0.0), (5.0, -2.5), (5.0, 2.5)],
                ]),
                3 => {
                    draw(&[&[(0.0, 0.0), (6.0, 0.0)]]);
                    let mut path = BezPath::new();
                    path.move_to(on(8.0, -5.0));
                    path.curve_to(on(2.0, -2.0), on(12.0, 2.0), on(6.0, 5.0));
                    self.line(WIRES, color, path, 1.0);
                }
                4 | 8 => {
                    draw(&[
                        stem,
                        &[(10.0, 10.0), (10.0, -10.0)],
                        &[(13.0, 7.0), (13.0, -7.0)],
                        &[(16.0, 4.0), (16.0, -4.0)],
                        &[(19.0, 1.0), (19.0, -1.0)],
                    ]);
                    far = 19.0;
                }
                5 => {
                    draw(&[
                        stem,
                        &[(10.0, 10.0), (20.0, 0.0), (10.0, -10.0), (10.0, 10.0)],
                    ]);
                    far = 20.0;
                }
                6 | 9 => {
                    draw(&[
                        stem,
                        &[(20.0, 15.0), (10.0, 10.0), (10.0, -10.0), (20.0, -5.0)],
                        &[(10.0, 0.0), (20.0, 5.0)],
                    ]);
                    far = 20.0;
                }
                _ => draw(&[stem, &[(10.0, 5.0), (10.0, -5.0)]]),
            }
        }
        if p.yes("SHOWNETNAME") {
            let face = self.face(p.int("FONTID"), true);
            // Beyond the sign, always level.
            let side = match turns {
                0 => (-1, 0),
                1 => (0, -1),
                2 => (1, 0),
                _ => (0, 1),
            };
            let how = How {
                turns: 0,
                side,
                wrap: 0.0,
            };
            let to = on(far + 2.0, 0.0);
            self.write(NAMES, color, p.text("TEXT"), to, how, &face);
        }
        self.p.count("power");
    }

    /// The way out to another sheet: a name in a box with points.
    fn port(&mut self, p: &Props) {
        let o = spot(p);
        let long = p.whole("WIDTH").max(1.0);
        let high = match p.whole("HEIGHT") {
            h if h > 0.0 => h,
            _ => 10.0,
        };
        let style = p.int("STYLE");
        let upright = style >= 4;
        let (first, last) = match (style % 4, p.int("IOTYPE")) {
            // Older files say so here, newer ones by which way the signal goes.
            (3, 0) => (false, true),
            (s, _) => (s & 1 != 0, s & 2 != 0),
        };
        let (h, tip) = (high / 2.0, (high / 2.0).min(long / 2.0));
        let mut q = vec![Point::new(if first { tip } else { 0.0 }, h)];
        q.push(Point::new(if last { long - tip } else { long }, h));
        if last {
            q.push(Point::new(long, 0.0));
        }
        q.push(Point::new(if last { long - tip } else { long }, -h));
        q.push(Point::new(if first { tip } else { 0.0 }, -h));
        if first {
            q.push(Point::new(0.0, 0.0));
        }
        let turn = if upright { 90.0 } else { 0.0 };
        let to = place(o, turn);
        let path = to * polygon(&q);
        self.fill(BLOCKS, colour(p.int("AREACOLOR")), path.clone());
        self.line(BLOCKS, colour(p.int("COLOR")), path, 0.6);
        let (x, side) = match p.int("ALIGNMENT") {
            1 => (long - tip - 1.0, 1),
            2 => (tip + 1.0, -1),
            _ => (long / 2.0, 0),
        };
        let how = How {
            turns: i64::from(upright),
            side: (side, 0),
            wrap: 0.0,
        };
        let name = match p.text("NAME") {
            "" => p.text("TEXT"),
            s => s,
        };
        let face = self.face(p.int("FONTID"), true);
        let color = colour(p.int("TEXTCOLOR"));
        self.write(BLOCKS, color, name, to * Point::new(x, 0.0), how, &face);
        self.p.count("port");
    }

    /// A box that stands for another sheet (or gathers the wires of a harness).
    fn block(&mut self, p: &Props) {
        let o = spot(p);
        let (w, h) = (p.whole("XSIZE"), p.whole("YSIZE"));
        let r = Rect::from_points(o, Point::new(o.x + w, o.y - h));
        self.shape(BLOCKS, p, r.to_path(TOLERANCE));
        self.p.count("sheet symbol");
    }

    /// Where a wire goes into such a box.
    fn entry(&mut self, p: &Props, block: &Props) {
        let o = spot(block);
        let (w, h) = (block.whole("XSIZE"), block.whole("YSIZE"));
        let part = p.num("DISTANCEFROMTOP_FRAC1").unwrap_or(0.0);
        let down = p.num("DISTANCEFROMTOP").unwrap_or(0.0) * 10.0 + part / 100_000.0;
        let side = p.int("SIDE");
        // On the edge, and the way inwards from it.
        let (on, inwards) = match side {
            1 => (Point::new(o.x + w, o.y - down), 2),
            2 => (Point::new(o.x + down, o.y), 3),
            3 => (Point::new(o.x + down, o.y - h), 1),
            _ => (Point::new(o.x, o.y - down), 0),
        };
        let (long, half) = (12.0, 4.0);
        let (outer, inner) = match p.int("IOTYPE") {
            1 => (true, false),
            2 => (false, true),
            3 => (true, true),
            _ => (false, false),
        };
        let mut q = vec![Point::new(if outer { half } else { 0.0 }, half)];
        q.push(Point::new(if inner { long - half } else { long }, half));
        if inner {
            q.push(Point::new(long, 0.0));
        }
        q.push(Point::new(if inner { long - half } else { long }, -half));
        q.push(Point::new(if outer { half } else { 0.0 }, -half));
        if outer {
            q.push(Point::new(0.0, 0.0));
        }
        let to = place(on, inwards as f64 * 90.0);
        let path = to * polygon(&q);
        self.fill(BLOCKS, colour(p.int("AREACOLOR")), path.clone());
        self.line(BLOCKS, colour(p.int("COLOR")), path, 0.5);
        let how = How {
            turns: inwards,
            side: (-1, 0),
            wrap: 0.0,
        };
        let face = self.face(p.int("TEXTFONTID"), true);
        let color = colour(p.int("TEXTCOLOR"));
        let beyond = to * Point::new(long + 2.0, 0.0);
        self.write(BLOCKS, color, p.text("NAME"), beyond, how, &face);
    }

    /// A cross where nothing is to be connected, and the marks put on wires.
    fn mark(&mut self, kind: i64, p: &Props) {
        let (o, color) = (spot(p), colour(p.int("COLOR")));
        if kind == 22 {
            for (x, y) in [(4.0, 4.0), (4.0, -4.0)] {
                let v = Vec2::new(x, y);
                self.line(WIRES, color, through(&[o - v, o + v]), 0.6);
            }
            return;
        }
        let d = way(p.int("ORIENTATION"));
        let ring = Circle::new(o + d * 14.0, 4.0);
        self.line(WIRES, color, through(&[o, o + d * 10.0]), 0.6);
        self.line(WIRES, color, ring.to_path(TOLERANCE), 0.6);
        let how = How {
            turns: 0,
            side: (-1, 0),
            wrap: 0.0,
        };
        let face = self.face(1, false);
        let at = o + d * 14.0 + Vec2::new(6.0, 0.0);
        self.write(NAMES, color, p.text("NAME"), at, how, &face);
    }

    /// Dots where three or more ends meet, or an end meets the middle of a wire. The file
    /// keeps only those put there by hand.
    fn joints(&mut self, wires: &[(Vec<Point>, Color)], pins: &[Point]) {
        let key = |p: &Point| ((p.x * 100.0).round() as i64, (p.y * 100.0).round() as i64);
        let mut ends: HashMap<(i64, i64), (u32, Point, Color)> = HashMap::new();
        let mut parts: Vec<(Point, Point)> = Vec::new();
        for (q, color) in wires {
            let (Some(a), Some(b)) = (q.first(), q.last()) else {
                continue;
            };
            for p in [a, b] {
                ends.entry(key(p)).or_insert((0, *p, *color)).0 += 1;
            }
            // A corner of a wire counts as two ends that meet.
            for p in q.iter().skip(1).take(q.len().saturating_sub(2)) {
                ends.entry(key(p)).or_insert((0, *p, *color)).0 += 2;
            }
            parts.extend(q.array_windows::<2>().map(|w| (w[0], w[1])));
        }
        for p in pins {
            if let Some(e) = ends.get_mut(&key(p)) {
                e.0 += 1;
            }
        }
        if ends.len().saturating_mul(parts.len()) > 400_000_000 {
            return;
        }
        let inside = |p: Point, a: Point, b: Point| {
            let (d, e) = (b - a, p - a);
            let long = d.hypot();
            let t = e.dot(d) / long.max(1e-9);
            d.cross(e).abs() <= 0.01 * long && t > 0.01 && t < long - 0.01
        };
        let mut dots: Vec<(Point, Color)> = Vec::new();
        for (n, p, color) in ends.values() {
            if *n >= 3 || parts.iter().any(|(a, b)| inside(*p, *a, *b)) {
                dots.push((*p, *color));
            }
        }
        for p in pins.iter().filter(|p| !ends.contains_key(&key(p))) {
            if parts.iter().any(|(a, b)| inside(*p, *a, *b)) {
                dots.push((*p, colour(0x80_0000)));
            }
        }
        dots.sort_by_key(|(p, _)| key(p));
        for (p, color) in dots {
            self.fill(WIRES, color, Circle::new(p, 2.0).to_path(TOLERANCE));
        }
    }

    /// What `text` says: `=Name` stands for a value of the part or the sheet.
    fn said(&self, text: &str, own: &HashMap<String, String>) -> String {
        let mut now = text.to_owned();
        for _ in 0..4 {
            let Some(name) = now.strip_prefix('=') else {
                break;
            };
            let name = name.trim().trim_matches('\'').to_lowercase();
            match own.get(&name).or_else(|| self.shared.get(&name)) {
                Some(v) if *v != now => now.clone_from(v),
                _ => break,
            }
        }
        now
    }
}

/// How a text runs.
#[derive(Clone, Copy)]
struct How {
    turns: i64,
    side: Side,
    wrap: f64,
}

/// The pictures of a file by their names: after a first record a name, a length and the
/// deflated bytes each.
fn stored(d: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut out = HashMap::new();
    let mut at = 0;
    let mut left = MAX_PICTURE;
    while let Some((kind, b)) = framed(d, &mut at) {
        if kind != 1 || b.first() != Some(&0xd0) || b.len() < 6 {
            continue;
        }
        let n = usize::from(b[1]);
        let Some(packed) = b.get(2 + n + 4..) else {
            continue;
        };
        let mut data = Vec::new();
        let read = flate2::read::ZlibDecoder::new(packed)
            .take(left)
            .read_to_end(&mut data);
        if read.is_err() && data.is_empty() {
            continue;
        }
        left -= data.len() as u64;
        let name = words(&b[2..2 + n]).to_lowercase();
        let short = name.rsplit(['\\', '/']).next().unwrap_or_default();
        out.insert(short.to_owned(), data.clone());
        out.insert(name, data);
    }
    out
}

/// The sheet's size and how many zones its border has.
fn size(p: &Props) -> (f64, f64, u32, u32) {
    const ALL: [(f64, f64); 18] = [
        (1150.0, 760.0),
        (1550.0, 1110.0),
        (2230.0, 1570.0),
        (3150.0, 2230.0),
        (4460.0, 3150.0),
        (950.0, 750.0),
        (1500.0, 950.0),
        (2000.0, 1500.0),
        (3200.0, 2000.0),
        (4200.0, 3200.0),
        (1100.0, 850.0),
        (1400.0, 850.0),
        (1700.0, 1100.0),
        (990.0, 790.0),
        (1540.0, 990.0),
        (2060.0, 1560.0),
        (3260.0, 2060.0),
        (4280.0, 3280.0),
    ];
    let zones = |w: f64| match w {
        w if w < 1200.0 => 4,
        w if w < 2070.0 => 6,
        _ => 8,
    };
    if p.yes("USECUSTOMSHEET") {
        let (w, h) = (p.whole("CUSTOMX"), p.whole("CUSTOMY"));
        if w > 0.0 && h > 0.0 {
            let own = |k: &str, else_: u32| match p.int(k) {
                n @ 1..=100 => n as u32,
                _ => else_,
            };
            return (w, h, own("CUSTOMXZONES", zones(w)), own("CUSTOMYZONES", 4));
        }
    }
    let style = p.int("SHEETSTYLE").clamp(0, 17) as usize;
    let (w, h) = ALL[style];
    match p.int("WORKSPACEORIENTATION") {
        1 => (h, w, 4, zones(w)),
        _ => (w, h, zones(w), 4),
    }
}

impl Reader {
    /// The paper with its border and title block.
    fn paper(&mut self, p: &Props) {
        let (w, h, across, down) = size(p);
        let back = p.num("AREACOLOR").unwrap_or(16_777_215.0) as i64;
        let black = colour(p.int("COLOR"));
        let whole = Rect::new(0.0, 0.0, w, h);
        self.fill(PAPER, colour(back), whole.to_path(TOLERANCE));
        self.line(PAPER, black, whole.to_path(TOLERANCE), 0.6);
        if !p.yes("BORDERON") && p.get("BORDERON").is_some() {
            return;
        }
        let m = match p.num("CUSTOMMARGINWIDTH") {
            Some(m) if p.yes("USECUSTOMSHEET") && m > 0.0 => m,
            _ => 20.0,
        };
        let inner = whole.inset(-m);
        self.line(PAPER, black, inner.to_path(TOLERANCE), 0.6);
        let face = self.face(1, false);
        let level = How {
            turns: 0,
            side: (0, 0),
            wrap: 0.0,
        };
        for i in 0..across {
            let step = w / f64::from(across);
            let x = step * f64::from(i);
            for (a, b) in [(0.0, m), (h - m, h)] {
                if i > 0 {
                    let path = through(&[Point::new(x, a), Point::new(x, b)]);
                    self.line(PAPER, black, path, 0.6);
                }
                let at = Point::new(x + step / 2.0, (a + b) / 2.0);
                self.write(PAPER, black, &(i + 1).to_string(), at, level, &face);
            }
        }
        for i in 0..down {
            let step = h / f64::from(down);
            let y = h - step * f64::from(i);
            let name = match i {
                0..=25 => char::from(b'A' + i as u8).to_string(),
                _ => (i + 1).to_string(),
            };
            for (a, b) in [(0.0, m), (w - m, w)] {
                if i > 0 {
                    let path = through(&[Point::new(a, y), Point::new(b, y)]);
                    self.line(PAPER, black, path, 0.6);
                }
                let at = Point::new((a + b) / 2.0, y - step / 2.0);
                self.write(PAPER, black, &name, at, level, &face);
            }
        }
        if p.yes("TITLEBLOCKON") {
            self.title(Point::new(inner.x1, inner.y0), black, &face);
        }
    }

    /// Altium's own title block, its lower right corner at `o`.
    fn title(&mut self, o: Point, black: Color, face: &Face) {
        let on = |x: f64, y: f64| Point::new(o.x - x, o.y + y);
        for (a, b) in [
            ((350.0, 0.0), (350.0, 80.0)),
            ((350.0, 80.0), (0.0, 80.0)),
            ((350.0, 50.0), (0.0, 50.0)),
            ((350.0, 20.0), (0.0, 20.0)),
            ((350.0, 10.0), (0.0, 10.0)),
            ((300.0, 50.0), (300.0, 20.0)),
            ((100.0, 50.0), (100.0, 20.0)),
            ((150.0, 20.0), (150.0, 0.0)),
        ] {
            let path = through(&[on(a.0, a.1), on(b.0, b.1)]);
            self.line(PAPER, black, path, 0.6);
        }
        let small = Face {
            cap: 5.0 * UNIT,
            ..face.clone()
        };
        let how = How {
            turns: 0,
            side: (-1, 1),
            wrap: 0.0,
        };
        for (x, y, head, key, off) in [
            (345.0, 77.0, "Title", "title", (0.0, 14.0)),
            (345.0, 47.0, "Size", "", (0.0, 0.0)),
            (295.0, 47.0, "Number", "documentnumber", (0.0, 14.0)),
            (95.0, 47.0, "Revision", "revision", (0.0, 14.0)),
            (345.0, 18.0, "Date:", "date", (30.0, 0.0)),
            (145.0, 18.0, "Sheet", "sheetnumber", (30.0, 0.0)),
            (345.0, 8.0, "File:", "documentname", (30.0, 0.0)),
            (145.0, 8.0, "Drawn By:", "drawnby", (45.0, 0.0)),
        ] {
            self.write(PAPER, black, head, on(x, y), how, &small);
            let value = self.shared.get(key).filter(|v| *v != "*").cloned();
            if let Some(v) = value {
                let at = on(x - off.0, y - off.1);
                self.write(PAPER, black, &v, at, how, &small);
            }
        }
    }

    /// The objects of a sheet or of a symbol: `all[0]` is the sheet or the symbol itself.
    /// Of a symbol in parts, part `only`.
    fn objects(&mut self, all: &[Props], only: Option<i64>) -> Facts {
        let mut facts = Facts::default();
        let owner = |p: &Props| usize::try_from(p.int("OWNERINDEX")).ok();
        // What a part says of itself, for texts that name it.
        let mut said: HashMap<usize, HashMap<String, String>> = HashMap::new();
        for p in all.iter().filter(|p| p.int("RECORD") == 41) {
            let (name, value) = (p.text("NAME").to_lowercase(), p.text("TEXT").to_owned());
            said.entry(owner(p).unwrap_or(0))
                .or_default()
                .insert(name, value);
        }
        if only.is_none() {
            self.shared = said.get(&0).cloned().unwrap_or_default();
        }
        let none = HashMap::new();
        let mut wires: Vec<(Vec<Point>, Color)> = Vec::new();
        let mut pins: Vec<Point> = Vec::new();
        let mut unknown = 0u64;
        for p in all {
            if self.p.full() {
                break;
            }
            let kind = p.int("RECORD");
            let of = owner(p).unwrap_or(0);
            let holder = all.get(of);
            let part = holder.filter(|h| h.int("RECORD") == 1);
            if let Some(h) = part {
                // Another part of the symbol, or another way to draw it.
                let mine = p.int("OWNERPARTID");
                let shown = only.unwrap_or_else(|| h.int("CURRENTPARTID"));
                let mode = h.int("DISPLAYMODE");
                if mine > 0 && mine != shown || p.int("OWNERPARTDISPLAYMODE") != mode {
                    continue;
                }
            }
            if p.yes("ISHIDDEN") {
                continue;
            }
            let own = said.get(&of).unwrap_or(&none);
            let layer = match part {
                Some(_) => PARTS,
                None => DRAWN,
            };
            match kind {
                1 => facts.parts += 1,
                2 => {
                    self.pin(p);
                    let d = way(p.int("PINCONGLOMERATE") & 3);
                    pins.push(spot(p) + d * p.whole("PINLENGTH"));
                }
                4 | 226 => {
                    let text = self.said(p.text("TEXT"), own);
                    self.label(layer, p, &text, false);
                }
                41 => {
                    if p.get("LOCATION.X").is_none() && p.get("LOCATION.Y").is_none() {
                        continue;
                    }
                    let mut text = self.said(p.text("TEXT"), own);
                    if p.yes("SHOWNAME") {
                        text = format!("{}: {text}", p.text("NAME"));
                    }
                    self.label(layer, p, &text, false);
                }
                34 => {
                    let mut text = p.text("TEXT").to_owned();
                    let several = part.map_or(0, |h| h.int("PARTCOUNT") - 1);
                    if several > 1 {
                        let shown = part.map_or(1, |h| h.int("CURRENTPARTID"));
                        text.push_str(&letter(only.unwrap_or(shown)));
                    }
                    self.label(layer, p, &text, false);
                }
                32 | 33 | 217 => self.label(BLOCKS, p, p.text("TEXT"), false),
                25 => {
                    self.label(NAMES, p, p.text("TEXT"), true);
                    facts.nets.insert(p.text("TEXT").to_owned());
                }
                15 | 215 => self.block(p),
                16 | 216 => {
                    if let Some(h) = holder {
                        self.entry(p, h);
                    }
                }
                17 => {
                    self.power(p);
                    facts.nets.insert(p.text("TEXT").to_owned());
                }
                18 => self.port(p),
                22 | 43 => self.mark(kind, p),
                26 | 218 => {
                    let wide = width(p).max(2.0);
                    self.line(WIRES, colour(p.int("COLOR")), through(&points(p)), wide);
                }
                27 => {
                    let (q, color) = (points(p), colour(p.int("COLOR")));
                    let wide = width(p).max(0.6);
                    self.dashed(WIRES, color, through(&q), wide, dash(p));
                    self.p.count("wire");
                    wires.push((q, color));
                }
                29 => {
                    let dot = Circle::new(spot(p), 2.0).to_path(TOLERANCE);
                    self.fill(WIRES, colour(p.int("COLOR")), dot);
                }
                37 => {
                    let path = through(&[spot(p), corner(p)]);
                    self.line(WIRES, colour(p.int("COLOR")), path, 0.6);
                }
                // The sheet, its template, and what is only said of a part.
                0 | 31 | 39 | 40 | 42 | 44..=48 => {}
                _ => unknown += u64::from(!self.drawing(layer, kind, p)),
            }
        }
        self.joints(&wires, &pins);
        if unknown > 0 {
            self.p
                .warn(format!("{unknown} objects of other kinds are not drawn"));
        }
        facts.wires += wires.len() as u64;
        facts
    }

    fn told(&mut self) {
        if self.apart > 0 {
            let n = self.apart;
            self.p.warn(format!("{n} images are drawn as their frames"));
        }
    }
}

#[derive(Default)]
struct Facts {
    parts: u64,
    wires: u64,
    nets: std::collections::HashSet<String>,
}

/// The letters of a part of a symbol: A, B … Z, AA …
fn letter(mut n: i64) -> String {
    let mut out = String::new();
    while n > 0 && out.len() < 4 {
        out.insert(0, char::from(b'A' + ((n - 1) % 26) as u8));
        n = (n - 1) / 26;
    }
    out
}

/// One sheet: its records (a header first), those of the second stream (which count anew),
/// and the pictures.
pub(super) fn schematic(
    mut main: Vec<Props>,
    mut more: Vec<Props>,
    pictures: &[u8],
    limits: Limits,
) -> Result<VectorScene, Error> {
    let header = |all: &mut Vec<Props>| {
        if all.first().is_some_and(|p| p.get("HEADER").is_some()) {
            all.remove(0);
        }
    };
    header(&mut main);
    header(&mut more);
    let Some(sheet) = main.first() else {
        return Err(Error::Truncated("a schematic without records".into()));
    };
    let mut r = Reader::new(limits, sheet, pictures);
    // The sheet's own values first: the title block and the drawing name them.
    for p in &main {
        if p.int("RECORD") == 41 && p.int("OWNERINDEX") == 0 {
            let name = p.text("NAME").to_lowercase();
            r.shared.insert(name, p.text("TEXT").to_owned());
        }
    }
    if sheet.int("RECORD") == 31 {
        let sheet = sheet.clone();
        r.paper(&sheet);
    }
    let mut facts = r.objects(&main, None);
    if !more.is_empty() {
        // Counted from the start of their own stream.
        let shared = r.shared.clone();
        facts.wires += r.objects(&more, None).wires;
        r.shared = shared;
    }
    r.told();
    let get = |k: &str| r.shared.get(k).filter(|v| *v != "*" && !v.is_empty());
    let info = PcbInfo {
        kind: PcbKind::KicadSchematic,
        generator: Some("Altium Designer".into()),
        project: get("title").cloned(),
        revision: get("revision").cloned(),
        date: get("date").cloned(),
        sheets: 1,
        components: facts.parts,
        nets: facts.nets.len() as u64,
        tracks: facts.wires,
        ..PcbInfo::default()
    };
    let page = r.p.page("Schematic");
    Ok(r.p.scene(vec![page], SheetKind::Layout, info))
}

/// A library: every symbol on a page, one for each part it has.
pub(super) fn symbols(
    head: &Props,
    all: Vec<Vec<Props>>,
    pictures: &[u8],
    limits: Limits,
) -> Result<VectorScene, Error> {
    let mut r = Reader::new(limits, head, pictures);
    let mut pages = Vec::new();
    let mut count = 0;
    'symbols: for list in &all {
        let Some(own) = list.first().filter(|p| p.int("RECORD") == 1) else {
            continue;
        };
        count += 1;
        let name = own.text("LIBREFERENCE");
        let several = (own.int("PARTCOUNT") - 1).clamp(1, 1000);
        for part in 1..=several {
            if pages.len() >= limits.sheets {
                r.p.warn("too many symbols: the rest is left out");
                break 'symbols;
            }
            r.objects(list, Some(part));
            let title = match several {
                1 => name.to_owned(),
                _ => format!("{name} {}", letter(part)),
            };
            let mut page = r.p.page(&title);
            // The paper Altium shows them on: their colours are meant for it.
            if let Some(b) = page.bounds {
                let m = (b.width().max(b.height()) * 0.1).max(2.0);
                let paper = b.inset(m);
                r.p.fill(PAPER, colour(0xf8_fcff), paper.to_path(TOLERANCE));
                let mut under = r.p.page("");
                under.items.append(&mut page.items);
                page.items = under.items;
                page.bounds = Some(paper);
            }
            pages.push(page);
        }
    }
    if pages.is_empty() {
        return Err(Error::Unsupported("a library without symbols".into()));
    }
    r.told();
    let info = PcbInfo {
        kind: PcbKind::KicadSchematic,
        generator: Some("Altium Designer".into()),
        sheets: pages.len() as u32,
        components: count,
        ..PcbInfo::default()
    };
    Ok(crate::library::roomy(r.p.scene(
        pages,
        SheetKind::Layout,
        info,
    )))
}
