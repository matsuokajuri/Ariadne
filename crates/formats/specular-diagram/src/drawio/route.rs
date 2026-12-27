//! The way of a line between two shapes: straight or through its points, in right angles,
//! as an elbow, or as entity diagrams draw it.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use specular_drawpage::kurbo::Vec2;
use specular_drawpage::{Affine, Point, Rect};

/// The border lines end at.
#[derive(Debug, Clone)]
pub(super) enum Border {
    Box,
    Ellipse,
    /// Corners from the box's own corner.
    Corners(Vec<Point>),
    /// Lines run to the middle.
    None,
}

/// A shape a line is joined to.
#[derive(Debug, Clone)]
pub(super) struct Site {
    pub rect: Rect,
    /// Turned about its middle, radians.
    pub turn: f64,
    pub border: Border,
}

impl Site {
    /// Where a ray from `from` (inside) leaves the shape; both in the shape's own turn.
    fn leave(&self, from: Point, dir: Vec2) -> Point {
        let r = self.rect;
        let mut far: Option<f64> = None;
        let mut take = |t: f64| {
            if t.is_finite() && t >= -1e-9 && far.is_none_or(|f| t > f) {
                far = Some(t);
            }
        };
        let corners = match &self.border {
            Border::None => return from,
            Border::Ellipse => {
                let (a, b) = (r.width() / 2.0, r.height() / 2.0);
                if a > 1e-9 && b > 1e-9 {
                    let o = from - r.center();
                    let (px, py) = (o.x / a, o.y / b);
                    let (dx, dy) = (dir.x / a, dir.y / b);
                    let (qa, qb) = (dx * dx + dy * dy, px * dx + py * dy);
                    let disc = qb * qb - qa * (px * px + py * py - 1.0);
                    if qa > 0.0 && disc >= 0.0 {
                        take((-qb + disc.sqrt()) / qa);
                    }
                }
                Vec::new()
            }
            Border::Box => [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)]
                .map(Point::from)
                .to_vec(),
            Border::Corners(c) => c.iter().map(|p| *p + r.origin().to_vec2()).collect(),
        };
        for i in 0..corners.len() {
            let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
            let side = b - a;
            let cross = dir.x * side.y - dir.y * side.x;
            if cross.abs() < 1e-12 {
                continue;
            }
            let v = a - from;
            let t = (v.x * side.y - v.y * side.x) / cross;
            let s = (v.x * dir.y - v.y * dir.x) / cross;
            if (-1e-9..=1.0 + 1e-9).contains(&s) {
                take(t);
            }
        }
        far.map_or(from, |t| from + dir * t)
    }

    /// Where a line to `toward` leaves the shape; `square` keeps it level or upright if it can.
    fn meet(&self, toward: Point, square: bool) -> Point {
        let c = self.rect.center();
        let turn = Affine::rotate_about(self.turn, c);
        let to = turn.inverse() * toward;
        let r = self.rect;
        let (from, dir) = if square && to.x > r.x0 && to.x < r.x1 && (to.y - c.y).abs() > 1e-9 {
            (Point::new(to.x, c.y), Vec2::new(0.0, (to.y - c.y).signum()))
        } else if square && to.y > r.y0 && to.y < r.y1 && (to.x - c.x).abs() > 1e-9 {
            (Point::new(c.x, to.y), Vec2::new((to.x - c.x).signum(), 0.0))
        } else {
            (c, to - c)
        };
        if dir.hypot() < 1e-9 {
            return c;
        }
        turn * self.leave(from, dir)
    }

    /// A place given as shares of the box, brought to the border unless `inside`.
    pub(super) fn port(&self, share: (f64, f64), shift: Vec2, inside: bool) -> Point {
        let r = self.rect;
        let p = Point::new(r.x0 + share.0 * r.width(), r.y0 + share.1 * r.height());
        let c = r.center();
        let p = if inside || matches!(self.border, Border::Box) || (p - c).hypot() < 1e-9 {
            p
        } else {
            self.leave(c, p - c)
        };
        Affine::rotate_about(self.turn, c) * (p + shift)
    }
}

/// One end of a line.
#[derive(Debug, Clone, Default)]
pub(super) struct End {
    pub on: Option<Site>,
    /// A set place: a free end, or the one the style names on the shape.
    pub at: Option<Point>,
}

