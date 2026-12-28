//! Exact surfaces (planes, cylinders, B-splines, curves drawn or turned into surfaces) with
//! edges, and their division into triangles. The formats that keep them share this: Rhino
//! and free-form OBJ here, STEP and IGES in the app.

use std::sync::Arc;

use rayon::prelude::*;

pub mod geom;
pub mod mesh;

use crate::Result;
use crate::builder::{Affine, Builder, apply3};
use geom::{Curve, P, Spline, dist};
use mesh::{Face, Patch};

/// The most a curved line may turn from one piece to the next (radians), and how far it may
/// be from the true curve, against its own size.
pub const TURN: f64 = 0.3;
pub const FINE: f64 = 0.0015;
/// Against the whole model; nobody sees anything finer.
pub const FLOOR: f64 = 1e-5;

/// About how large the box round some points is; 1 for none.
pub fn extent<'a>(points: impl IntoIterator<Item = &'a P>) -> f64 {
    let (mut a, mut b) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in points {
        for i in 0..3 {
            a[i] = a[i].min(p[i]);
            b[i] = b[i].max(p[i]);
        }
    }
    if a[0] > b[0] { 1.0 } else { dist(a, b) }
}

/// The triangles of one face of a body that is `size` large; `None` when its edges make no
/// sense.
pub fn patch(f: &Face, size: f64) -> Option<Patch> {
    let own = f.loops.iter().flatten();
    let own = own.fold(0.0, |d: f64, p| d.max(dist(*p, f.loops[0][0])));
    let own = if own > 0.0 { own } else { f.surface.size() };
    mesh::mesh(f, (own * FINE * 0.4).max(size * FLOOR), TURN)
}

/// The triangles of all faces of a body.
pub(crate) fn patches(faces: &[Face]) -> Vec<Option<Patch>> {
    let edges = extent(faces.iter().flat_map(|f| f.loops.iter().flatten()));
    let whole = faces.iter().filter(|f| f.loops.is_empty());
    let size = whole.map(|f| f.surface.size()).fold(edges, f64::max);
    faces.par_iter().map(|f| patch(f, size)).collect()
}

/// Adds the triangles of a face to a model, moved by `xf`.
pub(crate) fn add(b: &mut Builder, p: &Patch, xf: &Affine) -> Result<()> {
    b.reserve_vertices(p.at.len())?;
    b.reserve_triangles(p.tri.len())?;
    let nm = xf.normals();
    let flip = xf.det() < 0.0;
    let base = b.vertex_count();
    for (at, n) in p.at.iter().zip(&p.normal) {
        let at = b.near.place(xf.exact(*at));
        let n = apply3(&nm, n.map(|c| c as f32));
        b.vertex(at, Some(n), None, None)?;
    }
    for t in &p.tri {
        let [i, j, k] = t.map(|i| base + i);
        if flip {
            b.triangle(i, k, j)?;
        } else {
            b.triangle(i, j, k)?;
        }
    }
    Ok(())
}

/// The points of a curve from one parameter to another, in at least `least` pieces.
pub(crate) fn run(c: &Curve, from: f64, to: f64, least: usize) -> Vec<P> {
    let (a, b) = (c.at(from), c.at(to));
    let chord = dist(a, b).max(dist(a, c.at(f64::midpoint(from, to))));
    let size = match c {
        Curve::Round { a, b, .. } => a.max(*b),
        // The whole curve may be much longer than the piece.
        _ if chord > 0.0 => chord.max(c.size() * 0.1),
        _ => c.size(),
    };
    let stops = c.walk(from, to, size.max(1e-9) * FINE, TURN);
    let each = least.div_ceil(stops.len() - 1).max(1);
    let mut out: Vec<P> = Vec::with_capacity((stops.len() - 1) * each + 1);
    for w in stops.windows(2) {
        out.extend((0..each).map(|i| c.at(w[0] + (w[1] - w[0]) * i as f64 / each as f64)));
    }
    out.push(b);
    out
}

/// The smooth pieces of a curve: one that is straight between points becomes its lines, one
/// of several curves these.
pub(crate) fn pieces(c: &Curve, from: f64, to: f64, out: &mut Vec<(Curve, f64, f64)>) {
    let straight = |stops: Vec<f64>, out: &mut Vec<(Curve, f64, f64)>| {
        for w in stops.windows(2) {
            let (a, b) = (c.at(w[0]), c.at(w[1]));
            if a != b {
                let d = geom::sub(b, a);
                out.push((Curve::Line { o: a, d }, 0.0, 1.0));
            }
        }
    };
    match c {
        Curve::Poly(_) => straight(c.walk(from, to, 1.0, TURN), out),
        Curve::Spline(s) if s.straight() => straight(c.walk(from, to, 1.0, TURN), out),
        Curve::Chain(list) => {
            for (i, (c, a, b)) in list.iter().enumerate() {
                let on = |t: f64| a + (b - a) * (t - i as f64).clamp(0.0, 1.0);
                let (s, e) = (on(from), on(to));
                if s != e {
                    pieces(c, s, e, out);
                }
            }
        }
        _ => out.push((c.clone(), from, to)),
    }
}

/// A B-spline curve from knots without the two that never count (as some formats keep
/// them: `points + degree - 1` of them), or with them.
pub(crate) fn spline(
    degree: usize,
    knots: &[f64],
    points: &[P],
    weights: Option<&[f64]>,
) -> Option<Curve> {
    let k = full(degree, knots, points.len())?;
    Spline::new(degree, k, points, weights).map(Curve::Spline)
}

