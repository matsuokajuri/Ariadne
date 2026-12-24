//! 把一个带边界的曲面变成三角形。
//!
//! 边界先铺到曲面的参数平面上（绕了一圈的接缝、缩成一点的极点都在这一步理顺），
//! 再按弯曲的程度把平面拉伸，使“一格”正好是允许的最大步子，最后在里面做三角剖分。

use std::sync::Arc;

use spade::{ConstrainedDelaunayTriangulation, HasPosition, Point2, Triangulation};

use super::geom::{P, Surface, dist};

type T = [f64; 2];

#[derive(Clone, Debug)]
pub struct Face {
    pub surface: Arc<Surface>,
    /// 每圈边界的折线，首尾不重复。
    pub loops: Vec<Vec<P>>,
    /// 外侧在曲面法线的反面。
    pub flip: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Patch {
    pub at: Vec<P>,
    pub normal: Vec<P>,
    pub tri: Vec<[u32; 3]>,
}

/// 参数平面上的一个点。
#[derive(Clone, Copy, Debug)]
struct Dot {
    t: T,
    at: P,
    /// 到下一个点的线是补上去的，不是原来的边界。
    made: bool,
}

/// 一圈边界，和它绕了参数的哪个方向几圈。
struct Ring {
    dots: Vec<Dot>,
    wind: [i32; 2],
}

fn area(d: &[Dot]) -> f64 {
    let n = d.len();
    (0..n)
        .map(|i| (d[i].t, d[(i + 1) % n].t))
        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
        .sum::<f64>()
        * 0.5
}

fn bounds<'a>(d: impl IntoIterator<Item = &'a Dot>) -> [(f64, f64); 2] {
    let mut b = [(f64::MAX, f64::MIN); 2];
    for d in d {
        for (b, t) in b.iter_mut().zip(d.t) {
            *b = (b.0.min(t), b.1.max(t));
        }
    }
    b
}

fn size_of(p: &[P]) -> f64 {
    let (mut a, mut b) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in p {
        for i in 0..3 {
            a[i] = a[i].min(p[i]);
            b[i] = b[i].max(p[i]);
        }
    }
    if p.is_empty() { 0.0 } else { dist(a, b) }
}

/// 把一圈边界铺到参数平面上。
fn lay(s: &Surface, points: &[P], tol: f64) -> Option<Ring> {
    let poles = s.poles();
    let size = size_of(points);
    let near = (size * 1e-6).max(tol * 0.02);
    let pole = |p: P| poles.iter().find(|q| dist(p, q.2) < near).copied();
    let first = points.iter().position(|p| pole(*p).is_none())?;
    let period = [s.period(0), s.period(1)];
    // 挪整数圈，挪到离 `to` 最近。
    let beside = |mut t: T, to: T| {
        for a in 0..2 {
            if let Some(p) = period[a] {
                t[a] += ((to[a] - t[a]) / p).round() * p;
            }
        }
        t
    };
    let mut dots: Vec<Dot> = Vec::with_capacity(points.len() + 4);
    let mut jumps = vec![];
    let mut last: Option<T> = None;
    let mut waiting = None;
    let mut worst = 0f64;
    let cross = |dots: &mut Vec<Dot>,
                 jumps: &mut Vec<usize>,
                 (a, v, at): (usize, f64, P),
                 from: T,
                 to: T| {
        let on = |mut t: T| {
            t[a] = v;
            Dot { t, at, made: true }
        };
        dots.push(on(from));
        jumps.push(dots.len());
        dots.push(Dot {
            made: false,
            ..on(to)
        });
    };
    for i in 0..points.len() {
        let p = points[(first + i) % points.len()];
        if let Some(q) = pole(p) {
            // 点用边界自己的，和隔壁的面才对得严。
            waiting = Some((q.0, q.1, p));
            continue;
        }
        let mut t = s.find(p, last);
        worst = worst.max(dist(p, s.at(t[0], t[1])));
        if let Some(l) = last {
            t = beside(t, l);
            if let Some(q) = waiting.take() {
                cross(&mut dots, &mut jumps, q, l, t);
            }
        }
        dots.push(Dot {
            t,
            at: p,
            made: false,
        });
        last = Some(t);
    }
    // 边界离曲面太远：参数没找对，画出来也是乱的。
    if worst > (size * 0.05).max(tol * 4.0) {
        return None;
    }
    let (start, end) = (dots.first()?.t, last?);
    let back = beside(start, end);
    let mut wind =
        [0, 1].map(|a| period[a].map_or(0, |p| ((back[a] - start[a]) / p).round() as i32));
    if let Some(q) = waiting {
        cross(&mut dots, &mut jumps, q, end, back);
    }
    if let Some(j) = jumps.first().copied() {
        // 过极点的时候可以随便转多少，正好把绕的圈数还掉。
        for a in 0..2 {
            if wind[a] != 0
                && let Some(p) = period[a]
            {
                for d in &mut dots[j..] {
                    d.t[a] -= f64::from(wind[a]) * p;
                }
                wind[a] = 0;
            }
        }
        let b = bounds(&dots);
        if area(&dots).abs() < 1e-6 * (b[0].1 - b[0].0).max(1e-9) * (b[1].1 - b[1].0).max(1e-9)
            || b.iter().any(|b| b.1 - b.0 < 1e-9)
        {
            // 整个球面：边界只是同一条接缝走了一个来回，把回程挪开一圈。
            let a = usize::from(period[0].is_none());
            let p = period[a]?;
            let to = jumps.get(1).copied().unwrap_or(dots.len());
            for d in &mut dots[j..to] {
                d.t[a] += p;
            }
        }
    }
    Some(Ring { dots, wind })
}

