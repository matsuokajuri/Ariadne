//! Line ends: arrows, diamonds, circles and the crow's feet of entity diagrams.

use specular_drawpage::kurbo::Circle;
use specular_drawpage::{BezPath, Cap, Join, Op, Paint, Point, Shape, Stroke};

/// One end of a line.
pub(crate) struct End<'a> {
    /// draw.io's name for it.
    pub kind: &'a str,
    /// Where the line ends, and a point it comes from.
    pub tip: Point,
    pub from: Point,
    /// How long the head is, and how far it keeps from the tip.
    pub long: f64,
    pub off: f64,
    /// Closed heads are filled, else only outlined.
    pub filled: bool,
    pub paint: &'a Paint,
    pub width: f64,
}

/// Draws a line's end; how much shorter the line itself must be, so that it does not show
/// inside a hollow head or stick out of a pointed one.
pub(crate) fn draw(ops: &mut Vec<Op>, e: &End) -> f64 {
    let along = e.tip - e.from;
    let len = along.hypot();
    if len < 1e-9 || !len.is_finite() || e.long <= 0.0 {
        return 0.0;
    }
    let u = along / len;
    // `a` back from the tip, `b` to the side.
    let at = |a: f64, b: f64| Point::new(e.tip.x - u.x * a - u.y * b, e.tip.y - u.y * a + u.x * b);
    let (l, off) = (e.long, e.off);
    let half = l / 2.0;
    let mut closed = BezPath::new();
    let mut open = BezPath::new();
    let shape = |p: &mut BezPath, pts: &[(f64, f64)]| {
        for (i, &(a, b)) in pts.iter().enumerate() {
            if i == 0 {
                p.move_to(at(a, b));
            } else {
                p.line_to(at(a, b));
            }
        }
    };
    let ring = |a: f64, r: f64| Circle::new(at(a, 0.0), r).to_path(0.05);
    let back = match e.kind {
        "classic" | "classicThin" => {
            let w = l / if e.kind == "classic" { 2.0 } else { 3.0 };
            let notch = off + l * 0.75;
            shape(
                &mut closed,
                &[(off, 0.0), (off + l, w), (notch, 0.0), (off + l, -w)],
            );
            notch
        }
        "block" | "blockThin" => {
            let w = l / if e.kind == "block" { 2.0 } else { 3.0 };
            shape(&mut closed, &[(off, 0.0), (off + l, w), (off + l, -w)]);
            off + l
        }
        "doubleBlock" => {
            for o in [off, off + l] {
                shape(&mut closed, &[(o, 0.0), (o + l, half), (o + l, -half)]);
                closed.close_path();
            }
            off + 2.0 * l
        }
        "open" | "openThin" => {
            let w = l / if e.kind == "open" { 2.0 } else { 3.0 };
            shape(&mut open, &[(off + l, w), (off, 0.0), (off + l, -w)]);
            off
        }
        "async" => {
            shape(&mut closed, &[(off, 0.0), (off + l, -half), (off + l, 0.0)]);
            off + l
        }
        "openAsync" => {
            shape(&mut open, &[(off, 0.0), (off + l, -half)]);
            0.0
        }
        "diamond" | "diamondThin" => {
            let w = l / if e.kind == "diamond" { 2.0 } else { 3.4 };
            let mid = off + half;
            shape(
                &mut closed,
                &[(off, 0.0), (mid, w), (off + l, 0.0), (mid, -w)],
            );
            off + l
        }
        "oval" => {
            closed = ring(0.0, half);
            half
        }
        "circle" => {
            closed = ring(half + e.width, half);
            l + e.width
        }
        "circlePlus" => {
            closed = ring(half + e.width, half);
            shape(&mut open, &[(e.width, 0.0), (e.width + l, 0.0)]);
            shape(
                &mut open,
                &[(e.width + half, half), (e.width + half, -half)],
            );
            l + e.width
        }
        "halfCircle" => {
            open.move_to(at(0.0, l));
            open.quad_to(at(l, l), at(l, 0.0));
            open.quad_to(at(l, -l), at(0.0, -l));
            l
        }
        "box" => {
            shape(
                &mut closed,
                &[(0.0, half), (0.0, -half), (l, -half), (l, half)],
            );
            l
        }
        "dash" => {
            shape(&mut open, &[(half, half), (half * 3.0, -half)]);
            0.0
        }
        "cross" => {
            shape(&mut open, &[(half, half), (half * 3.0, -half)]);
            shape(&mut open, &[(half, -half), (half * 3.0, half)]);
            0.0
        }
        "baseDash" => {
            shape(&mut open, &[(0.0, half), (0.0, -half)]);
            0.0
        }
        "ERone" => {
            shape(&mut open, &[(half, half), (half, -half)]);
            0.0
        }
        "ERmandOne" => {
            shape(&mut open, &[(half, half), (half, -half)]);
            shape(&mut open, &[(l, half), (l, -half)]);
            0.0
        }
        "ERmany" | "ERoneToMany" => {
            shape(&mut open, &[(0.0, half), (l, 0.0), (0.0, -half)]);
            if e.kind == "ERoneToMany" {
                shape(&mut open, &[(l, half), (l, -half)]);
            }
            0.0
        }
        "ERzeroToMany" | "manyOptional" => {
            shape(&mut open, &[(0.0, half), (l, 0.0), (0.0, -half)]);
            shape(&mut open, &[(0.0, 0.0), (l, 0.0)]);
            open.extend(ring(l + half, half));
            2.0 * l
        }
        "ERzeroToOne" => {
            shape(&mut open, &[(half, half), (half, -half)]);
            shape(&mut open, &[(0.0, 0.0), (l, 0.0)]);
            open.extend(ring(l + half, half));
            2.0 * l
        }
        _ => return 0.0,
    };
    let line = |path| Op::Stroke {
        path,
        stroke: Stroke::new(e.width)
            .with_caps(Cap::Butt)
            .with_join(Join::Miter),
        paint: e.paint.clone(),
    };
    if !closed.elements().is_empty() {
        closed.close_path();
        if e.filled {
            ops.push(Op::Fill {
                path: closed.clone(),
                even_odd: false,
                paint: e.paint.clone(),
            });
        }
        ops.push(line(closed));
    }
    if !open.elements().is_empty() {
        ops.push(line(open));
    }
    back
}

