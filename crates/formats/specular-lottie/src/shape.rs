//! Shape groups: figures, what is done to them (trims, rounded corners, zig-zags, …) and
//! what they are painted with.
//!
//! A group's list goes from top to bottom. A figure joins the paths of its group and of the
//! groups around it; a change applies to every path before it, however painted; a paint
//! takes the paths before it; a repeater copies all that is before it.

use specular_drawpage::kurbo::{self, ParamCurve, ParamCurveArclen};
use specular_drawpage::{Affine, BezPath, Cap, Join, Op, Paint, Point, Shape, Stroke};

use crate::cut::{How, combine};
use crate::prop::Bez;
use crate::render::{gradient_paint, lined, matrix, uneven};
use crate::{Item, MAX_DEPTH, colour01};

/// A control point's distance that makes four curves a circle.
const ROUND: f64 = 0.5519;
/// Most copies a repeater makes, and most paints of one layer in all.
const MOST_COPIES: usize = 1000;
const MOST_DRAWS: usize = 20_000;

/// How a line is drawn.
#[derive(Clone, Debug)]
struct Line {
    width: f64,
    cap: u8,
    join: u8,
    miter: f64,
    dashes: Vec<f64>,
    offset: f64,
}

/// A paint and the paths it takes.
#[derive(Clone, Debug)]
struct Draw {
    paths: Vec<usize>,
    /// Where the paint was given: gradients and line widths are in its measure.
    m: Affine,
    paint: Paint,
    even_odd: bool,
    line: Option<Line>,
}

/// The paths of a layer (in its own measure times the layer's matrix) and its paints.
#[derive(Default)]
pub(crate) struct Shapes {
    paths: Vec<Vec<Bez>>,
    /// Top to bottom.
    draws: Vec<Draw>,
}

fn rect(c: Point, s: Point, round: f64) -> Bez {
    let (x, y) = (s.x / 2.0, s.y / 2.0);
    let r = round.min(x.abs()).min(y.abs()).max(0.0);
    let mut b = Bez {
        closed: true,
        ..Bez::default()
    };
    // From below the top right corner down and round.
    if r <= 0.0 {
        return Bez::lines(
            vec![
                [c.x + x, c.y - y],
                [c.x + x, c.y + y],
                [c.x - x, c.y + y],
                [c.x - x, c.y - y],
            ],
            true,
        );
    }
    let t = r * ROUND;
    let o = [0.0; 2];
    b.push([c.x + x, c.y - y + r], [0.0, -t], o);
    b.push([c.x + x, c.y + y - r], o, [0.0, t]);
    b.push([c.x + x - r, c.y + y], [t, 0.0], o);
    b.push([c.x - x + r, c.y + y], o, [-t, 0.0]);
    b.push([c.x - x, c.y + y - r], [0.0, t], o);
    b.push([c.x - x, c.y - y + r], o, [0.0, -t]);
    b.push([c.x - x + r, c.y - y], [-t, 0.0], o);
    b.push([c.x + x - r, c.y - y], o, [t, 0.0]);
    b
}

fn ellipse(c: Point, s: Point) -> Bez {
    let (x, y) = (s.x / 2.0, s.y / 2.0);
    let (tx, ty) = (x * ROUND, y * ROUND);
    let mut b = Bez {
        closed: true,
        ..Bez::default()
    };
    // From the top, clockwise.
    b.push([c.x, c.y - y], [-tx, 0.0], [tx, 0.0]);
    b.push([c.x + x, c.y], [0.0, -ty], [0.0, ty]);
    b.push([c.x, c.y + y], [tx, 0.0], [-tx, 0.0]);
    b.push([c.x - x, c.y], [0.0, ty], [0.0, -ty]);
    b
}

/// A star, or a polygon without `inner`: radius and roundness of each kind of point.
fn star(c: Point, points: f64, turn: f64, outer: (f64, f64), inner: Option<(f64, f64)>) -> Bez {
    let n = points.floor().clamp(1.0, 1000.0) as usize * if inner.is_some() { 2 } else { 1 };
    let mut b = Bez {
        closed: true,
        ..Bez::default()
    };
    for k in 0..n {
        let a = (turn - 90.0).to_radians() + std::f64::consts::TAU * k as f64 / n as f64;
        let (r, round) = match inner {
            Some(i) if k % 2 == 1 => i,
            _ => outer,
        };
        // A part of the way round the circle, along it.
        let t = std::f64::consts::TAU * r / (n as f64 * if inner.is_some() { 2.0 } else { 4.0 })
            * round
            / 100.0;
        let (x, y) = (a.cos(), a.sin());
        b.push([c.x + r * x, c.y + r * y], [y * t, -x * t], [-y * t, x * t]);
    }
    b
}

