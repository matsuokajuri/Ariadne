//! What the readers of simpler diagrams draw with: shapes, lines with their ends, and labels,
//! on one page that grows around them.

use std::sync::Arc;

use specular_drawpage::kurbo::RoundedRect;
use specular_drawpage::{
    Affine, BezPath, Cap, HAlign, Image, Join, Op, Page, Paint, Paragraph, Point, Rect, Rgba, Run,
    Shape, Stroke, TextBlock, VAlign,
};

use crate::{EMPTY_BOUNDS, drawio, grow, heads, page};

/// How an outline and what it holds are painted.
#[derive(Clone, Debug)]
pub(crate) struct Ink {
    pub fill: Option<Rgba>,
    pub line: Option<Rgba>,
    pub width: f64,
    /// Lengths of the strokes and gaps; empty for a whole line.
    pub dash: Vec<f64>,
}

impl Ink {
    pub fn new(fill: Option<Rgba>, line: Rgba, width: f64) -> Ink {
        Ink {
            fill,
            line: Some(line),
            width,
            dash: Vec::new(),
        }
    }

    pub fn dashed(mut self, dash: &[f64]) -> Ink {
        self.dash = dash.to_vec();
        self
    }

    fn stroke(&self) -> Stroke {
        let s = Stroke::new(self.width)
            .with_caps(Cap::Butt)
            .with_join(Join::Miter);
        match self.dash.iter().sum::<f64>() > 0.0 {
            // Dots are round.
            true if self.dash[0] <= self.width * 0.2 => s
                .with_caps(Cap::Round)
                .with_dashes(0.0, self.dash.iter().copied()),
            true => s.with_dashes(0.0, self.dash.iter().copied()),
            false => s,
        }
    }
}

/// How letters look.
#[derive(Clone, Debug)]
pub(crate) struct Font {
    pub family: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub colour: Rgba,
}

impl Font {
    pub fn new(family: &str, size: f64, colour: Rgba) -> Font {
        Font {
            family: family.to_owned(),
            size,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            colour,
        }
    }
}

/// An end of a line: draw.io's name for it, how long it is and whether it is filled.
pub(crate) type Tip = Option<(&'static str, f64, bool)>;

/// How a line gets from point to point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Bend {
    Straight,
    /// Corners rounded by so much.
    Round(f64),
    /// A curve through all of them.
    Smooth,
    /// Every third point is on the curve, those between pull it.
    Cubic,
}

pub(crate) struct Pen {
    pub ops: Vec<Op>,
    pub bounds: (f64, f64, f64, f64),
}

impl Pen {
    pub fn new() -> Pen {
        Pen {
            ops: Vec::new(),
            bounds: EMPTY_BOUNDS,
        }
    }

    pub fn room(&mut self, r: Rect) {
        grow(&mut self.bounds, r.x0, r.y0);
        grow(&mut self.bounds, r.x1, r.y1);
    }

    /// Fills and outlines `path`.
    pub fn draw(&mut self, path: BezPath, ink: &Ink) {
        if path.elements().is_empty() {
            return;
        }
        self.room(path.bounding_box());
        if let Some(c) = ink.fill {
            self.ops.push(Op::Fill {
                path: path.clone(),
                even_odd: false,
                paint: Paint::Solid(c),
            });
        }
        if let Some(c) = ink.line.filter(|_| ink.width > 0.0) {
            self.ops.push(Op::Stroke {
                path,
                stroke: ink.stroke(),
                paint: Paint::Solid(c),
            });
        }
    }

    pub fn rect(&mut self, r: Rect, round: f64, ink: &Ink) {
        let path = if round > 0.0 {
            RoundedRect::from_rect(r, round.min(r.width() / 2.0).min(r.height() / 2.0)).to_path(0.1)
        } else {
            r.to_path(0.1)
        };
        self.draw(path, ink);
    }

    /// One of draw.io's own shapes in `r`; whether there is one of that name.
    pub fn known(&mut self, name: &str, style: &str, r: Rect, turn: Affine, ink: &Ink) -> bool {
        let Some((body, lines)) = drawio::outline(name, style, r.width(), r.height()) else {
            return false;
        };
        let to = turn * Affine::translate(r.origin().to_vec2());
        self.draw(to * body, ink);
        let over = Ink {
            fill: None,
            ..ink.clone()
        };
        self.draw(to * lines, &over);
        true
    }

    /// SVG path data drawn in a box of 24 by 24 units, set into `r`.
    pub fn icon(&mut self, data: &str, r: Rect, ink: &Ink) {
        if let Ok(p) = BezPath::from_svg(data) {
            let to = Affine::translate(r.origin().to_vec2())
                * Affine::scale_non_uniform(r.width() / 24.0, r.height() / 24.0);
            self.draw(to * p, ink);
        }
    }

    pub fn picture(&mut self, image: &Arc<Image>, r: Rect, turn: Affine, opacity: f32) {
        self.room(turn.transform_rect_bbox(r));
        let to = turn
            * Affine::translate(r.origin().to_vec2())
            * Affine::scale_non_uniform(
                r.width() / f64::from(image.width.max(1)),
                r.height() / f64::from(image.height.max(1)),
            );
        self.ops.push(Op::Image {
            image: Arc::clone(image),
            transform: to,
            opacity,
        });
    }