/// `pts` with its last stretch `by` shorter.
pub(crate) fn shorten(pts: &mut [Point], by: f64) {
    let [.., before, last] = pts else { return };
    let v = *last - *before;
    let len = v.hypot();
    if len > 1e-9 && by > 0.0 {
        *last -= v * (by.min(len) / len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(kind: &str, filled: bool) -> (Vec<Op>, f64) {
        let mut ops = Vec::new();
        let back = draw(
            &mut ops,
            &End {
                kind,
                tip: Point::new(100.0, 0.0),
                from: Point::ZERO,
                long: 10.0,
                off: 0.0,
                filled,
                paint: &Paint::BLACK,
                width: 1.0,
            },
        );
        (ops, back)
    }

    #[test]
    fn hollow_heads_are_outlines() {
        for kind in ["classic", "block", "diamond", "oval", "circle", "box"] {
            let (ops, back) = end(kind, false);
            assert!(ops.iter().all(|o| matches!(o, Op::Stroke { .. })), "{kind}");
            assert!(back > 0.0, "{kind}");
            let (ops, _) = end(kind, true);
            assert!(ops.iter().any(|o| matches!(o, Op::Fill { .. })), "{kind}");
        }
        assert!(end("none", true).0.is_empty());
    }

    #[test]
    fn feet_spread_at_the_tip() {
        let (ops, _) = end("ERmany", true);
        let [Op::Stroke { path, .. }] = ops.as_slice() else {
            panic!("{ops:?}")
        };
        let b = path.bounding_box();
        assert_eq!((b.x0, b.x1, b.y0, b.y1), (90.0, 100.0, -5.0, 5.0));
        // The line stops at the ring of "zero or many".
        assert_eq!(end("ERzeroToMany", true).1, 20.0);
    }

    #[test]
    fn a_shorter_line() {
        let mut p = [Point::ZERO, Point::new(10.0, 0.0)];
        shorten(&mut p, 4.0);
        assert_eq!(p[1], Point::new(6.0, 0.0));
        shorten(&mut p, 40.0);
        assert_eq!(p[1], Point::ZERO);
    }
}