impl End {
    fn middle(&self) -> Option<Point> {
        self.on.as_ref().map(|s| s.rect.center()).or(self.at)
    }
    /// Its box; a point's when free.
    fn rect(&self) -> Option<Rect> {
        self.on
            .as_ref()
            .map(|s| s.rect)
            .or(self.at.map(|p| Rect::from_points(p, p)))
    }
    fn place(&self, toward: Point, square: bool) -> Option<Point> {
        self.at
            .or_else(|| self.on.as_ref().map(|s| s.meet(toward, square)))
    }
}

/// How lines run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Way {
    /// From point to point.
    Straight,
    /// Level and upright pieces, leaving each shape by its given lengths.
    Square(f64, f64),
    /// One bend out and one back, `true` for up and down.
    Elbow(bool),
    /// Entity diagrams: out sideways by this much.
    Entity(f64),
}

/// The points of the line from `s` to `t` through `hints`.
pub(super) fn route(way: Way, s: &End, t: &End, hints: &[Point]) -> Option<Vec<Point>> {
    let (sm, tm) = (s.middle()?, t.middle()?);
    let (sr, tr) = (s.rect()?, t.rect()?);
    let (mid, square) = match way {
        Way::Straight => (hints.to_vec(), false),
        Way::Square(a, b) if hints.is_empty() => return bends(s, t, (sr, tr), (a, b)),
        Way::Square(..) => (through(s, t, (sr, tr), (sm, tm), hints), true),
        Way::Elbow(upright) => (elbow(upright, (sr, tr), hints.first()), true),
        Way::Entity(out) => {
            let left_s = tr.x1 < sr.x0;
            let left_t = sr.x1 < tr.x0;
            let a = Point::new(if left_s { sr.x0 } else { sr.x1 }, s.at.unwrap_or(sm).y);
            let b = Point::new(if left_t { tr.x0 } else { tr.x1 }, t.at.unwrap_or(tm).y);
            let mid = if left_s == left_t {
                let x = if left_s {
                    a.x.min(b.x) - out
                } else {
                    a.x.max(b.x) + out
                };
                vec![Point::new(x, a.y), Point::new(x, b.y)]
            } else {
                let step = |left: bool| if left { -out } else { out };
                let (d, e) = (a.x + step(left_s), b.x + step(left_t));
                let mut v = vec![Point::new(d, a.y)];
                if (d < e) == left_s {
                    let y = (a.y + b.y) / 2.0;
                    v.extend([Point::new(d, y), Point::new(e, y)]);
                }
                v.push(Point::new(e, b.y));
                v
            };
            (mid, true)
        }
    };
    let next = mid.first().copied().unwrap_or(t.at.unwrap_or(tm));
    let last = mid.last().copied().unwrap_or(s.at.unwrap_or(sm));
    let mut out = vec![s.place(next, square)?];
    out.extend(mid);
    out.push(t.place(last, square)?);
    Some(out)
}

fn holds(r: Rect, p: Point) -> bool {
    p.x >= r.x0 && p.x <= r.x1 && p.y >= r.y0 && p.y <= r.y1
}

fn elbow(upright: bool, (s, t): (Rect, Rect), hint: Option<&Point>) -> Vec<Point> {
    let both = s.union(t);
    let (over, beside) = match hint {
        Some(p) => (
            p.y < both.y0 || p.y > both.y1,
            p.x < both.x0 || p.x > both.x1,
        ),
        None => (false, false),
    };
    let mut out = Vec::new();
    let mut add = |p: Point| {
        if !holds(s, p) && !holds(t, p) {
            out.push(p);
        }
    };
    if !beside && (over || upright) {
        let gap = (s.y1.min(t.y1) + s.y0.max(t.y0)) / 2.0;
        let y = hint.map_or(gap, |p| p.y);
        for r in [s, t] {
            let x = match hint {
                Some(p) if p.x >= r.x0 && p.x <= r.x1 => p.x,
                _ => r.center().x,
            };
            add(Point::new(x, y));
        }
    } else {
        let gap = (s.x1.min(t.x1) + s.x0.max(t.x0)) / 2.0;
        let x = hint.map_or(gap, |p| p.x);
        for r in [s, t] {
            let y = match hint {
                Some(p) if p.y >= r.y0 && p.y <= r.y1 => p.y,
                _ => r.center().y,
            };
            add(Point::new(x, y));
        }
    }
    out
}

