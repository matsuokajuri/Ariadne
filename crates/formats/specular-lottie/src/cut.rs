//! Areas put together: union, difference, intersection and the parts only one side has.
//! Curves are flattened; crossing lines are split where they meet, each piece is asked what
//! lies on its two sides, and the pieces with the result on one side only are its outline.

use std::collections::HashMap;

use specular_drawpage::BezPath;
use specular_drawpage::kurbo::{self, PathEl};

use crate::prop::Bez;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    Add,
    Subtract,
    Intersect,
    Exclude,
}

/// Steps of the grid all points are put on, to a unit.
const GRID: f64 = 512.0;
/// Furthest a point may be: beyond it the products of the grid's numbers get too large.
const FAR: f64 = 1e9;
/// Most lines put together; more are too slow for a moving picture.
const MOST: usize = 12_000;

type P = (i64, i64);

/// A line and the area it bounds.
struct Edge {
    a: P,
    b: P,
    part: usize,
}

fn edges(parts: &[BezPath]) -> Vec<Edge> {
    let mut out = Vec::new();
    for (part, p) in parts.iter().enumerate() {
        let snap = |p: kurbo::Point| ((p.x * GRID).round() as i64, (p.y * GRID).round() as i64);
        let (mut first, mut at) = ((0, 0), (0, 0));
        let mut line = |a: P, b: P| {
            if a != b {
                out.push(Edge { a, b, part });
            }
        };
        kurbo::flatten(p.iter(), 0.05, |el| match el {
            PathEl::MoveTo(p) => {
                line(at, first);
                first = snap(p);
                at = first;
            }
            PathEl::LineTo(p) => {
                let p = snap(p);
                line(at, p);
                at = p;
            }
            PathEl::ClosePath => {
                line(at, first);
                at = first;
            }
            _ => {}
        });
        line(at, first);
    }
    out
}

/// Where the lines meet, besides their own ends: points to split each one at.
fn meet(p: &Edge, q: &Edge, on_p: &mut Vec<P>, on_q: &mut Vec<P>) {
    let f = |p: P| (p.0 as f64, p.1 as f64);
    let ((ax, ay), (bx, by)) = (f(p.a), f(p.b));
    let ((cx, cy), (dx, dy)) = (f(q.a), f(q.b));
    let (rx, ry, sx, sy) = (bx - ax, by - ay, dx - cx, dy - cy);
    let cross = rx * sy - ry * sx;
    let off = (cx - ax) * ry - (cy - ay) * rx;
    if cross == 0.0 {
        // Along the same line: the ends of one within the other.
        if off == 0.0 {
            let within = |v: P, e: &Edge| {
                v != e.a
                    && v != e.b
                    && v.0 >= e.a.0.min(e.b.0)
                    && v.0 <= e.a.0.max(e.b.0)
                    && v.1 >= e.a.1.min(e.b.1)
                    && v.1 <= e.a.1.max(e.b.1)
            };
            on_p.extend([q.a, q.b].into_iter().filter(|v| within(*v, p)));
            on_q.extend([p.a, p.b].into_iter().filter(|v| within(*v, q)));
        }
        return;
    }
    let t = ((cx - ax) * sy - (cy - ay) * sx) / cross;
    let u = off / cross;
    if !(0.0..=1.0).contains(&t) || !(0.0..=1.0).contains(&u) {
        return;
    }
    let at = ((ax + rx * t).round() as i64, (ay + ry * t).round() as i64);
    if at != p.a && at != p.b {
        on_p.push(at);
    }
    if at != q.a && at != q.b {
        on_q.push(at);
    }
}

/// `edges` with none crossing another, up to the rounding of the grid.
fn split(edges: Vec<Edge>) -> Vec<Edge> {
    let mut order: Vec<usize> = (0..edges.len()).collect();
    order.sort_by_key(|&i| edges[i].a.0.min(edges[i].b.0));
    let mut cuts: Vec<Vec<P>> = edges.iter().map(|_| Vec::new()).collect();
    let mut live: Vec<usize> = Vec::new();
    for &i in &order {
        let e = &edges[i];
        let from = e.a.0.min(e.b.0);
        live.retain(|&k| edges[k].a.0.max(edges[k].b.0) >= from);
        let (y0, y1) = (e.a.1.min(e.b.1), e.a.1.max(e.b.1));
        for &k in &live {
            let o = &edges[k];
            if o.a.1.min(o.b.1) > y1 || o.a.1.max(o.b.1) < y0 {
                continue;
            }
            let (mut x, mut y) = (Vec::new(), Vec::new());
            meet(e, o, &mut x, &mut y);
            cuts[i].append(&mut x);
            cuts[k].append(&mut y);
        }
        live.push(i);
    }
    let mut out = Vec::with_capacity(edges.len());
    for (e, mut c) in edges.into_iter().zip(cuts) {
        let far = |p: &P| {
            let (x, y) = ((p.0 - e.a.0) as f64, (p.1 - e.a.1) as f64);
            x * x + y * y
        };
        c.sort_by(|p, q| far(p).total_cmp(&far(q)));
        let mut at = e.a;
        for p in c.into_iter().chain([e.b]) {
            if p != at {
                out.push(Edge {
                    a: at,
                    b: p,
                    part: e.part,
                });
                at = p;
            }
        }
    }
    out
}