/// Rounds the corners between straight lines, at most half of either.
fn rounded(b: &Bez, r: f64) -> Bez {
    let n = b.v.len();
    if n < 2 || r <= 0.0 {
        return b.clone();
    }
    let mut out = Bez {
        closed: b.closed,
        ..Bez::default()
    };
    for k in 0..n {
        let (v, i, o) = (b.v[k], b.i[k], b.o[k]);
        let end = !b.closed && (k == 0 || k == n - 1);
        if end || i != [0.0; 2] || o != [0.0; 2] {
            out.push(v, i, o);
            continue;
        }
        let towards = |w: [f64; 2]| {
            let d = [w[0] - v[0], w[1] - v[1]];
            let l = d[0].hypot(d[1]);
            let k = if l > 0.0 { (l / 2.0).min(r) / l } else { 0.0 };
            [d[0] * k, d[1] * k]
        };
        let (a, c) = (towards(b.v[(k + n - 1) % n]), towards(b.v[(k + 1) % n]));
        let back = |d: [f64; 2]| [-d[0] * ROUND, -d[1] * ROUND];
        out.push([v[0] + a[0], v[1] + a[1]], [0.0; 2], back(a));
        out.push([v[0] + c[0], v[1] + c[1]], back(c), [0.0; 2]);
    }
    out
}

/// Draws the vertices in and the curves out, or the other way.
fn puckered(b: &Bez, amount: f64) -> Bez {
    let n = b.v.len();
    if n == 0 {
        return b.clone();
    }
    let sum = b.v.iter().fold([0.0; 2], |s, v| [s[0] + v[0], s[1] + v[1]]);
    let c = [sum[0] / n as f64, sum[1] / n as f64];
    let k = amount / 100.0;
    let mut out = b.clone();
    for j in 0..n {
        let v = b.v[j];
        let w = [v[0] + (c[0] - v[0]) * k, v[1] + (c[1] - v[1]) * k];
        let pull = |t: [f64; 2]| {
            let p = [v[0] + t[0], v[1] + t[1]];
            let q = [p[0] - (c[0] - p[0]) * k, p[1] - (c[1] - p[1]) * k];
            [q[0] - w[0], q[1] - w[1]]
        };
        out.v[j] = w;
        out.i[j] = pull(b.i[j]);
        out.o[j] = pull(b.o[j]);
    }
    out
}

/// Ridges of `size` along every segment, `ridges` of them, pointed or smooth.
fn zigzag(b: &Bez, size: f64, ridges: usize, smooth: bool) -> Bez {
    let curves = b.curves();
    let n = b.v.len();
    let mut out = Bez {
        closed: b.closed,
        ..Bez::default()
    };
    if curves.is_empty() {
        return b.clone();
    }
    let part = 1.0 / ((ridges + 1) as f64 * 2.0);
    let far = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    // `d`: which way the line goes on; `before` and `after` the lengths of its tangents.
    let mut put = |p: [f64; 2], d: [f64; 2], side: f64, before: f64, after: f64| {
        let l = d[0].hypot(d[1]);
        let d = if l > 0.0 {
            [d[0] / l, d[1] / l]
        } else {
            [0.0; 2]
        };
        let at = [p[0] - d[1] * size * side, p[1] + d[0] * size * side];
        out.push(
            at,
            [-d[0] * before, -d[1] * before],
            [d[0] * after, d[1] * after],
        );
    };
    let corner = |k: usize| {
        let (p, q) = (b.v[(k + n - 1) % n], b.v[(k + 1) % n]);
        let (p, q) = match (b.closed, k) {
            (false, 0) => (b.v[0], q),
            (false, k) if k == n - 1 => (p, b.v[k]),
            _ => (p, q),
        };
        let v = b.v[k];
        let s = if smooth { part } else { 0.0 };
        ([q[0] - p[0], q[1] - p[1]], far(v, p) * s, far(v, q) * s)
    };
    let mut side = -1.0;
    let (d, i, o) = corner(0);
    put(b.v[0], d, side, i, o);
    for (k, c) in curves.iter().enumerate() {
        let s = if smooth {
            far([c.p0.x, c.p0.y], [c.p3.x, c.p3.y]) * part
        } else {
            0.0
        };
        for r in 1..=ridges {
            side = -side;
            let t = r as f64 / (ridges + 1) as f64;
            let (a, z) = (c.eval((t - 1e-3).max(0.0)), c.eval((t + 1e-3).min(1.0)));
            let p = c.eval(t);
            put([p.x, p.y], [z.x - a.x, z.y - a.y], side, s, s);
        }
        side = -side;
        let to = k + 1;
        if to < n {
            let (d, i, o) = corner(to);
            put(b.v[to], d, side, i, o);
        }
    }
    out
}