/// 绕了一圈的边界，按参数增大的方向排好，末尾多一个和开头隔一圈的点。
struct Belt {
    dots: Vec<Dot>,
    /// 实体在参数更大的那一边。
    up: bool,
    mean: f64,
}

/// 理顺以后的边界：几个互不相连的多边形，里外按奇偶算。
fn regions(face: &Face, tol: f64) -> Option<Vec<Vec<Dot>>> {
    let s = &*face.surface;
    let mut rings = Vec::with_capacity(face.loops.len());
    for l in face.loops.iter().filter(|l| l.len() > 1) {
        rings.push(lay(s, l, tol)?);
    }
    let whole = |from: [f64; 2]| -> Option<Vec<Dot>> {
        let (a, b) = (s.range(0)?, s.range(1)?);
        let start = |i: usize, r: (f64, f64)| {
            if s.period(i).is_some() {
                (from[i], from[i] + r.1 - r.0)
            } else {
                r
            }
        };
        let (a, b) = (start(0, a), start(1, b));
        Some(
            [[a.0, b.0], [a.1, b.0], [a.1, b.1], [a.0, b.1]]
                .map(|t| Dot {
                    t,
                    at: s.at(t[0], t[1]),
                    made: true,
                })
                .to_vec(),
        )
    };
    if rings.is_empty() {
        return Some(vec![whole([s.range(0)?.0, s.range(1)?.0])?]);
    }
    let mut out: Vec<Vec<Dot>> = vec![];
    if let Some(a) = (0..2).find(|a| rings.iter().any(|r| r.wind[*a] != 0)) {
        let b = 1 - a;
        let p = s.period(a)?;
        let mut belts = vec![];
        let mut rest = vec![];
        for r in rings {
            if r.wind[a].abs() != 1 || r.wind[b] != 0 {
                if r.wind != [0, 0] {
                    return None;
                }
                rest.push(r);
                continue;
            }
            let mut d = r.dots;
            let mut end = d[0];
            end.t[a] += f64::from(r.wind[a]) * p;
            d.push(end);
            if r.wind[a] < 0 {
                d.reverse();
            }
            let up = (r.wind[a] > 0) ^ (a == 1) ^ face.flip;
            let mean = d.iter().map(|d| d.t[b]).sum::<f64>() / d.len() as f64;
            belts.push(Belt { dots: d, up, mean });
        }
        belts.sort_by(|x, y| x.mean.total_cmp(&y.mean));
        if let Some(q) = s.period(b) {
            // 圆环：两圈之间有两条路，看实体在哪一边。
            if belts.len() != 2 {
                return None;
            }
            if !belts[0].up {
                let mut l = belts.remove(0);
                l.mean += q;
                l.dots.iter_mut().for_each(|d| d.t[b] += q);
                belts.push(l);
            }
            out.push(band(&belts[0], &belts[1], a, p));
        } else {
            // 没有另一圈边界的那头：收到极点，或者到曲面自己的边为止。
            let limit = |from: &Belt, up: bool| -> Option<Belt> {
                let beyond = |v: &f64| if up { *v > from.mean } else { *v < from.mean };
                let v = s
                    .poles()
                    .iter()
                    .filter(|q| q.0 == b)
                    .map(|q| q.1)
                    .chain(s.range(b).into_iter().flat_map(|r| [r.0, r.1]))
                    .filter(beyond)
                    .min_by(|x, y| (x - from.mean).abs().total_cmp(&(y - from.mean).abs()))?;
                let end = |mut t: T| {
                    t[b] = v;
                    Dot {
                        t,
                        at: s.at(t[0], t[1]),
                        made: true,
                    }
                };
                Some(Belt {
                    dots: vec![end(from.dots[0].t), end(from.dots.last()?.t)],
                    up: !up,
                    mean: v,
                })
            };
            match &belts[..] {
                [x] => {
                    let up = if limit(x, x.up).is_some() {
                        x.up
                    } else {
                        !x.up
                    };
                    let l = limit(x, up)?;
                    out.push(if up {
                        band(x, &l, a, p)
                    } else {
                        band(&l, x, a, p)
                    });
                }
                [x, y] => out.push(band(x, y, a, p)),
                all => {
                    let mut i = 0;
                    while i < all.len() {
                        let x = &all[i];
                        if !x.up {
                            out.push(band(&limit(x, false)?, x, a, p));
                        } else if let Some(y) = all.get(i + 1) {
                            out.push(band(x, y, a, p));
                            i += 1;
                        } else {
                            out.push(band(x, &limit(x, true)?, a, p));
                        }
                        i += 1;
                    }
                }
            }
        }
        rings = rest;
    } else {
        rings.sort_by(|x, y| area(&y.dots).abs().total_cmp(&area(&x.dots).abs()));
        // 封闭的曲面上只有洞、没有外圈：画的是洞以外的全部。
        let shut = (0..2)
            .all(|a| s.period(a).is_some() || s.poles().iter().filter(|p| p.0 == a).count() == 2);
        if shut && rings.iter().all(|r| (area(&r.dots) < 0.0) != face.flip) {
            let b = bounds(&rings[0].dots);
            let from = [0, 1].map(|a| {
                s.period(a)
                    .map_or(0.0, |p| f64::midpoint(b[a].0, b[a].1) - p * 0.5)
            });
            out.push(whole(from)?);
        }
    }
    // 其余的圈挪到和最大的那块重叠的位置。
    for mut r in rings {
        if let Some(main) = out.first() {
            let b = bounds(main);
            let mut best = None;
            let turns = |a: usize| if s.period(a).is_some() { -2..=2 } else { 0..=0 };
            let (p, own) = (
                [s.period(0), s.period(1)].map(|p| p.unwrap_or(0.0)),
                bounds(&r.dots),
            );
            for i in turns(0) {
                for j in turns(1) {
                    let d = [f64::from(i) * p[0], f64::from(j) * p[1]];
                    let away: f64 = (0..2)
                        .map(|a| {
                            (b[a].0 - own[a].0 - d[a])
                                .max(own[a].1 + d[a] - b[a].1)
                                .max(0.0)
                        })
                        .sum();
                    if best.is_none_or(|(w, _)| away < w - 1e-9) {
                        best = Some((away, d));
                    }
                }
            }
            let d = best?.1;
            r.dots
                .iter_mut()
                .for_each(|q| q.t = [q.t[0] + d[0], q.t[1] + d[1]]);
        }
        out.push(r.dots);
    }
    Some(out)
}