/// The knots with the two at the ends that never count.
pub(crate) fn full(degree: usize, knots: &[f64], points: usize) -> Option<Vec<f64>> {
    if knots.len() == points + degree + 1 {
        return Some(knots.to_vec());
    }
    if knots.len() + 1 != points + degree || knots.is_empty() {
        return None;
    }
    let mut k = Vec::with_capacity(knots.len() + 2);
    k.push(knots[0]);
    k.extend_from_slice(knots);
    k.push(knots[knots.len() - 1]);
    Some(k)
}

/// A face that is its whole surface, or the part between the four sides of a rectangle of
/// parameters where the surface has no ends of its own there.
pub(crate) fn untrimmed(
    surface: geom::Surface,
    sides: [Option<(f64, f64)>; 2],
    flip: bool,
) -> Face {
    let mut loops = Vec::new();
    if (0..2).any(|a| surface.range(a).is_none() || sides[a].is_some()) {
        let of = |a: usize| sides[a].or_else(|| surface.range(a)).unwrap_or((0.0, 1.0));
        let (u, v) = (of(0), of(1));
        let size = surface
            .size()
            .max(dist(surface.at(u.0, v.0), surface.at(u.1, v.1)));
        let tol = size.max(1e-9) * FINE;
        let along = |a: usize, at: f64, r: (f64, f64)| -> Vec<P> {
            let stops = surface.stops(a, r.0, r.1, (at, at), tol, TURN);
            let on = |t: f64| {
                if a == 0 {
                    surface.at(t, at)
                } else {
                    surface.at(at, t)
                }
            };
            stops.into_iter().map(on).collect()
        };
        let (low, high) = (along(0, v.0, u), along(0, v.1, u));
        // All the way round: an edge above and one below.
        let round = surface
            .period(0)
            .is_some_and(|p| (u.1 - u.0 - p).abs() < p * 1e-9);
        let mut back = high;
        back.reverse();
        let open = |mut l: Vec<P>| {
            l.dedup_by(|a, b| dist(*a, *b) < tol * 1e-6);
            if l.len() > 1 && dist(l[0], l[l.len() - 1]) < tol * 1e-6 {
                l.pop();
            }
            l
        };
        if round {
            loops.extend([open(low), open(back)].into_iter().filter(|l| l.len() > 2));
        } else {
            let mut all = low;
            all.extend(along(1, u.1, v));
            all.extend(back);
            let mut down = along(1, u.0, v);
            down.reverse();
            all.extend(down);
            loops.push(open(all));
        }
    }
    Face {
        surface: Arc::new(surface),
        loops,
        flip,
    }
}

#[cfg(test)]
mod tests {
    use super::geom::{Frame, Surface, cross, dot, len, sub};
    use super::*;

    fn area(p: &Patch) -> f64 {
        let of = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| p.at[i as usize]);
            let n = cross(sub(b, a), sub(c, a));
            assert!(dot(n, p.normal[t[0] as usize]) > -1e-9);
            len(n) / 2.0
        };
        p.tri.iter().map(of).sum()
    }

    #[test]
    fn whole_surfaces_and_parts_of_them() {
        let f = Frame::new([1.0, 2.0, 3.0], [0.0, 0.0, 1.0], None).unwrap();
        let tau = std::f64::consts::TAU;
        let near = |face: Face, want: f64| {
            let got = area(&patch(&face, 10.0).unwrap());
            assert!((got - want).abs() < want * 0.01, "{got} {want}");
        };
        let sides = |u: (f64, f64), v: (f64, f64)| [Some(u), Some(v)];
        near(
            untrimmed(Surface::Plane(f), sides((0.0, 2.0), (1.0, 4.0)), false),
            6.0,
        );
        near(
            untrimmed(Surface::Cylinder(f, 2.0), [None, Some((0.0, 3.0))], true),
            6.0 * tau,
        );
        let part = sides((0.5, 1.5), (0.0, 3.0));
        near(untrimmed(Surface::Cylinder(f, 2.0), part, false), 6.0);
        near(
            untrimmed(Surface::Sphere(f, 2.0), [None, None], false),
            8.0 * tau,
        );
        // Two arcs added: a quarter of a torus-like sheet, here a flat square of lines.
        let line = |d: P| Curve::Poly(vec![[0.0; 3], d]);
        let sum = Surface::Sum(line([2.0, 0.0, 0.0]), line([0.0, 0.0, 5.0]), [1.0; 3]);
        near(untrimmed(sum, [None, None], false), 10.0);
    }

    #[test]
    fn curves_come_apart_at_their_corners() {
        let c = spline(
            1,
            &[0.0, 1.0, 2.0],
            &[[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            None,
        );
        let c = Curve::Chain(vec![
            (c.unwrap(), 0.0, 2.0),
            (
                Curve::Line {
                    o: [1.0, 1.0, 0.0],
                    d: [-1.0, 0.0, 0.0],
                },
                0.0,
                1.0,
            ),
        ]);
        let mut out = Vec::new();
        pieces(&c, 0.0, 2.0, &mut out);
        assert_eq!(out.len(), 3);
        let mut out = Vec::new();
        pieces(&c, 0.25, 1.0, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0.at(0.0), [0.5, 0.0, 0.0]);
        let all = run(&c, 0.0, 2.0, 1);
        assert!(
            [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]
                .iter()
                .all(|p| all.contains(p))
        );
    }
}