/// Right angles through set points: they lie by turns on level and on upright pieces.
fn through(
    s: &End,
    t: &End,
    (sr, tr): (Rect, Rect),
    (sm, tm): (Point, Point),
    hints: &[Point],
) -> Vec<Point> {
    let mut hints = hints.to_vec();
    let near = |h: &mut Point, p: Point| {
        if (h.x - p.x).abs() < 1.0 {
            h.x = p.x;
        }
        if (h.y - p.y).abs() < 1.0 {
            h.y = p.y;
        }
    };
    if let (Some(h), Some(p)) = (hints.first_mut(), s.at) {
        near(h, p);
    }
    if let (Some(h), Some(p)) = (hints.last_mut(), t.at) {
        near(h, p);
    }
    if hints.len() > 1 && s.at == Some(hints[0]) {
        hints.remove(0);
    }
    let level = |r: Rect, p: Point| p.y >= r.y0 && p.y <= r.y1;
    let upright = |r: Rect, p: Point| p.x >= r.x0 && p.x <= r.x1;
    // Whether the piece that comes to the first point is level.
    let mut flat = true;
    let ends = [(s, sr, hints[0]), (t, tr, hints[hints.len() - 1])];
    for (i, (end, r, h)) in ends.into_iter().enumerate() {
        let inside = (
            end.on.is_some() && level(r, h),
            end.on.is_some() && upright(r, h),
        );
        let (hor, ver) = match end.at {
            Some(p) => (p.y == h.y, p.x == h.x),
            None => inside,
        };
        if i == 0 && hor && ver {
            continue;
        }
        if end.at.is_some() && !hor && !ver && (inside.0 || inside.1) {
            flat = !inside.0;
            break;
        }
        if hor || ver {
            flat = if i == 1 && hints.len() % 2 == 1 {
                ver
            } else {
                hor
            };
            break;
        }
    }
    let mut out: Vec<Point> = Vec::new();
    let mut add = |p: Point| {
        if out.last().is_none_or(|l| (*l - p).hypot() > 0.5) {
            out.push(p);
        }
    };
    let mut p = s.at.unwrap_or(sm);
    let first = hints[0];
    let off = |end: &End, r: Rect, h: Point, flat: bool| match (end.at, flat) {
        (Some(p), true) => p.y != h.y,
        (Some(p), false) => p.x != h.x,
        (None, true) => !level(r, h),
        (None, false) => !upright(r, h),
    };
    if off(s, sr, first, flat) {
        add(if flat {
            Point::new(p.x, first.y)
        } else {
            Point::new(first.x, p.y)
        });
    }
    if flat {
        p.y = first.y;
    } else {
        p.x = first.x;
    }
    for h in &hints {
        flat = !flat;
        if flat {
            p.y = h.y;
        } else {
            p.x = h.x;
        }
        add(p);
    }
    let last = hints[hints.len() - 1];
    let e = t.at.unwrap_or(tm);
    if off(t, tr, last, flat) {
        add(if flat {
            Point::new(e.x, last.y)
        } else {
            Point::new(last.x, e.y)
        });
    }
    // Bends inside a shape the line only has to reach.
    if s.at.is_none() {
        while out.len() > 1 && holds(sr, out[0]) {
            out.remove(0);
        }
    }
    if t.at.is_none() {
        while out.len() > 1 && holds(tr, out[out.len() - 1]) {
            out.pop();
        }
    }
    out
}

/// The four ways out of a box: right, down, left, up.
const OUT: [Vec2; 4] = [
    Vec2::new(1.0, 0.0),
    Vec2::new(0.0, 1.0),
    Vec2::new(-1.0, 0.0),
    Vec2::new(0.0, -1.0),
];

/// Which side of `r` a set place is on.
fn side(r: Rect, p: Point) -> Option<usize> {
    let d = [r.x1 - p.x, r.y1 - p.y, p.x - r.x0, p.y - r.y0];
    let near = (0..4).min_by(|&a, &b| d[a].total_cmp(&d[b]))?;
    // Well inside: any side will do.
    (d[near] <= 1.0f64.max(r.width().min(r.height()) * 0.1)).then_some(near)
}

