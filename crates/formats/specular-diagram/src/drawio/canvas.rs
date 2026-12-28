//! What draw.io's stencils and shape scripts draw on: a path, a pen and a brush.

use std::cell::Cell;

use specular_drawpage::kurbo::{Arc, Cap, Ellipse, Join, RoundedRect, Stroke, SvgArc};
use specular_drawpage::{
    Affine, BezPath, HAlign, Op, Paint, Point, Rect, Rgba, Shape, TextBlock, VAlign,
};

use super::{BLACK, rich, shaded};
use crate::faded;

/// Coordinates beyond this are nonsense, and arcs of such a size take ever more curves.
const FAR: f64 = 1e6;

fn tame(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-FAR, FAR)
    } else {
        0.0
    }
}

fn near(p: Point) -> Point {
    Point::new(tame(p.x), tame(p.y))
}

fn boxed(r: Rect) -> Rect {
    Rect::new(tame(r.x0), tame(r.y0), tame(r.x1), tame(r.y1))
}

/// What all shapes of a file together may take.
pub(super) struct Room {
    /// Elements of paths in what is drawn.
    pub elements: Cell<usize>,
    /// Bytes of the stencils it brings along, unpacked.
    pub bytes: Cell<usize>,
}

impl Room {
    pub fn new() -> Room {
        Room {
            elements: Cell::new(specular_drawpage::MAX_PATH_ELEMENTS),
            bytes: Cell::new(64 << 20),
        }
    }

    pub fn spend(of: &Cell<usize>, n: usize) -> bool {
        let left = of.get().checked_sub(n);
        of.set(left.unwrap_or(0));
        left.is_some()
    }
}

/// How the next thing is drawn.
#[derive(Clone)]
pub(super) struct Pen {
    pub fill: Option<Rgba>,
    /// The colour the fill runs to, and which way.
    pub gradient: Option<(Rgba, String)>,
    pub stroke: Option<Rgba>,
    pub width: f64,
    pub dashed: bool,
    /// In widths of the line, unless `fixed`.
    pub dashes: Vec<f64>,
    pub fixed: bool,
    pub join: Join,
    pub cap: Cap,
    pub miter: f64,
    pub alpha: f64,
    pub fill_alpha: f64,
    pub stroke_alpha: f64,
    pub ink: Option<Rgba>,
    pub size: f64,
}

pub(super) struct Canvas<'a> {
    /// From the shape's box to the page.
    pub into: Affine,
    pub pen: Pen,
    pub shadow: bool,
    saved: Vec<Pen>,
    path: BezPath,
    /// Where the last step on the path went.
    here: Option<Point>,
    closed: bool,
    pub ops: Vec<Op>,
    room: &'a Room,
    /// There was no room for some of it.
    pub full: bool,
    /// A part it asked the libraries for is not in them.
    pub missed: bool,
}

