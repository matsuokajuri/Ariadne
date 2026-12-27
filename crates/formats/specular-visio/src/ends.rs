//! Line ends (the 45 pictures of `BeginArrow` and `EndArrow`) and rounded corners.

use specular_drawpage::kurbo::{
    self, BezPath, Circle, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point, Shape, Stroke,
    Vec2,
};
use specular_drawpage::{Op, Paint, Rgba};

/// How closely lengths along curves are measured, points.
const FINE: f64 = 1e-3;

/// The subpaths of `p`, each as its segments (closing line included).
fn runs(p: &BezPath) -> Vec<Vec<PathSeg>> {
    let mut out: Vec<Vec<PathSeg>> = Vec::new();
    let mut one = BezPath::new();
    let mut close = |one: &mut BezPath| {
        let segs: Vec<PathSeg> = std::mem::take(one).segments().collect();
        if !segs.is_empty() {
            out.push(segs);
        }
    };
    for el in p.elements() {
        if matches!(el, PathEl::MoveTo(_)) {
            close(&mut one);
        }
        one.push(*el);
        if matches!(el, PathEl::ClosePath) {
            close(&mut one);
        }
    }
    close(&mut one);
    out
}

fn near(a: Point, b: Point) -> bool {
    (a - b).hypot() < 1e-6 * (1.0 + a.to_vec2().hypot())
}

fn closed(run: &[PathSeg]) -> bool {
    match (run.first(), run.last()) {
        (Some(a), Some(b)) => near(a.start(), b.end()),
        _ => true,
    }
}

/// Where the path starts (or ends) and the direction it arrives there from inside; `None`
/// for closed paths, which have no ends.
pub(crate) fn tip(p: &BezPath, end: bool) -> Option<(Point, Vec2)> {
    let runs = runs(p);
    let run = if end { runs.last()? } else { runs.first()? };
    if closed(run) {
        return None;
    }
    let s = if end {
        *run.last()?
    } else {
        run.first()?.reverse()
    };
    let from = match s {
        PathSeg::Line(l) => l.p0,
        PathSeg::Quad(q) => q.p1,
        PathSeg::Cubic(c) if c.p2 == c.p3 => c.p1,
        PathSeg::Cubic(c) => c.p2,
    };
    let d = s.end() - from;
    let len = d.hypot();
    (len > 1e-9).then(|| (s.end(), d / len))
}

/// `run` without its last `by`.
fn cut(run: &mut Vec<PathSeg>, mut by: f64) {
    while by > 0.0 {
        let Some(s) = run.last_mut() else { return };
        let len = s.arclen(FINE);
        if len > by {
            let t = s.inv_arclen(len - by, FINE);
            *s = s.subsegment(0.0..t);
            return;
        }
        if run.len() == 1 {
            // All of the line lies under its ends.
            run.clear();
            return;
        }
        by -= len;
        run.pop();
    }
}

/// The path with its ends drawn back, so that they do not show through hollow heads or stick
/// out of pointed ones.
pub(crate) fn shorten(p: &BezPath, begin: f64, end: f64) -> BezPath {
    if begin <= 0.0 && end <= 0.0 {
        return p.clone();
    }
    let mut runs = runs(p);
    if let Some(r) = runs.last_mut() {
        cut(r, end);
    }
    if let Some(r) = runs.first_mut() {
        let mut back: Vec<PathSeg> = r.iter().rev().map(PathSeg::reverse).collect();
        cut(&mut back, begin);
        *r = back.iter().rev().map(PathSeg::reverse).collect();
    }
    let mut out = BezPath::new();
    for r in runs.iter().filter(|r| !r.is_empty()) {
        out.move_to(r[0].start());
        for s in r {
            out.push(s.as_path_el());
        }
    }
    out
}