/// Turns the points about `c`, those near it further than those far from it.
fn twisted(b: &Bez, angle: f64, c: Point) -> Bez {
    // Curves in short pieces, so that straight lines can bend.
    let mut pieces = Vec::new();
    for s in b.curves() {
        for k in 0..8 {
            pieces.push(s.subsegment(f64::from(k) / 8.0..f64::from(k + 1) / 8.0));
        }
    }
    let far =
        b.v.iter()
            .map(|v| (v[0] - c.x).hypot(v[1] - c.y))
            .fold(0.0, f64::max);
    if far <= 0.0 || pieces.is_empty() {
        return b.clone();
    }
    let turn = |p: Point| {
        let d = p - c;
        let a = angle.to_radians() * (1.0 - (d.hypot() / far).min(1.0));
        c + kurbo::Vec2::new(d.x * a.cos() - d.y * a.sin(), d.x * a.sin() + d.y * a.cos())
    };
    for s in &mut pieces {
        *s = kurbo::CubicBez::new(turn(s.p0), turn(s.p1), turn(s.p2), turn(s.p3));
    }
    let mut out = Bez::from_curves(&pieces);
    out.closed = b.closed;
    out
}

/// The parts of the way round that a trim leaves, as fractions; nothing when it leaves all.
fn left(start: f64, end: f64, offset: f64) -> Option<Vec<(f64, f64)>> {
    let (s, e) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
    let (s, e) = (s.min(e), s.max(e));
    if e - s >= 1.0 - 1e-9 {
        return None;
    }
    if e - s <= 1e-9 {
        return Some(Vec::new());
    }
    let from = (s + offset).rem_euclid(1.0);
    let to = from + (e - s);
    Some(if to <= 1.0 + 1e-9 {
        vec![(from, to.min(1.0))]
    } else {
        vec![(from, 1.0), (0.0, to - 1.0)]
    })
}

/// How exactly lengths are measured.
const EXACT: f64 = 0.01;

/// The pieces of one path between lengths `a` and `b` for each of `parts`; the end of a
/// closed one runs on into its start.
fn cut_out(p: &Bez, lengths: &[f64], parts: &[(f64, f64)]) -> Vec<Bez> {
    let curves = p.curves();
    let mut runs: Vec<Vec<kurbo::CubicBez>> = Vec::new();
    for &(a, b) in parts {
        let mut run = Vec::new();
        let mut at = 0.0;
        for (c, l) in curves.iter().zip(lengths) {
            let (from, to) = (at, at + l);
            at = to;
            if *l <= 0.0 || to <= a || from >= b {
                continue;
            }
            let t = |d: f64| match d {
                d if d <= from => 0.0,
                d if d >= to => 1.0,
                d => c.inv_arclen(d - from, EXACT),
            };
            run.push(c.subsegment(t(a)..t(b)));
        }
        if !run.is_empty() {
            runs.push(run);
        }
    }
    let whole: f64 = lengths.iter().sum();
    let joins = p.closed
        && runs.len() == 2
        && parts.len() == 2
        && parts[0].1 >= whole - 1e-6
        && parts[1].0 <= 0.0;
    if joins {
        let second = runs.pop().unwrap_or_default();
        runs[0].extend(second);
    }
    runs.iter().map(|r| Bez::from_curves(r)).collect()
}