/// Right angles with no points given: out of one shape, around both, into the other.
fn bends(s: &End, t: &End, (sr, tr): (Rect, Rect), jetty: (f64, f64)) -> Option<Vec<Point>> {
    let gaps = [tr.x0 - sr.x1, tr.y0 - sr.y1, sr.x0 - tr.x1, sr.y0 - tr.y1];
    // The nearer way out along each axis.
    let hor = if gaps[2] >= gaps[0] { 2 } else { 0 };
    let ver = if gaps[3] >= gaps[1] { 3 } else { 1 };
    let (across, along) = (gaps[hor], gaps[ver]);
    // Apart both ways: one bend is enough. Else straight across the gap.
    let (mut a, mut b) = if across > 0.0 && along > 0.0 {
        (hor, (ver + 2) % 4)
    } else if across > 0.0 {
        (hor, (hor + 2) % 4)
    } else {
        (ver, (ver + 2) % 4)
    };
    let set = |e: &End, r: Rect| {
        e.on.as_ref()
            .and(e.at)
            .and_then(|p| side(r, unturned(e, p)))
    };
    let (sa, tb) = (set(s, sr), set(t, tr));
    if let Some(d) = sa {
        a = d;
        if tb.is_none() && across > 0.0 && along > 0.0 {
            // One bend if the way out leads there, else straight in.
            b = if a == hor {
                (ver + 2) % 4
            } else {
                (hor + 2) % 4
            };
        }
    }
    if let Some(d) = tb {
        b = d;
        if sa.is_none() && across > 0.0 && along > 0.0 {
            a = if b == (hor + 2) % 4 { ver } else { hor };
        }
    }
    let from = s.place(sr.center() + OUT[a] * 1e6, true)?;
    let to = t.place(tr.center() + OUT[b] * 1e6, true)?;
    // Room to leave by; half the gap when the shapes face each other closely.
    let facing = (a + 2) % 4 == b;
    let gap = gaps[a];
    let room = |j: f64| {
        if facing && gap > 0.0 {
            j.min(gap / 2.0)
        } else {
            j
        }
    };
    let (ja, jb) = (room(jetty.0), room(jetty.1));
    let (p, q) = (from + OUT[a] * ja, to + OUT[b] * jb);
    let middle = (
        (gaps[0].max(gaps[2]) > 0.0).then(|| (sr.x1.min(tr.x1) + sr.x0.max(tr.x0)) / 2.0),
        (gaps[1].max(gaps[3]) > 0.0).then(|| (sr.y1.min(tr.y1) + sr.y0.max(tr.y0)) / 2.0),
    );
    let mut way = None;
    for keep in [0.9, 0.0] {
        let walls = [
            sr.inflate(ja * keep, ja * keep),
            tr.inflate(jb * keep, jb * keep),
        ];
        way = search((p, a), (q, b), (sr, tr), (ja, jb), middle, &walls);
        if way.is_some() {
            break;
        }
    }
    let way = way.unwrap_or_else(|| vec![p, Point::new(q.x, p.y), q]);
    let mut out = vec![from];
    out.extend(way);
    out.push(to);
    Some(tidy(out))
}

/// `p` in the shape's own turn.
fn unturned(e: &End, p: Point) -> Point {
    e.on.as_ref().map_or(p, |s| {
        Affine::rotate_about(s.turn, s.rect.center()).inverse() * p
    })
}

/// Without points that repeat or lie on a straight piece.
fn tidy(pts: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_some_and(|l| (*l - p).hypot() < 1e-6) {
            continue;
        }
        if let [.., a, b] = out[..]
            && ((a.x - b.x).abs() < 1e-6 && (b.x - p.x).abs() < 1e-6
                || (a.y - b.y).abs() < 1e-6 && (b.y - p.y).abs() < 1e-6)
        {
            out.pop();
        }
        out.push(p);
    }
    if out.len() == 1 {
        out.push(out[0]);
    }
    out
}

/// A column, a row and the way one heads there.
type Step = (usize, usize, usize);