/// Bands of the plane, each with the lines that touch it.
struct Bands {
    low: i64,
    high: i64,
    of: Vec<Vec<usize>>,
}

impl Bands {
    fn new(lines: &[(P, P)], pick: impl Fn(P) -> i64) -> Bands {
        let ends = lines.iter().flat_map(|(a, b)| [pick(*a), pick(*b)]);
        let (low, high) = ends.fold((i64::MAX, i64::MIN), |(l, h), v| (l.min(v), h.max(v)));
        let mut b = Bands {
            low,
            high,
            of: vec![Vec::new(); 256],
        };
        for (i, (p, q)) in lines.iter().enumerate() {
            let (x, y) = (b.band(pick(*p)), b.band(pick(*q)));
            for k in x.min(y)..=x.max(y) {
                b.of[k].push(i);
            }
        }
        b
    }

    fn band(&self, v: i64) -> usize {
        let wide = (self.high - self.low + 1).max(1);
        ((v - self.low) * 256 / wide).clamp(0, 255) as usize
    }
}

/// `parts` put together, as closed outlines with the inside always on the same hand.
pub(crate) fn combine(parts: &[BezPath], how: How) -> Option<Vec<Bez>> {
    let near = |p: &BezPath| {
        let b = p.control_box();
        [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.abs() <= FAR)
    };
    if !parts.iter().filter(|p| !p.elements().is_empty()).all(near) {
        return None;
    }
    let found = edges(parts);
    if found.len() > MOST {
        return None;
    }
    // The same line of several areas is one, with what each area turns there.
    let mut lines: Vec<(P, P)> = Vec::new();
    let mut turns: Vec<Vec<(usize, i32)>> = Vec::new();
    let mut seen: HashMap<(P, P), usize> = HashMap::new();
    for e in split(found) {
        let (key, by) = if e.a < e.b {
            ((e.a, e.b), 1)
        } else {
            ((e.b, e.a), -1)
        };
        let i = *seen.entry(key).or_insert_with(|| {
            lines.push(key);
            turns.push(Vec::new());
            lines.len() - 1
        });
        match turns[i].iter_mut().find(|t| t.0 == e.part) {
            Some(t) => t.1 += by,
            None => turns[i].push((e.part, by)),
        }
    }
    let rows = Bands::new(&lines, |p| p.1);
    let columns = Bands::new(&lines, |p| p.0);
    let inside = |w: &[i32]| match how {
        How::Add => w.iter().any(|w| *w != 0),
        How::Subtract => w[0] != 0 && w[1..].iter().all(|w| *w == 0),
        How::Intersect => w.iter().all(|w| *w != 0),
        How::Exclude => w.iter().filter(|w| **w != 0).count() % 2 == 1,
    };
    // Lines of the result, the inside to the left of each (y down: to its right by eye).
    let mut from: HashMap<P, Vec<P>> = HashMap::new();
    let mut w = vec![0i32; parts.len()];
    for (i, &(a, b)) in lines.iter().enumerate() {
        w.fill(0);
        // From the middle of the line straight on to the edge of the plane, across it.
        let level = (b.1 - a.1).abs() >= (b.0 - a.0).abs();
        let (mx, my) = ((a.0 + b.0) as f64 / 2.0, (a.1 + b.1) as f64 / 2.0);
        let near = if level {
            &rows.of[rows.band(my.floor() as i64)]
        } else {
            &columns.of[columns.band(mx.floor() as i64)]
        };
        for &k in near {
            if k == i {
                continue;
            }
            let (p, q) = lines[k];
            let ((px, py), (qx, qy)) = ((p.0 as f64, p.1 as f64), (q.0 as f64, q.1 as f64));
            let way = if level {
                if (py <= my) == (qy <= my) || px + (qx - px) * (my - py) / (qy - py) <= mx {
                    continue;
                }
                if qy > py { 1 } else { -1 }
            } else {
                if (px <= mx) == (qx <= mx) || py + (qy - py) * (mx - px) / (qx - px) <= my {
                    continue;
                }
                // Seen along y the turning is the other way.
                if qx > px { -1 } else { 1 }
            };
            for &(part, by) in &turns[k] {
                w[part] += by * way;
            }
        }
        // `w` is beyond the line (+x or +y of it); on this side its own turning counts too.
        let beyond = inside(&w);
        let way = if level {
            if b.1 > a.1 { 1 } else { -1 }
        } else if b.0 > a.0 {
            -1
        } else {
            1
        };
        for &(part, by) in &turns[i] {
            w[part] += by * way;
        }
        let here = inside(&w);
        if here == beyond {
            continue;
        }
        // Heading +y has beyond (+x) on one hand, heading +x has beyond (+y) on the other.
        let ahead = if level { b.1 > a.1 } else { b.0 < a.0 };
        let (s, e) = if ahead == here { (a, b) } else { (b, a) };
        from.entry(s).or_default().push(e);
    }
    Some(rings(from))
}