/// 上下两圈连成一个多边形，在两圈靠得最近的地方剪开。
fn band(low: &Belt, high: &Belt, a: usize, p: f64) -> Vec<Dot> {
    let turn = |x: f64| (x / p).round() * p;
    let (l, h) = (&low.dots, &high.dots);
    let (n, m) = (l.len() - 1, h.len() - 1);
    let mut best = (f64::MAX, 0, 0);
    let skip = (n * m / 60_000).max(1);
    for i in (0..n).step_by(skip) {
        for (j, dot) in h.iter().enumerate().take(m) {
            let d = dot.t[a] - l[i].t[a];
            let d = (d - turn(d)).abs();
            if d < best.0 {
                best = (d, i, j);
            }
        }
    }
    let (_, i, j) = best;
    let around = |d: &[Dot], at: usize, n: usize| -> Vec<Dot> {
        let mut o: Vec<Dot> = d[at..n].to_vec();
        o.extend(d[..=at].iter().map(|q| {
            let mut q = *q;
            q.t[a] += p;
            q
        }));
        o
    };
    let mut o = around(l, i, n);
    let mut top = around(h, j, m);
    let d = turn(o[0].t[a] - top[0].t[a]);
    top.iter_mut().for_each(|q| q.t[a] += d);
    // 反过来走以后，“到下一个点的线”也要跟着换。
    let made: Vec<bool> = top.iter().map(|q| q.made).collect();
    top.reverse();
    let k = top.len();
    for (i, q) in top.iter_mut().enumerate() {
        q.made = if i + 1 < k { made[k - 2 - i] } else { true };
    }
    if let Some(e) = o.last_mut() {
        e.made = true;
    }
    o.append(&mut top);
    o
}