    /// A line and its two ends, the first at the first point.
    pub fn line(&mut self, pts: &[Point], bend: Bend, ink: &Ink, tips: [Tip; 2]) {
        let mut run: Vec<Point> = Vec::with_capacity(pts.len());
        for p in pts.iter().filter(|p| p.is_finite()) {
            // The places that pull a curve may lie on each other.
            if bend == Bend::Cubic || run.last() != Some(p) {
                run.push(*p);
            }
        }
        if run.len() < 2 || bend == Bend::Cubic && run.len() % 3 != 1 {
            return;
        }
        let Some(c) = ink.line else { return };
        let paint = Paint::Solid(c);
        let mut ends = Vec::new();
        for tip in [tips[1], tips[0]] {
            if let Some((kind, long, filled)) = tip {
                let last = run[run.len() - 1];
                let from = run.iter().rev().find(|p| p.distance(last) > 1e-6);
                let back = heads::draw(
                    &mut ends,
                    &heads::End {
                        kind,
                        tip: last,
                        from: from.copied().unwrap_or(last),
                        long,
                        off: 0.0,
                        filled,
                        paint: &paint,
                        width: ink.width,
                    },
                );
                heads::shorten(&mut run, back);
            }
            run.reverse();
        }
        for p in &run {
            grow(&mut self.bounds, p.x, p.y);
        }
        self.ops.push(Op::Stroke {
            path: way(&run, bend),
            stroke: ink.stroke(),
            paint,
        });
        self.ops.append(&mut ends);
    }

    /// Text in `r`, broken at its width when `wrap`; the page grows for what sticks out.
    pub fn text(
        &mut self,
        text: &str,
        r: Rect,
        font: &Font,
        align: (HAlign, VAlign),
        turn: Affine,
        wrap: bool,
    ) -> Option<Rect> {
        let b = block(text, r, font, align, turn, wrap)?;
        let seen = b.transform.transform_rect_bbox(b.extent()?);
        self.room(seen);
        self.ops.push(Op::Text(Box::new(b)));
        Some(seen)
    }

    pub fn page(self, name: &str, back: Rgba) -> Page {
        page(name.to_owned(), self.bounds, self.ops, back)
    }
}

/// The path along `run`.
pub(crate) fn way(run: &[Point], bend: Bend) -> BezPath {
    let mut p = BezPath::new();
    let n = run.len();
    p.move_to(run[0]);
    match bend {
        Bend::Cubic => {
            for c in run[1..].chunks_exact(3) {
                p.curve_to(c[0], c[1], c[2]);
            }
        }
        Bend::Smooth if n > 2 => {
            for i in 0..n - 1 {
                let (a, b) = (run[i], run[i + 1]);
                let (before, after) = (run[i.saturating_sub(1)], run[(i + 2).min(n - 1)]);
                p.curve_to(a + (b - before) / 6.0, b - (after - a) / 6.0, b);
            }
        }
        Bend::Round(r) => {
            for i in 1..n - 1 {
                let near = |q: Point| {
                    let v = q - run[i];
                    let len = v.hypot().max(1e-9);
                    run[i] + v * (r.min(len / 2.0) / len)
                };
                p.line_to(near(run[i - 1]));
                p.quad_to(run[i], near(run[i + 1]));
            }
            p.line_to(run[n - 1]);
        }
        _ => run[1..].iter().for_each(|q| p.line_to(*q)),
    }
    p
}

fn block(
    text: &str,
    r: Rect,
    font: &Font,
    align: (HAlign, VAlign),
    turn: Affine,
    wrap: bool,
) -> Option<TextBlock> {
    if text.trim().is_empty() || !r.is_finite() {
        return None;
    }
    let to = turn * Affine::translate(r.origin().to_vec2());
    let mut b = TextBlock::new(to, r.width().max(1.0), r.height().max(1.0));
    b.valign = align.1;
    b.wrap = wrap;
    for line in text.split('\n') {
        let mut run = Run::new(
            line.trim_end_matches('\r'),
            &*font.family,
            font.size.clamp(1.0, 2000.0),
        );
        run.color = font.colour;
        run.bold = font.bold;
        run.italic = font.italic;
        run.underline = font.underline;
        run.strike = font.strike;
        b.paragraphs.push(Paragraph {
            runs: vec![run],
            align: align.0,
            ..Paragraph::default()
        });
    }
    Some(b)
}

/// How much room `text` takes when its lines are broken at `width`.
pub(crate) fn measure(text: &str, font: &Font, width: f64) -> (f64, f64) {
    let r = Rect::new(0.0, 0.0, width, 1.0);
    let b = block(
        text,
        r,
        font,
        (HAlign::Left, VAlign::Top),
        Affine::IDENTITY,
        true,
    );
    let seen = b.and_then(|b| b.extent());
    seen.map_or((0.0, 0.0), |r| (r.width(), r.height()))
}

/// Halfway along the lines through `pts`, and which way they run there.
pub(crate) fn middle(pts: &[Point]) -> Option<(Point, f64)> {
    let all: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = all / 2.0;
    for w in pts.windows(2) {
        let long = w[0].distance(w[1]);
        if left <= long && long > 0.0 {
            return Some((w[0].lerp(w[1], left / long), (w[1] - w[0]).atan2()));
        }
        left -= long;
    }
    pts.first().map(|p| (*p, 0.0))
}