/// Straight lines that meet joined by an arc of radius `r`, as far as they are long enough.
pub(crate) fn rounded(p: &BezPath, r: f64) -> BezPath {
    if r.is_nan() || r <= 0.0 {
        return p.clone();
    }
    let mut out = BezPath::new();
    for run in runs(p) {
        let run: Vec<PathSeg> = run
            .into_iter()
            .filter(|s| !near(s.start(), s.end()) || !matches!(s, PathSeg::Line(_)))
            .collect();
        let n = run.len();
        if n == 0 {
            continue;
        }
        let ring = closed(&run);
        // How much each corner (after segment i) takes from its lines, and the pull of the arc.
        let corner = |i: usize| -> Option<(f64, f64)> {
            if i + 1 == n && !ring {
                return None;
            }
            let (PathSeg::Line(a), PathSeg::Line(b)) = (run[i], run[(i + 1) % n]) else {
                return None;
            };
            let (u, v) = (a.p1 - a.p0, b.p1 - b.p0);
            let turn = u.cross(v).atan2(u.dot(v)).abs();
            if !(1e-3..=std::f64::consts::PI - 1e-3).contains(&turn) {
                return None;
            }
            let half = (turn / 2.0).tan();
            let take = (r * half).min(u.hypot() / 2.0).min(v.hypot() / 2.0);
            Some((take, take / half * 4.0 / 3.0 * (turn / 4.0).tan()))
        };
        let shift = |s: &PathSeg, from: f64, to: f64| -> (Point, Point) {
            let d = s.end() - s.start();
            let d = d / d.hypot().max(1e-12);
            (s.start() + d * from, s.end() - d * to)
        };
        let first = if ring { corner(n - 1) } else { None };
        out.move_to(match first {
            Some((take, _)) => shift(&run[0], take, 0.0).0,
            None => run[0].start(),
        });
        for i in 0..n {
            let Some((take, pull)) = corner(i) else {
                out.push(run[i].as_path_el());
                continue;
            };
            let next = &run[(i + 1) % n];
            let (a, b) = (shift(&run[i], 0.0, take).1, shift(next, take, 0.0).0);
            let at = run[i].end();
            let toward = |p: Point| p + (at - p) * (pull / take.max(1e-12));
            out.line_to(a);
            out.curve_to(toward(a), toward(b), b);
        }
        if ring {
            out.close_path();
        }
    }
    out
}

/// What a head is drawn with: `long` points from tip to tail for a triangle as long as wide.
struct Pen<'a> {
    ops: &'a mut Vec<Op>,
    tip: Point,
    dir: Vec2,
    long: f64,
    width: f64,
    color: Rgba,
}

impl Pen<'_> {
    /// `a` back from the tip and `b` to the side, in lengths of the head.
    fn at(&self, a: f64, b: f64) -> Point {
        let side = Vec2::new(-self.dir.y, self.dir.x);
        self.tip - self.dir * (a * self.long) + side * (b * self.long)
    }

    fn line(&mut self, pts: &[(f64, f64)]) {
        let mut p = BezPath::new();
        for (i, &(a, b)) in pts.iter().enumerate() {
            if i == 0 {
                p.move_to(self.at(a, b));
            } else {
                p.line_to(self.at(a, b));
            }
        }
        self.outline(p);
    }

    fn outline(&mut self, path: BezPath) {
        self.ops.push(Op::Stroke {
            path,
            stroke: Stroke::new(self.width.max(0.5))
                .with_caps(kurbo::Cap::Butt)
                .with_join(kurbo::Join::Miter),
            paint: Paint::Solid(self.color),
        });
    }

    fn shape(&mut self, mut path: BezPath, filled: bool) {
        path.close_path();
        if filled {
            self.ops.push(Op::Fill {
                path,
                even_odd: false,
                paint: Paint::Solid(self.color),
            });
        } else {
            self.outline(path);
        }
    }

    /// A triangle from `off` back, `l` long and `w` to each side; `base` moves the middle of
    /// its base forwards (a notch) or back (a bulge).
    fn triangle(&mut self, off: f64, l: f64, w: f64, base: f64, filled: bool) {
        let mut p = BezPath::new();
        p.move_to(self.at(off, 0.0));
        p.line_to(self.at(off + l, w));
        p.quad_to(self.at(off + l + base * 2.0, 0.0), self.at(off + l, -w));
        self.shape(p, filled);
    }

    /// A head whose sides curve in towards the line.
    fn dart(&mut self, l: f64, filled: bool) {
        let (w, base) = (l * 0.55, l * 0.7);
        let mut p = BezPath::new();
        p.move_to(self.at(0.0, 0.0));
        p.quad_to(self.at(l * 0.6, w * 0.2), self.at(l, w));
        p.quad_to(self.at(base * 0.75, 0.0), self.at(l, -w));
        p.quad_to(self.at(l * 0.6, -w * 0.2), self.at(0.0, 0.0));
        self.shape(p, filled);
    }

    fn circle(&mut self, middle: f64, r: f64, filled: bool) {
        let c = Circle::new(self.at(middle, 0.0), r * self.long);
        self.shape(c.to_path(0.02), filled);
    }

    /// A line across, `a` back from the end.
    fn bar(&mut self, a: f64) {
        self.line(&[(a, 0.5), (a, -0.5)]);
    }

    fn vee(&mut self, off: f64, l: f64, w: f64) {
        self.line(&[(off + l, w), (off, 0.0), (off + l, -w)]);
    }

    fn diamond(&mut self, off: f64, l: f64, w: f64, filled: bool) {
        let mut p = BezPath::new();
        p.move_to(self.at(off, 0.0));
        p.line_to(self.at(off + l / 2.0, w));
        p.line_to(self.at(off + l, 0.0));
        p.line_to(self.at(off + l / 2.0, -w));
        self.shape(p, filled);
    }
}