/// 判断点在不在里面：边按高度分到一条条里，只看同一条里的。
struct Fence {
    rows: Vec<Vec<(T, T)>>,
    from: f64,
    each: f64,
}

impl Fence {
    fn new(edges: &[(T, T)]) -> Fence {
        let ys = || edges.iter().flat_map(|e| [e.0[1], e.1[1]]);
        let (lo, hi) = (ys().fold(f64::MAX, f64::min), ys().fold(f64::MIN, f64::max));
        let n = (edges.len() / 3).clamp(1, 4096);
        let each = ((hi - lo) / n as f64).max(1e-300);
        let mut f = Fence {
            rows: vec![vec![]; n],
            from: lo,
            each,
        };
        for e in edges {
            let (a, b) = (f.row(e.0[1].min(e.1[1])), f.row(e.0[1].max(e.1[1])));
            for r in &mut f.rows[a..=b] {
                r.push(*e);
            }
        }
        f
    }
    fn row(&self, y: f64) -> usize {
        (((y - self.from) / self.each).max(0.0) as usize).min(self.rows.len() - 1)
    }
    fn holds(&self, p: T) -> bool {
        let mut c = false;
        for (a, b) in &self.rows[self.row(p[1])] {
            if (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
            {
                c = !c;
            }
        }
        c
    }
}

#[derive(Clone, Copy)]
struct Spot {
    p: Point2<f64>,
    id: u32,
}

impl HasPosition for Spot {
    type Scalar = f64;
    fn position(&self) -> Point2<f64> {
        self.p
    }
}

/// 参数换成第几格。
fn warp(stops: &[f64], x: f64) -> f64 {
    let n = stops.len();
    let i = stops.partition_point(|s| *s <= x).clamp(1, n - 1) - 1;
    i as f64 + (x - stops[i]) / (stops[i + 1] - stops[i])
}

fn apart(p: T, a: T, b: T) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = d[0] * d[0] + d[1] * d[1];
    let k = if l > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - d[0] * k).hypot(p[1] - a[1] - d[1] * k)
}