/// Follows the lines round.
fn rings(mut from: HashMap<P, Vec<P>>) -> Vec<Bez> {
    let mut starts: Vec<P> = from.keys().copied().collect();
    starts.sort_unstable();
    let mut out = Vec::new();
    for s in starts {
        while let Some(mut next) = from.get_mut(&s).and_then(Vec::pop) {
            let mut ring = vec![s];
            let mut prev = s;
            while next != s {
                ring.push(next);
                let Some(ways) = from.get_mut(&next) else {
                    break;
                };
                // Several ways on: the sharpest turn keeps the rings apart.
                let back = ((prev.1 - next.1) as f64).atan2((prev.0 - next.0) as f64);
                let turn = |p: &P| {
                    let a = ((p.1 - next.1) as f64).atan2((p.0 - next.0) as f64) - back;
                    a.rem_euclid(std::f64::consts::TAU)
                };
                let Some(k) =
                    (0..ways.len()).min_by(|&a, &b| turn(&ways[a]).total_cmp(&turn(&ways[b])))
                else {
                    break;
                };
                prev = next;
                next = ways.swap_remove(k);
            }
            if ring.len() > 2 {
                let v = straight(&ring);
                out.push(Bez::lines(v, true));
            }
        }
    }
    out
}

/// The corners of a ring, points along a line left out.
fn straight(ring: &[P]) -> Vec<[f64; 2]> {
    let n = ring.len();
    let keep = |i: usize| {
        let (a, b, c) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        (b.0 - a.0) * (c.1 - b.1) != (b.1 - a.1) * (c.0 - b.0)
    };
    (0..n)
        .filter(|&i| keep(i))
        .map(|i| [ring[i].0 as f64 / GRID, ring[i].1 as f64 / GRID])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_drawpage::{Rect, Shape};

    fn area(b: &[Bez]) -> f64 {
        let mut p = BezPath::new();
        for b in b {
            b.draw(&mut p);
        }
        p.area().abs()
    }

    #[test]
    fn squares_go_together() {
        let sq = |x: f64, y: f64, s: f64| Rect::new(x, y, x + s, y + s).to_path(0.1);
        let two = [sq(0.0, 0.0, 10.0), sq(5.0, 5.0, 10.0)];
        let of = |h| area(&combine(&two, h).unwrap());
        assert_eq!(of(How::Add), 175.0);
        assert_eq!(of(How::Subtract), 75.0);
        assert_eq!(of(How::Intersect), 25.0);
        assert_eq!(of(How::Exclude), 150.0);
        // Side by side, one edge the same: one rectangle.
        let next = [sq(0.0, 0.0, 10.0), sq(10.0, 0.0, 10.0)];
        let u = combine(&next, How::Add).unwrap();
        assert_eq!((u.len(), u[0].v.len()), (1, 4));
        // One in the other is a hole.
        let hole = [sq(0.0, 0.0, 10.0), sq(2.0, 2.0, 5.0)];
        let h = combine(&hole, How::Subtract).unwrap();
        assert_eq!((h.len(), area(&h)), (2, 75.0));
        assert!(combine(&two[..1], How::Subtract).unwrap().len() == 1);
    }

    #[test]
    fn circles_too() {
        let c = |x: f64| kurbo::Circle::new((x, 0.0), 100.0).to_path(0.01);
        let two = [c(0.0), c(100.0)];
        // The lens of two circles, each through the other's middle.
        let lens = 100.0f64.powi(2) * (2.0 * std::f64::consts::PI / 3.0 - 3f64.sqrt() / 2.0);
        let got = area(&combine(&two, How::Intersect).unwrap());
        assert!((got - lens).abs() / lens < 0.005, "{got} {lens}");
        let all = area(&combine(&two, How::Add).unwrap());
        let whole = 2.0 * std::f64::consts::PI * 1e4 - lens;
        assert!((all - whole).abs() / whole < 0.005, "{all} {whole}");
    }
}