impl<'a> Canvas<'a> {
    pub fn new(into: Affine, pen: Pen, shadow: bool, room: &'a Room) -> Canvas<'a> {
        Canvas {
            into,
            pen,
            shadow,
            saved: Vec::new(),
            path: BezPath::new(),
            here: None,
            closed: false,
            ops: Vec::new(),
            room,
            full: false,
            missed: false,
        }
    }

    pub fn save(&mut self) {
        if self.saved.len() < 64 {
            self.saved.push(self.pen.clone());
        }
    }

    pub fn restore(&mut self) {
        if let Some(p) = self.saved.pop() {
            self.pen = p;
        }
    }

    /// Starts over with `path`.
    fn begin_with(&mut self, path: BezPath) {
        self.here = path.elements().iter().rev().find_map(|e| e.end_point());
        self.closed = false;
        self.path = path;
    }

    pub fn begin(&mut self) {
        self.begin_with(BezPath::new());
    }

    /// Goes on to `p`; returns where from, if there is a path yet.
    fn go(&mut self, p: Point) -> Option<Point> {
        self.closed = false;
        self.here.replace(p)
    }

    pub fn move_to(&mut self, p: Point) {
        let p = near(p);
        self.go(p);
        self.path.move_to(p);
    }

    pub fn line_to(&mut self, p: Point) {
        let p = near(p);
        match self.go(p) {
            Some(_) => self.path.line_to(p),
            None => self.path.move_to(p),
        }
    }

    pub fn quad_to(&mut self, a: Point, p: Point) {
        let p = near(p);
        match self.go(p) {
            Some(_) => self.path.quad_to(near(a), p),
            None => self.path.move_to(p),
        }
    }

    pub fn curve_to(&mut self, a: Point, b: Point, p: Point) {
        let p = near(p);
        match self.go(p) {
            Some(_) => self.path.curve_to(near(a), near(b), p),
            None => self.path.move_to(p),
        }
    }

    /// An arc as SVG has them.
    pub fn arc_to(
        &mut self,
        radii: (f64, f64),
        turn: f64,
        large_arc: bool,
        sweep: bool,
        to: Point,
    ) {
        let to = near(to);
        let Some(from) = self.go(to) else {
            return self.path.move_to(to);
        };
        let arc = SvgArc {
            from,
            to,
            radii: (tame(radii.0), tame(radii.1)).into(),
            x_rotation: tame(turn).to_radians(),
            large_arc,
            sweep,
        };
        match Arc::from_svg_arc(&arc) {
            Some(a) => self.path.extend(a.append_iter(0.05)),
            None => self.path.line_to(to),
        }
    }

    pub fn close(&mut self) {
        if self.here.is_some() && !self.closed {
            self.path.close_path();
            self.closed = true;
        }
    }

    pub fn rect(&mut self, r: Rect) {
        self.begin_with(boxed(r).to_path(0.05));
    }

    pub fn round_rect(&mut self, r: Rect, by: f64) {
        self.begin_with(RoundedRect::from_rect(boxed(r), tame(by)).to_path(0.05));
    }

    pub fn ellipse(&mut self, r: Rect) {
        self.begin_with(Ellipse::from_rect(boxed(r)).to_path(0.05));
    }

    pub fn paint(&mut self, fill: bool, stroke: bool) {
        let n = self.path.elements().len();
        if n == 0 || self.full {
            return;
        }
        let pen = &self.pen;
        let ground = usize::from(fill && pen.fill.is_some());
        let copies = ground * (1 + usize::from(self.shadow)) + usize::from(stroke);
        // Each thing drawn costs a little, besides its path.
        if !Room::spend(&self.room.elements, (n + 4) * copies) {
            self.full = true;
            return;
        }
        let path = self.into * self.path.clone();
        if let Some(c) = pen.fill.filter(|_| fill) {
            let alpha = pen.alpha * pen.fill_alpha;
            let paint = match &pen.gradient {
                Some((to, way)) => shaded(
                    self.path.bounding_box(),
                    self.into,
                    way,
                    faded(c, alpha),
                    faded(*to, alpha),
                ),
                None => Paint::Solid(faded(c, alpha)),
            };
            if self.shadow && c[3] > 0 {
                self.ops.push(Op::Fill {
                    path: Affine::translate((2.0, 3.0)) * path.clone(),
                    even_odd: false,
                    paint: Paint::Solid(faded([128, 128, 128, 255], 0.5 * alpha)),
                });
            }
            self.ops.push(Op::Fill {
                path: path.clone(),
                even_odd: false,
                paint,
            });
        }
        if let Some(c) = pen.stroke.filter(|_| stroke && pen.width > 0.0) {
            let mut stroke = Stroke::new(pen.width)
                .with_join(pen.join)
                .with_caps(pen.cap)
                .with_miter_limit(pen.miter);
            let k = if pen.fixed { 1.0 } else { pen.width };
            let dashes: Vec<f64> = pen.dashes.iter().map(|v| v * k).collect();
            if pen.dashed && dashes.iter().sum::<f64>() > 0.01 {
                stroke = stroke.with_dashes(0.0, dashes);
            }
            self.ops.push(Op::Stroke {
                path,
                stroke,
                paint: Paint::Solid(faded(c, pen.alpha * pen.stroke_alpha)),
            });
        }
    }

    pub fn text(&mut self, at: Point, words: &str, align: &str, valign: &str) {
        if !Room::spend(&self.room.elements, words.len() + 16) {
            self.full = true;
            return;
        }
        let at = near(at);
        let look = rich::Look {
            family: "Helvetica".to_owned(),
            size: self.pen.size.clamp(0.0, 1e4),
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            colour: faded(self.pen.ink.unwrap_or(BLACK), self.pen.alpha),
            rise: 0.0,
        };
        let align = match align {
            "center" => HAlign::Centre,
            "right" => HAlign::Right,
            _ => HAlign::Left,
        };
        let mut b = TextBlock::new(self.into * Affine::translate(at.to_vec2()), 0.0, 0.0);
        b.wrap = false;
        b.valign = match valign {
            "middle" => VAlign::Middle,
            "bottom" => VAlign::Bottom,
            _ => VAlign::Top,
        };
        b.paragraphs = rich::plain(words, &look, align);
        self.ops.push(Op::Text(Box::new(b)));
    }
}