/// Draws line end `kind` (1–45) of size 0–6 at `tip`, the line arriving in direction `dir`
/// with width `w`; how much shorter the line must be.
pub(crate) fn draw(
    ops: &mut Vec<Op>,
    (tip, dir): (Point, Vec2),
    kind: i64,
    size: f64,
    w: f64,
    color: Rgba,
) -> f64 {
    let long = ((4.0 + 2.0 * size.clamp(0.0, 6.0)) + w * 2.0) * 0.8;
    // A pointed outline reaches past its corner by the line's width.
    let nib = w / long;
    let mut p = Pen {
        ops,
        tip,
        dir,
        long,
        width: w,
        color,
    };
    // How far back the line stops, in lengths of the head.
    let back = match kind {
        1 => {
            p.vee(nib, 0.6, 0.5);
            nib
        }
        2 => {
            p.triangle(0.0, 0.5, 0.5, 0.0, true);
            0.4
        }
        3 | 43..=45 => {
            p.vee(nib, 1.0, 0.5);
            if matches!(kind, 43 | 45) {
                p.vee(nib + 0.6, 1.0, 0.5);
            }
            if kind >= 44 {
                p.bar(if kind == 45 { 2.0 } else { 1.4 });
            }
            nib
        }
        5 => {
            p.triangle(0.0, 1.0, 0.5, -0.2, true);
            0.6
        }
        6 => {
            p.triangle(0.0, 1.0, 0.5, 0.12, true);
            0.9
        }
        7 | 19 => {
            let l = if kind == 7 { 1.1 } else { 0.9 };
            p.dart(l, false);
            l * 0.6
        }
        8 => {
            p.dart(0.9, true);
            0.4
        }
        9 => {
            p.line(&[(0.5, 0.5), (-0.5, -0.5)]);
            0.0
        }
        10 => {
            p.circle(0.0, 0.35, true);
            0.0
        }
        11 | 21 => {
            let r = if kind == 11 { 0.35 } else { 0.5 };
            let mut q = BezPath::new();
            for (i, (a, b)) in [(-r, -r), (-r, r), (r, r), (r, -r)].into_iter().enumerate() {
                if i == 0 {
                    q.move_to(p.at(a, b));
                } else {
                    q.line_to(p.at(a, b));
                }
            }
            p.shape(q, kind == 11);
            if kind == 11 { 0.0 } else { r }
        }
        12 => {
            p.vee(nib, 1.2, 0.5);
            nib
        }
        13 => {
            p.triangle(0.0, 1.5, 0.5, 0.0, true);
            1.3
        }
        14 => {
            p.triangle(nib, 1.8, 0.6, 0.0, false);
            1.8 + nib
        }
        15 => {
            p.triangle(nib, 0.6, 0.6, 0.0, false);
            0.6 + nib
        }
        16 => {
            p.triangle(nib, 1.2, 0.6, 0.0, false);
            1.2 + nib
        }
        17 => {
            p.triangle(nib, 1.2, 0.6, -0.2, false);
            1.0 + nib
        }
        18 => {
            p.triangle(nib, 1.2, 0.6, 0.12, false);
            1.32 + nib
        }
        20 => {
            p.circle(0.0, 0.5, false);
            0.5
        }
        22 => {
            p.diamond(nib, 2.4, 0.6, false);
            2.4 + nib
        }
        23 => {
            p.line(&[(1.7, -0.5), (0.7, 0.5)]);
            0.0
        }
        24..=26 => {
            for i in 0..kind - 23 {
                p.bar(0.6 + 0.45 * i as f64);
            }
            0.0
        }
        27..=29 => {
            p.line(&[(0.0, 0.5), (1.0, 0.0), (0.0, -0.5)]);
            match kind {
                28 => p.bar(1.1),
                29 => {
                    p.circle(1.5, 0.5, false);
                    p.line(&[(1.0, 0.0), (0.0, 0.0)]);
                }
                _ => {}
            }
            if kind == 29 { 2.0 } else { 0.0 }
        }
        30 => {
            p.bar(0.45);
            p.line(&[(0.9, 0.0), (0.0, 0.0)]);
            p.circle(1.4, 0.5, false);
            1.9
        }
        31..=38 | 41 | 42 => {
            let filled = matches!(kind, 35..=38 | 42);
            p.circle(0.5, 0.5, filled);
            match kind {
                31..=33 | 35..=37 => {
                    let n = if filled { kind - 34 } else { kind - 30 };
                    for i in 0..n {
                        p.bar(1.35 + 0.4 * i as f64);
                    }
                }
                34 | 38 => {
                    p.diamond(1.0, 1.6, 0.5, filled);
                }
                _ => {}
            }
            if kind == 34 { 2.6 } else { 1.0 }
        }
        39 | 40 => {
            let filled = kind == 39;
            let off = if filled { 0.0 } else { nib };
            p.triangle(off, 1.0, 0.5, 0.0, filled);
            p.triangle(off + 1.0, 1.0, 0.5, 0.0, filled);
            if filled { 0.9 } else { 2.0 + nib }
        }
        // 4, and numbers Visio does not have.
        _ => {
            p.triangle(0.0, 1.0, 0.5, 0.0, true);
            0.9
        }
    };
    back * long
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pts: &[(f64, f64)]) -> BezPath {
        let mut p = BezPath::new();
        p.move_to(pts[0]);
        for &q in &pts[1..] {
            p.line_to(q);
        }
        p
    }

    fn head(kind: i64) -> (Vec<Op>, f64) {
        let mut ops = Vec::new();
        let back = draw(
            &mut ops,
            (Point::new(100.0, 0.0), Vec2::new(1.0, 0.0)),
            kind,
            2.0,
            1.0,
            [0, 0, 0, 255],
        );
        (ops, back)
    }

    #[test]
    fn every_end_has_its_picture() {
        for kind in 1..=45 {
            let (ops, back) = head(kind);
            assert!(!ops.is_empty() && back >= 0.0, "{kind}");
            let filled = ops.iter().any(|o| matches!(o, Op::Fill { .. }));
            let solid = matches!(kind, 2 | 4..=6 | 8 | 10 | 11 | 13 | 35..=39 | 42);
            assert_eq!(filled, solid, "{kind}");
        }
        // One and only one, and three lines.
        assert_eq!(head(25).0.len(), 2);
        assert_eq!(head(26).0.len(), 3);
        // The foot spreads at the shape.
        let Op::Stroke { path, .. } = &head(27).0[0] else {
            panic!()
        };
        let b = path.bounding_box();
        assert!(b.x1 > 99.9 && b.height() > 7.0, "{b:?}");
    }

    #[test]
    fn lines_stop_at_their_heads() {
        let p = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        let s = shorten(&p, 2.0, 12.0);
        assert_eq!(s.bounding_box(), kurbo::Rect::new(2.0, 0.0, 8.0, 0.0));
        assert!(shorten(&p, 15.0, 15.0).elements().is_empty());
        assert!(tip(&p, true).is_some_and(|(t, d)| t.y == 10.0 && d.y == 1.0));
        assert!(tip(&p, false).is_some_and(|(t, d)| t.x == 0.0 && d.x == -1.0));
        let ring = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 0.0)]);
        assert!(tip(&ring, true).is_none());
    }

    #[test]
    fn corners_are_rounded() {
        let mut p = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        p.close_path();
        let r = rounded(&p, 2.0);
        // Four corners less what a square has beyond its circle.
        let lost = (4.0 - std::f64::consts::PI) * 4.0;
        assert!(
            (r.area().abs() - (100.0 - lost)).abs() < 0.01,
            "{}",
            r.area()
        );
        // More than half a side is as round as it gets.
        assert!((rounded(&p, 50.0).area().abs() - 25.0 * std::f64::consts::PI).abs() < 0.1);
        // The ends of an open line stay.
        let open = rounded(&line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]), 2.0);
        assert!(tip(&open, true).is_some_and(|(t, _)| t == Point::new(10.0, 10.0)));
    }
}