/// 一个面的三角形；理不顺的面返回 `None`。
pub fn mesh(face: &Face, tol: f64, turn: f64) -> Option<Patch> {
    let s = &*face.surface;
    let rings = regions(face, tol)?;
    let b = bounds(rings.iter().flatten());
    if b.iter()
        .any(|b| !(b.1 > b.0 && b.0.is_finite() && b.1.is_finite()))
    {
        return None;
    }
    let mut stops = [0, 1].map(|a| s.stops(a, b[a].0, b[a].1, b[1 - a], tol, turn));
    untwist(s, &mut stops, tol);
    for t in &mut stops {
        while t.len() > 600 {
            let end = t.len() - 1;
            let mut i = 0;
            t.retain(|_| {
                i += 1;
                (i - 1) % 2 == 0 || i - 1 == end
            });
        }
    }
    let place = |t: T| {
        [0, 1]
            .map(|a| warp(&stops[a], t[a]))
            .map(|x| if x.abs() < 1e-12 { 0.0 } else { x })
    };

    let mut out = Patch::default();
    let mut spots: Vec<Spot> = vec![];
    let mut lines = vec![];
    let mut edges: Vec<(T, T)> = vec![];
    let facing = if face.flip { -1.0 } else { 1.0 };
    let normal = |t: T| s.normal(t[0], t[1]).map(|v| v * facing);
    let put = |out: &mut Patch, spots: &mut Vec<Spot>, t: T, at: P| {
        let p = place(t);
        spots.push(Spot {
            p: Point2::new(p[0], p[1]),
            id: out.at.len() as u32,
        });
        out.at.push(at);
        out.normal.push(normal(t));
        p
    };
    for r in &rings {
        let from = spots.len();
        let mut path: Vec<T> = vec![];
        for (i, d) in r.iter().enumerate() {
            path.push(put(&mut out, &mut spots, d.t, d.at));
            if d.made {
                let e = r[(i + 1) % r.len()].t;
                let (p, q) = (place(d.t), place(e));
                let n = (p[0] - q[0])
                    .abs()
                    .max((p[1] - q[1]).abs())
                    .ceil()
                    .clamp(1.0, 2000.0) as usize;
                for j in 1..n {
                    let k = j as f64 / n as f64;
                    let t = [d.t[0] + (e[0] - d.t[0]) * k, d.t[1] + (e[1] - d.t[1]) * k];
                    path.push(put(&mut out, &mut spots, t, s.at(t[0], t[1])));
                }
            }
        }
        for i in 0..path.len() {
            let j = (i + 1) % path.len();
            if path[i] != path[j] {
                lines.push([from + i, from + j]);
                edges.push((path[i], path[j]));
            }
        }
    }
    if edges.len() < 3 {
        return None;
    }
    let fence = Fence::new(&edges);
    // 里面的格点；离边界太近的不要，免得出细长的三角形。
    let (nu, nv) = (stops[0].len(), stops[1].len());
    if nu > 2 || nv > 2 {
        const CLOSE: f64 = 0.3;
        let mut near = vec![false; nu * nv];
        for (a, b) in &edges {
            let span = |i: usize, n: usize| {
                let (lo, hi) = (
                    (a[i].min(b[i]) - CLOSE).ceil().max(0.0) as usize,
                    (a[i].max(b[i]) + CLOSE).floor().max(0.0) as usize,
                );
                lo..(hi + 1).min(n)
            };
            for i in span(0, nu) {
                for j in span(1, nv) {
                    if !near[i * nv + j] && apart([i as f64, j as f64], *a, *b) < CLOSE {
                        near[i * nv + j] = true;
                    }
                }
            }
        }
        // 只有一个方向弯时，另一个方向不用加点。
        let inner = |n: usize| if n > 2 { 1..n - 1 } else { 0..0 };
        for i in inner(nu) {
            for j in inner(nv) {
                if !near[i * nv + j] && fence.holds([i as f64, j as f64 + 1e-9]) {
                    let t = [stops[0][i], stops[1][j]];
                    put(&mut out, &mut spots, t, s.at(t[0], t[1]));
                }
            }
        }
    }
    if spots
        .iter()
        .any(|s| !(s.p.x.is_finite() && s.p.y.is_finite()))
    {
        return None;
    }
    let cdt =
        ConstrainedDelaunayTriangulation::<Spot>::try_bulk_load_cdt(spots, lines, |_| {}).ok()?;
    for f in cdt.inner_faces() {
        let v = f.vertices().map(|v| *v.data());
        let mid = [
            v.iter().map(|v| v.p.x).sum::<f64>() / 3.0,
            v.iter().map(|v| v.p.y).sum::<f64>() / 3.0,
        ];
        let [a, b, c] = v.map(|v| v.id);
        let same = |a: u32, b: u32| out.at[a as usize] == out.at[b as usize];
        if fence.holds(mid) && !(same(a, b) || same(b, c) || same(a, c)) {
            out.tri.push(if face.flip { [a, c, b] } else { [a, b, c] });
        }
    }
    (!out.tri.is_empty()).then_some(out)
}