/// The way with the fewest bends, then the shortest, then the one nearest the middle.
fn search(
    (p, a): (Point, usize),
    (q, b): (Point, usize),
    (sr, tr): (Rect, Rect),
    (ja, jb): (f64, f64),
    middle: (Option<f64>, Option<f64>),
    walls: &[Rect],
) -> Option<Vec<Point>> {
    let lines = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        v
    };
    let mut xs = vec![p.x, q.x, sr.x0 - ja, sr.x1 + ja, tr.x0 - jb, tr.x1 + jb];
    let mut ys = vec![p.y, q.y, sr.y0 - ja, sr.y1 + ja, tr.y0 - jb, tr.y1 + jb];
    xs.extend(middle.0);
    ys.extend(middle.1);
    let (xs, ys) = (lines(xs), lines(ys));
    let find = |v: &[f64], x: f64| v.iter().position(|a| (a - x).abs() < 1e-6);
    let start = (find(&xs, p.x)?, find(&ys, p.y)?, a);
    // Into the other shape: against its way out.
    let goal = (find(&xs, q.x)?, find(&ys, q.y)?, (b + 2) % 4);
    let free = |a: Point, b: Point| {
        let r = Rect::from_points(a, b);
        walls.iter().all(|w| {
            r.x1 <= w.x0 + 1e-6 || r.x0 >= w.x1 - 1e-6 || r.y1 <= w.y0 + 1e-6 || r.y0 >= w.y1 - 1e-6
        })
    };
    // For each place and heading: the cost so far, and the one before it.
    let mut best: HashMap<Step, (u64, Step)> = HashMap::new();
    let mut heap = BinaryHeap::new();
    best.insert(start, (0, start));
    heap.push(Reverse((0u64, start)));
    while let Some(Reverse((cost, at))) = heap.pop() {
        if best.get(&at).is_some_and(|b| b.0 < cost) {
            continue;
        }
        if at == goal {
            let mut back = vec![at];
            let mut k = at;
            while k != start {
                k = best[&k].1;
                back.push(k);
            }
            return Some(
                back.iter()
                    .rev()
                    .map(|k| Point::new(xs[k.0], ys[k.1]))
                    .collect(),
            );
        }
        let (i, j, d) = at;
        let here = Point::new(xs[i], ys[j]);
        for turn in [0, 1, 3] {
            let d2 = (d + turn) % 4;
            let to = match d2 {
                0 if i + 1 < xs.len() => (i + 1, j),
                1 if j + 1 < ys.len() => (i, j + 1),
                2 if i > 0 => (i - 1, j),
                3 if j > 0 => (i, j - 1),
                _ => continue,
            };
            // Turning on the spot reaches the goal's direction.
            let there = Point::new(xs[to.0], ys[to.1]);
            if turn != 0 && (i, j) == (goal.0, goal.1) && d2 == goal.2 {
                let c = cost + 1_000_000;
                if best.get(&goal).is_none_or(|b| c < b.0) {
                    best.insert(goal, (c, at));
                    heap.push(Reverse((c, goal)));
                }
                continue;
            }
            if !free(here, there) {
                continue;
            }
            let long = (there - here).hypot();
            let aside = if d2 % 2 == 0 {
                middle.1.map_or(0.0, |m| (here.y - m).abs())
            } else {
                middle.0.map_or(0.0, |m| (here.x - m).abs())
            };
            let step = long * 100.0
                + if turn == 0 { 0.0 } else { 1_000_000.0 }
                + (aside.min(1000.0) * long.min(1000.0)) / 1000.0;
            let c = cost.saturating_add(step.clamp(0.0, 1e15) as u64);
            let key = (to.0, to.1, d2);
            if best.get(&key).is_none_or(|b| c < b.0) {
                best.insert(key, (c, at));
                heap.push(Reverse((c, key)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(x: f64, y: f64, w: f64, h: f64) -> End {
        End {
            on: Some(Site {
                rect: Rect::new(x, y, x + w, y + h),
                turn: 0.0,
                border: Border::Box,
            }),
            at: None,
        }
    }

    fn free(x: f64, y: f64) -> End {
        End {
            on: None,
            at: Some(Point::new(x, y)),
        }
    }

    fn pts(way: Way, s: &End, t: &End, hints: &[(f64, f64)]) -> Vec<(f64, f64)> {
        let h: Vec<Point> = hints.iter().copied().map(Point::from).collect();
        route(way, s, t, &h)
            .unwrap()
            .iter()
            .map(|p| ((p.x * 10.0).round() / 10.0, (p.y * 10.0).round() / 10.0))
            .collect()
    }

    const SQUARE: Way = Way::Square(20.0, 20.0);

    #[test]
    fn straight_lines_end_at_the_border() {
        let (a, b) = (on(0.0, 0.0, 100.0, 40.0), on(200.0, 0.0, 100.0, 40.0));
        assert_eq!(
            pts(Way::Straight, &a, &b, &[]),
            [(100.0, 20.0), (200.0, 20.0)]
        );
        assert_eq!(
            pts(Way::Straight, &a, &free(50.0, 90.0), &[]),
            [(50.0, 40.0), (50.0, 90.0)]
        );
        let mut round = a.clone();
        round.on.as_mut().unwrap().border = Border::Ellipse;
        let p = route(Way::Straight, &round, &free(100.0, 60.0), &[]).unwrap()[0];
        let e = ((p.x - 50.0) / 50.0).powi(2) + ((p.y - 20.0) / 20.0).powi(2);
        assert!((e - 1.0).abs() < 1e-9, "{p:?}");
    }

    #[test]
    fn one_bend_between_shapes_apart_both_ways() {
        let (a, b) = (on(20.0, 20.0, 50.0, 40.0), on(110.0, 120.0, 50.0, 40.0));
        assert_eq!(
            pts(SQUARE, &a, &b, &[]),
            [(70.0, 40.0), (135.0, 40.0), (135.0, 120.0)]
        );
    }

    #[test]
    fn a_jog_in_the_middle() {
        let (a, b) = (on(0.0, 0.0, 100.0, 40.0), on(200.0, 20.0, 100.0, 40.0));
        assert_eq!(
            pts(SQUARE, &a, &b, &[]),
            [(100.0, 20.0), (150.0, 20.0), (150.0, 40.0), (200.0, 40.0)]
        );
        // Straight when they are level, and through a gap too small for the usual room.
        let c = on(110.0, 0.0, 50.0, 40.0);
        assert_eq!(pts(SQUARE, &a, &c, &[]), [(100.0, 20.0), (110.0, 20.0)]);
    }

    #[test]
    fn set_places_go_around() {
        // Out of the top of one, into the right of the other.
        let mut a = on(300.0, 220.0, 120.0, 60.0);
        a.at = Some(Point::new(360.0, 220.0));
        let mut b = on(60.0, 110.0, 120.0, 60.0);
        b.at = Some(Point::new(180.0, 140.0));
        assert_eq!(
            pts(SQUARE, &a, &b, &[]),
            [(360.0, 220.0), (360.0, 140.0), (180.0, 140.0)]
        );
        // Both ways out on the same side: around.
        let mut a = on(0.0, 0.0, 100.0, 40.0);
        a.at = Some(Point::new(100.0, 20.0));
        let mut b = on(0.0, 100.0, 100.0, 40.0);
        b.at = Some(Point::new(100.0, 120.0));
        assert_eq!(
            pts(SQUARE, &a, &b, &[]),
            [(100.0, 20.0), (120.0, 20.0), (120.0, 120.0), (100.0, 120.0)]
        );
    }

    #[test]
    fn points_on_the_way() {
        assert_eq!(
            pts(
                SQUARE,
                &free(800.0, 120.0),
                &free(1000.0, 220.0),
                &[(900.0, 120.0), (900.0, 220.0)]
            ),
            [
                (800.0, 120.0),
                (900.0, 120.0),
                (900.0, 220.0),
                (1000.0, 220.0)
            ]
        );
        // Beside two shapes: out to them and back.
        let (a, b) = (on(0.0, 0.0, 100.0, 40.0), on(0.0, 100.0, 100.0, 40.0));
        assert_eq!(
            pts(SQUARE, &a, &b, &[(150.0, 20.0), (150.0, 120.0)]),
            [(100.0, 20.0), (150.0, 20.0), (150.0, 120.0), (100.0, 120.0)]
        );
    }

    #[test]
    fn elbows_and_entities() {
        let (a, b) = (on(0.0, 0.0, 50.0, 40.0), on(90.0, 100.0, 50.0, 40.0));
        assert_eq!(
            pts(Way::Elbow(true), &a, &b, &[]),
            [(25.0, 40.0), (25.0, 70.0), (115.0, 70.0), (115.0, 100.0)]
        );
        assert_eq!(
            pts(Way::Elbow(false), &a, &b, &[]),
            [(50.0, 20.0), (70.0, 20.0), (70.0, 120.0), (90.0, 120.0)]
        );
        assert_eq!(
            pts(Way::Entity(10.0), &a, &b, &[]),
            [(50.0, 20.0), (60.0, 20.0), (80.0, 120.0), (90.0, 120.0)]
        );
    }

    #[test]
    fn shapes_over_each_other_still_get_a_line() {
        let a = on(0.0, 0.0, 100.0, 100.0);
        for b in [
            on(20.0, 20.0, 30.0, 30.0),
            a.clone(),
            on(50.0, 50.0, 0.0, 0.0),
        ] {
            let p = route(SQUARE, &a, &b, &[]).unwrap();
            assert!(p.len() >= 2 && p.iter().all(|p| p.x.is_finite()));
        }
    }
}