/// Trims paths; `parts` as fractions of each, or of all one after the other.
fn trimmed(all: &mut [&mut Vec<Bez>], parts: &[(f64, f64)], together: bool) {
    let measure = |p: &Bez| -> Vec<f64> { p.curves().iter().map(|c| c.arclen(EXACT)).collect() };
    if !together {
        for paths in all.iter_mut() {
            **paths = paths
                .iter()
                .flat_map(|p| {
                    let l = measure(p);
                    let whole: f64 = l.iter().sum();
                    let parts: Vec<_> = parts.iter().map(|(a, b)| (a * whole, b * whole)).collect();
                    cut_out(p, &l, &parts)
                })
                .collect();
        }
        return;
    }
    let lengths: Vec<Vec<Vec<f64>>> = all
        .iter()
        .map(|paths| paths.iter().map(measure).collect())
        .collect();
    let whole: f64 = lengths.iter().flatten().flatten().sum();
    let mut at = 0.0;
    for (paths, lengths) in all.iter_mut().zip(&lengths) {
        let mut out = Vec::new();
        for (p, l) in paths.iter().zip(lengths) {
            let own: f64 = l.iter().sum();
            let parts: Vec<_> = parts
                .iter()
                .map(|(a, b)| ((a * whole - at).max(0.0), (b * whole - at).min(own)))
                .filter(|(a, b)| b > a)
                .collect();
            at += own;
            out.extend(cut_out(p, l, &parts));
        }
        **paths = out;
    }
}

fn path_of(b: &[Bez]) -> BezPath {
    let mut p = BezPath::new();
    for b in b {
        b.draw(&mut p);
    }
    p
}

fn joined(j: u8) -> Join {
    match j {
        1 => Join::Miter,
        3 => Join::Bevel,
        _ => Join::Round,
    }
}

/// The outline moved out by `d` (in, when negative).
fn offset(b: &[Bez], d: f64, join: u8, miter: f64) -> Option<Vec<Bez>> {
    let p = path_of(b);
    let style = Stroke::new(2.0 * d.abs())
        .with_join(joined(join))
        .with_miter_limit(miter.max(1.0))
        .with_caps(Cap::Butt);
    let edge = kurbo::stroke(p.iter(), &style, &kurbo::StrokeOpts::default(), 0.05);
    if b.iter().any(|b| !b.closed) {
        return combine(&[edge], How::Add);
    }
    combine(&[p, edge], if d > 0.0 { How::Add } else { How::Subtract })
}