/// 两个方向各自都直、合起来却扭着的面（麻花一样的），把格子再分细。
fn untwist(s: &Surface, stops: &mut [Vec<f64>; 2], tol: f64) {
    if !matches!(
        s,
        Surface::Sheet(_) | Surface::Bridge(_) | Surface::Offset(..)
    ) {
        return;
    }
    for _ in 0..5 {
        let (us, vs) = (&stops[0], &stops[1]);
        let thin = |n: usize| (n / 24).max(1);
        let off = us.windows(2).step_by(thin(us.len())).any(|u| {
            vs.windows(2).step_by(thin(vs.len())).any(|v| {
                let c = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(i, j)| s.at(u[i], v[j]));
                let mid = s.at(f64::midpoint(u[0], u[1]), f64::midpoint(v[0], v[1]));
                let flat = [0, 1, 2].map(|i| c.iter().map(|c| c[i]).sum::<f64>() / 4.0);
                dist(mid, flat) > tol * 2.0
            })
        });
        if !off || us.len() * vs.len() > 40_000 {
            return;
        }
        for t in stops.iter_mut() {
            let end = t.last().copied();
            *t = t
                .windows(2)
                .flat_map(|w| [w[0], f64::midpoint(w[0], w[1])])
                .chain(end)
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{PI, TAU};

    use super::super::geom::{Curve, Frame, cross, dot, sub};
    use super::*;

    fn area_of(p: &Patch) -> f64 {
        p.tri
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| p.at[i as usize]);
                let n = cross(sub(b, a), sub(c, a));
                // 三角形的朝向要和法线一致。
                assert!(dot(n, p.normal[t[0] as usize]) > -1e-9, "朝向反了");
                dot(n, n).sqrt() * 0.5
            })
            .sum()
    }

    fn frame() -> Frame {
        Frame::new([1.0, 2.0, 3.0], [0.2, 0.1, 1.0], Some([1.0, 0.3, 0.0])).unwrap()
    }

    fn circle(f: &Frame, r: f64, z: f64, back: bool) -> Vec<P> {
        let n = 90;
        let mut v: Vec<P> = (0..n)
            .map(|i| f64::from(i) / f64::from(n) * TAU)
            .map(|a| f.at(r * a.cos(), r * a.sin(), z))
            .collect();
        if back {
            v.reverse();
        }
        v
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 0.01 * b, "{a} 应该是 {b}");
    }

    #[test]
    fn shapes_without_seams() {
        let f = frame();
        let go = |s: Surface, loops: Vec<Vec<P>>, flip: bool| {
            area_of(
                &mesh(
                    &Face {
                        surface: Arc::new(s),
                        loops,
                        flip,
                    },
                    0.002,
                    0.3,
                )
                .unwrap(),
            )
        };
        // 圆柱的侧面，只有上下两圈。
        near(
            go(
                Surface::Cylinder(f, 2.0),
                vec![circle(&f, 2.0, 0.0, false), circle(&f, 2.0, 5.0, true)],
                false,
            ),
            TAU * 2.0 * 5.0,
        );
        // 圆锥，收到顶点。
        near(
            go(
                Surface::Cone(f, 2.0, -0.5),
                vec![circle(&f, 2.0, 0.0, false)],
                false,
            ),
            PI * 2.0 * 20f64.sqrt(),
        );
        // 球：整个、半个、去掉一小块。
        near(go(Surface::Sphere(f, 2.0), vec![], false), 16.0 * PI);
        near(
            go(
                Surface::Sphere(f, 2.0),
                vec![circle(&f, 2.0, 0.0, false)],
                false,
            ),
            8.0 * PI,
        );
        let side = Frame::new(f.o, f.x, None).unwrap();
        let hole = |back| circle(&side, 1.0, 3f64.sqrt(), back);
        let cap = TAU * 2.0 * (2.0 - 3f64.sqrt());
        near(go(Surface::Sphere(f, 2.0), vec![hole(false)], false), cap);
        near(
            go(Surface::Sphere(f, 2.0), vec![hole(true)], false),
            16.0 * PI - cap,
        );
        near(
            go(Surface::Torus(f, 5.0, 1.0), vec![], true),
            4.0 * PI * PI * 5.0,
        );
        // 圆环靠外的一半：两圈之间有两条路，看朝向。
        let (up, down) = (circle(&f, 5.0, 1.0, true), circle(&f, 5.0, -1.0, false));
        near(
            go(Surface::Torus(f, 5.0, 1.0), vec![up, down], false),
            TAU * (5.0 * PI + 2.0),
        );
        // 带方孔的平面。
        let sq = |r: f64| {
            vec![
                f.at(-r, -r, 0.0),
                f.at(r, -r, 0.0),
                f.at(r, r, 0.0),
                f.at(-r, r, 0.0),
            ]
        };
        near(go(Surface::Plane(f), vec![sq(2.0), sq(1.0)], false), 12.0);
    }

    #[test]
    fn finds_its_way_back() {
        let f = frame();
        let c = Curve::Round {
            f: Frame::new(f.at(4.0, 0.0, 0.0), f.y, None).unwrap(),
            a: 1.0,
            b: 1.0,
        };
        let (s, _) = Surface::spin(c, f.o, f.z).unwrap();
        for (u, v) in [(0.3, 0.4), (4.0, 2.0), (6.0, 5.5)] {
            let p = s.at(u, v);
            let t = s.find(p, None);
            assert!(dist(p, s.at(t[0], t[1])) < 1e-9);
        }
        near(
            area_of(
                &mesh(
                    &Face {
                        surface: Arc::new(s),
                        loops: vec![],
                        flip: false,
                    },
                    0.002,
                    0.3,
                )
                .unwrap(),
            ),
            4.0 * PI * PI * 4.0,
        );
    }
}