impl Shapes {
    /// What `items` draw at `t`, `m` being where they are; the paths they add.
    pub fn read(
        &mut self,
        items: &[Item],
        m: Affine,
        opacity: f64,
        t: f64,
        depth: usize,
    ) -> Vec<usize> {
        let mut own: Vec<usize> = Vec::new();
        let first = self.draws.len();
        for it in items {
            if self.draws.len() > MOST_DRAWS {
                break;
            }
            match it {
                Item::Group { items, transform } => {
                    if depth >= MAX_DEPTH {
                        continue;
                    }
                    let (gm, go) = transform
                        .as_ref()
                        .map_or((Affine::IDENTITY, 1.0), |tr| matrix(tr, t));
                    let new = self.read(items, m * gm, opacity * go, t, depth + 1);
                    own.extend(new);
                }
                Item::Rect {
                    position,
                    size,
                    round,
                    back,
                } => {
                    let b = rect(position.point(t), size.point(t), round.num(t));
                    own.push(self.figure(b, *back, m));
                }
                Item::Ellipse {
                    position,
                    size,
                    back,
                } => {
                    let b = ellipse(position.point(t), size.point(t));
                    own.push(self.figure(b, *back, m));
                }
                Item::Star(s) => {
                    let outer = (s.outer.num(t), s.outer_round.num(t));
                    let inner = s.star.then(|| (s.inner.num(t), s.inner_round.num(t)));
                    let b = star(
                        s.position.point(t),
                        s.points.num(t),
                        s.rotation.num(t),
                        outer,
                        inner,
                    );
                    own.push(self.figure(b, s.back, m));
                }
                Item::Path(p, back) => own.push(self.figure(p.at(t), *back, m)),
                Item::Fill {
                    colour,
                    opacity: o,
                    even_odd,
                } => {
                    let c = faded(colour01(&colour.at(t)), o.num(t) / 100.0 * opacity);
                    self.paint(&own, m, Paint::Solid(c), *even_odd, None);
                }
                Item::GradientFill {
                    g,
                    opacity: o,
                    even_odd,
                } => {
                    let paint = gradient_paint(g, t, o.num(t) / 100.0 * opacity);
                    self.paint(&own, m, paint, *even_odd, None);
                }
                Item::Stroke {
                    paint,
                    opacity: o,
                    line,
                } => {
                    let o = o.num(t) / 100.0 * opacity;
                    let paint = match &**paint {
                        crate::Ink::Colour(c) => Paint::Solid(faded(colour01(&c.at(t)), o)),
                        crate::Ink::Gradient(g) => gradient_paint(g, t, o),
                    };
                    let dash = |offset: bool| {
                        line.dashes
                            .iter()
                            .filter(move |(n, _)| (*n == 'o') == offset)
                            .map(|(_, v)| v.num(t))
                    };
                    let mut dashes: Vec<f64> = dash(false).map(|v| v.max(0.0)).collect();
                    if dashes.iter().sum::<f64>() <= 1e-3 {
                        dashes.clear();
                    }
                    let style = Line {
                        width: line.width.num(t),
                        cap: line.cap,
                        join: line.join,
                        miter: line.miter,
                        dashes,
                        offset: dash(true).next().unwrap_or(0.0),
                    };
                    if style.width > 0.0 {
                        self.paint(&own, m, paint, false, Some(style));
                    }
                }
                Item::Above => {
                    if let Some(d) = self.draws.pop() {
                        self.draws.insert(first.min(self.draws.len()), d);
                    }
                }
                Item::Trim {
                    start,
                    end,
                    offset,
                    together,
                } => {
                    if let Some(parts) = left(
                        start.num(t) / 100.0,
                        end.num(t) / 100.0,
                        offset.num(t) / 360.0,
                    ) {
                        // The ones before are earlier in the list and on top.
                        let mut some: Vec<&mut Vec<Bez>> = self
                            .paths
                            .iter_mut()
                            .enumerate()
                            .filter(|(i, _)| own.contains(i))
                            .map(|(_, p)| p)
                            .collect();
                        trimmed(&mut some, &parts, *together);
                    }
                }
                Item::Round(r) => {
                    let r = r.num(t);
                    self.change(&own, m, |b| rounded(b, r));
                }
                Item::Pucker(a) => {
                    let a = a.num(t);
                    self.change(&own, m, |b| puckered(b, a));
                }
                Item::Twist { angle, centre } => {
                    let (a, c) = (angle.num(t), centre.point(t));
                    self.change(&own, m, |b| twisted(b, a, c));
                }
                Item::ZigZag {
                    ridges,
                    size,
                    smooth,
                } => {
                    let n = ridges.num(t).round().clamp(0.0, 1000.0) as usize;
                    let (size, smooth) = (size.num(t), smooth.num(t) as i32 == 2);
                    self.change(&own, m, |b| zigzag(b, size, n, smooth));
                }
                Item::Offset {
                    amount,
                    join,
                    miter,
                } => {
                    let d = amount.num(t);
                    if d.abs() > 1e-6 && m.determinant() != 0.0 {
                        let back = m.inverse();
                        for &i in &own {
                            let p: Vec<Bez> = self.paths[i].iter().map(|b| b.moved(back)).collect();
                            if let Some(p) = offset(&p, d, *join, miter.num(t)) {
                                self.paths[i] = p.iter().map(|b| b.moved(m)).collect();
                            }
                        }
                    }
                }
                Item::Merge(how) => {
                    let parts: Vec<BezPath> =
                        own.iter().map(|&i| path_of(&self.paths[i])).collect();
                    let one = match how {
                        Some(how) if !parts.is_empty() => combine(&parts, *how),
                        _ => None,
                    };
                    let one = one.unwrap_or_else(|| {
                        own.iter().flat_map(|&i| self.paths[i].clone()).collect()
                    });
                    self.paths.push(one);
                    own = vec![self.paths.len() - 1];
                }
                Item::Repeat {
                    copies,
                    offset,
                    transform,
                    start,
                    end,
                    above,
                } => {
                    let n = copies.num(t).ceil().clamp(0.0, MOST_COPIES as f64) as usize;
                    let by = offset.num(t);
                    let (from, to) = (start.num(t) / 100.0, end.num(t) / 100.0);
                    let once: Vec<Draw> = self.draws.drain(first..).collect();
                    let back = m.inverse();
                    let mut all = Vec::new();
                    // Drawn from the last of these to the first.
                    for k in 0..n {
                        let k = if *above { n - 1 - k } else { k };
                        let c = m * repeated(transform, t, k as f64 + by) * back;
                        let o = from + (to - from) * k as f64 / n as f64;
                        let mut at = std::collections::HashMap::new();
                        for d in &once {
                            if self.draws.len() > MOST_DRAWS {
                                break;
                            }
                            let mut d = d.clone();
                            for i in &mut d.paths {
                                *i = *at.entry(*i).or_insert_with(|| {
                                    let p = self.paths[*i].iter().map(|b| b.moved(c)).collect();
                                    self.paths.push(p);
                                    self.paths.len() - 1
                                });
                            }
                            d.m = c * d.m;
                            fade(&mut d.paint, o);
                            self.draws.push(d);
                        }
                        for i in &own {
                            all.push(*at.entry(*i).or_insert_with(|| {
                                let p = self.paths[*i].iter().map(|b| b.moved(c)).collect();
                                self.paths.push(p);
                                self.paths.len() - 1
                            }));
                        }
                    }
                    own = all;
                }
            }
        }
        own
    }

    fn figure(&mut self, b: Bez, back: bool, m: Affine) -> usize {
        let b = if back { b.reversed() } else { b };
        self.paths.push(vec![b.moved(m)]);
        self.paths.len() - 1
    }

    fn paint(
        &mut self,
        own: &[usize],
        m: Affine,
        paint: Paint,
        even_odd: bool,
        line: Option<Line>,
    ) {
        self.draws.push(Draw {
            paths: own.to_vec(),
            m,
            paint,
            even_odd,
            line,
        });
    }

    /// Changes the paths before it in the measure of its group.
    fn change(&mut self, own: &[usize], m: Affine, f: impl Fn(&Bez) -> Bez) {
        if m.determinant() == 0.0 || !m.determinant().is_finite() {
            return;
        }
        let back = m.inverse();
        for &i in own {
            for b in &mut self.paths[i] {
                *b = f(&b.moved(back)).moved(m);
            }
        }
    }

    /// All paths as one (letters drawn as shapes).
    pub fn outline(&self) -> BezPath {
        let mut p = BezPath::new();
        for b in self.paths.iter().flatten() {
            b.draw(&mut p);
        }
        p
    }

    /// The paints, bottom first.
    pub fn emit(self, ops: &mut Vec<Op>) {
        for d in self.draws.into_iter().rev() {
            if matches!(d.paint, Paint::Solid(c) if c[3] == 0) {
                continue;
            }
            let mut path = BezPath::new();
            for b in d.paths.iter().flat_map(|&i| &self.paths[i]) {
                b.draw(&mut path);
            }
            if path.elements().len() < 2 {
                continue;
            }
            let paint = placed(d.paint, d.m);
            match d.line {
                None => ops.push(Op::Fill {
                    path,
                    even_odd: d.even_odd,
                    paint,
                }),
                Some(l) => ops.extend(stroked(path, &l, d.m, paint)),
            }
        }
    }
}

fn faded(mut c: [u8; 4], o: f64) -> [u8; 4] {
    c[3] = (f64::from(c[3]) * o).round().clamp(0.0, 255.0) as u8;
    c
}

/// Makes a paint `o` times as opaque.
fn fade(p: &mut Paint, o: f64) {
    match p {
        Paint::Solid(c) => *c = faded(*c, o),
        Paint::Linear { stops, .. } | Paint::Radial { stops, .. } | Paint::Focal { stops, .. } => {
            for s in stops {
                s.color = faded(s.color, o);
            }
        }
        Paint::Image { .. } => {}
    }
}

/// A paint given in the measure of `m`.
pub(crate) fn placed(p: Paint, m: Affine) -> Paint {
    match p {
        Paint::Linear { start, end, stops } => {
            // The colours stay square to the line only where nothing is slanted: move the
            // end so that they lie as they would after `m`.
            let (a, b) = (m * start, m * end);
            let across = m * (start + (end - start).turn_90()) - a;
            let along = b - a;
            let l = across.hypot2();
            let end = if l > 0.0 && along.dot(across).abs() > 1e-6 * along.hypot() * across.hypot()
            {
                a + (along - across * (along.dot(across) / l))
            } else {
                b
            };
            Paint::Linear {
                start: a,
                end,
                stops,
            }
        }
        Paint::Radial { transform, stops } => Paint::Radial {
            transform: m * transform,
            stops,
        },
        Paint::Focal {
            transform,
            focal,
            stops,
        } => Paint::Focal {
            transform: m * transform,
            focal,
            stops,
        },
        p => p,
    }
}

/// A line in the measure of `m`, along `path`, which is where it is drawn already.
fn stroked(path: BezPath, l: &Line, m: Affine, paint: Paint) -> Option<Op> {
    let mut s = Stroke::new(l.width)
        .with_caps(match l.cap {
            1 => Cap::Butt,
            3 => Cap::Square,
            _ => Cap::Round,
        })
        .with_join(joined(l.join))
        .with_miter_limit(l.miter);
    if !l.dashes.is_empty() {
        s = s.with_dashes(l.offset, l.dashes.iter().copied());
    }
    if uneven(m) {
        return Some(lined(m.inverse() * path, s, m, paint));
    }
    // Only the line itself is still to be scaled.
    let Op::Stroke { stroke, paint, .. } = lined(BezPath::new(), s, m, paint) else {
        return None;
    };
    Some(Op::Stroke {
        path,
        stroke,
        paint,
    })
}

/// The transform of a repeater, `n` times.
fn repeated(tr: &crate::Transform, t: f64, n: f64) -> Affine {
    let (a, p, s) = (tr.anchor.point(t), tr.position.point(t), tr.scale.at(t));
    let size = |i: usize| {
        let v = s.get(i).copied().unwrap_or(100.0) / 100.0;
        if v < 0.0 && n.fract() != 0.0 {
            -(-v).powf(n)
        } else {
            v.powf(n)
        }
    };
    Affine::translate((p.x * n + a.x, p.y * n + a.y))
        * Affine::rotate(tr.rotation.num(t).to_radians() * n)
        * Affine::scale_non_uniform(size(0), size(1))
        * Affine::translate((-a.x, -a.y))
}

/// Trims one path outside a shape group (effects); `start` and `end` as fractions.
pub(crate) fn part(p: &Bez, start: f64, end: f64) -> Vec<Bez> {
    match left(start, end, 0.0) {
        None => vec![p.clone()],
        Some(parts) => {
            let mut one = vec![p.clone()];
            trimmed(&mut [&mut one], &parts, false);
            one
        }
    }
}

/// Places along a path: the point and direction at a distance, beyond the ends straight on
/// (round again on a closed one).
pub(crate) struct Way {
    curves: Vec<(kurbo::CubicBez, f64)>,
    pub length: f64,
    closed: bool,
}

impl Way {
    pub fn new(b: &Bez) -> Way {
        let curves: Vec<_> = b
            .curves()
            .into_iter()
            .map(|c| {
                let l = c.arclen(EXACT);
                (c, l)
            })
            .filter(|(_, l)| *l > 0.0)
            .collect();
        Way {
            length: curves.iter().map(|c| c.1).sum(),
            curves,
            closed: b.closed,
        }
    }

    pub fn at(&self, d: f64) -> Option<(Point, f64)> {
        let mut d = if self.closed && self.length > 0.0 {
            d.rem_euclid(self.length)
        } else {
            d
        };
        let last = self.curves.len().checked_sub(1)?;
        for (i, (c, l)) in self.curves.iter().enumerate() {
            if d > *l && i < last {
                d -= l;
                continue;
            }
            let u = if d <= 0.0 {
                0.0
            } else if d >= *l {
                1.0
            } else {
                c.inv_arclen(d, EXACT)
            };
            let (a, z) = (c.eval((u - 1e-3).max(0.0)), c.eval((u + 1e-3).min(1.0)));
            let dir = z - a;
            let over = if d < 0.0 { d } else { (d - l).max(0.0) };
            let p = c.eval(u) + dir.normalize() * over;
            return Some((p, dir.atan2()));
        }
        None
    }
}

/// A rectangle's outline from the origin.
pub(crate) fn sheet(w: f64, h: f64) -> BezPath {
    specular_drawpage::Rect::new(0.0, 0.0, w, h).to_path(0.1)
}
