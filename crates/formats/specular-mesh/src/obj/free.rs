//! The free-form curves and surfaces of OBJ: `cstype` with `deg`, `curv`, `curv2` and `surf`
//! and their bodies (`parm`, `trim`, `hole`, up to `end`). Bézier, B-spline and cardinal
//! ones, rational or not; those given by their own matrix or as Taylor polynomials are
//! counted as not shown.

use super::resolve_index;
use crate::curved::geom::{Curve, P, Sheet, Spline, Surface};
use crate::curved::mesh::Face;
use crate::curved::{run, untrimmed};
use crate::text::{f32_of, i64_of};

#[derive(Clone, Copy, PartialEq)]
enum Basis {
    Bezier,
    Spline,
    Cardinal,
    Other,
}

/// A piece of a trimming loop: from and to which parameter of which curve.
type Part = (f64, f64, usize);

enum Body {
    Curve([f64; 2], Vec<usize>),
    Flat(Vec<usize>),
    Surface([f64; 4], Vec<usize>),
}

/// What an element gave.
pub(super) enum Shape {
    Line(Vec<P>),
    Faces(Vec<Face>),
    /// One that could not be made out.
    Lost,
}

/// The state its statements set, and the element being read.
pub(super) struct Free {
    basis: Basis,
    rational: bool,
    degree: [usize; 2],
    body: Option<Body>,
    parm: [Vec<f64>; 2],
    trims: Vec<Vec<Part>>,
    holes: Vec<Vec<Part>>,
    /// `curv2` curves, in the parameters of a surface.
    flat: Vec<Option<Curve>>,
    /// `vp` vertices, with their weights.
    params: Vec<[f64; 3]>,
}

/// The vertices of the file and the weights of those that have one.
pub(super) struct Vertices<'a> {
    pub at: &'a [[f32; 3]],
    pub weight: &'a std::collections::HashMap<u32, f32>,
}

impl Free {
    pub fn new() -> Free {
        Free {
            basis: Basis::Other,
            rational: false,
            degree: [0; 2],
            body: None,
            parm: Default::default(),
            trims: Vec::new(),
            holes: Vec::new(),
            flat: Vec::new(),
            params: Vec::new(),
        }
    }

    /// One statement, with its words after the first. Whether it was one of these, and the
    /// shape it ended.
    pub fn statement<'t>(
        &mut self,
        what: &[u8],
        mut t: impl Iterator<Item = &'t [u8]>,
        v: &Vertices,
    ) -> Option<Shape> {
        let number = |c: &[u8]| f32_of(c).map(f64::from);
        match what {
            b"vp" => {
                let mut f = || t.next().and_then(number);
                let (a, b, c) = (f().unwrap_or(0.0), f().unwrap_or(0.0), f().unwrap_or(1.0));
                self.params.push([a, b, c]);
                None
            }
            b"cstype" => {
                let mut kind = t.next();
                self.rational = kind == Some(b"rat");
                if self.rational {
                    kind = t.next();
                }
                self.basis = match kind {
                    Some(b"bezier") => Basis::Bezier,
                    Some(b"bspline") => Basis::Spline,
                    Some(b"cardinal") => Basis::Cardinal,
                    _ => Basis::Other,
                };
                None
            }
            b"deg" => {
                let mut f = || {
                    t.next()
                        .and_then(i64_of)
                        .and_then(|d| usize::try_from(d).ok())
                };
                let u = f().unwrap_or(0);
                self.degree = [u, f().unwrap_or(u)];
                None
            }
            b"curv" | b"curv2" | b"surf" => {
                // One not ended yet ends here.
                let before = self.end(v);
                let ends: Vec<f64> = match what {
                    b"curv" => t.by_ref().take(2).filter_map(number).collect(),
                    b"surf" => t.by_ref().take(4).filter_map(number).collect(),
                    _ => Vec::new(),
                };
                let count = match what {
                    b"curv2" => self.params.len(),
                    _ => v.at.len(),
                };
                let index = |c: &[u8]| {
                    let first = c.split(|&x| x == b'/').next()?;
                    resolve_index(i64_of(first)?, count).map(|i| i as usize)
                };
                let points: Vec<usize> = t.filter_map(index).collect();
                self.body = match (what, &ends[..]) {
                    (b"curv", [a, b]) => Some(Body::Curve([*a, *b], points)),
                    (b"surf", [a, b, c, d]) => Some(Body::Surface([*a, *b, *c, *d], points)),
                    (b"curv2", _) => Some(Body::Flat(points)),
                    _ => return before.or(Some(Shape::Lost)),
                };
                before
            }
            b"parm" => {
                let axis = usize::from(t.next() == Some(b"v"));
                self.parm[axis].extend(t.filter_map(number));
                None
            }
            b"trim" | b"hole" => {
                let words: Vec<f64> = t.filter_map(number).collect();
                let mut loops = Vec::new();
                for w in words.as_chunks::<3>().0 {
                    let i = resolve_index(w[2] as i64, self.flat.len());
                    // A curve that is not there leaves the loop open: no loop at all.
                    loops.push((w[0], w[1], i.map_or(usize::MAX, |i| i as usize)));
                }
                match what {
                    b"trim" => self.trims.push(loops),
                    _ => self.holes.push(loops),
                }
                None
            }
            b"end" => self.end(v),
            _ => None,
        }
    }

    /// Ends the element being read.
    pub fn end(&mut self, v: &Vertices) -> Option<Shape> {
        let body = self.body.take()?;
        let shape = match &body {
            Body::Curve(ends, points) => {
                let c = self.weighed(v, points);
                let c = self.curve(&c.0, &c.1);
                Some(c.map_or(Shape::Lost, |c| {
                    let (a, b) = within(&c, ends[0], ends[1]);
                    Shape::Line(run(&c, a, b, 1))
                }))
            }
            Body::Flat(points) => {
                let of = |i: &usize| self.params[*i];
                let at: Vec<P> = points.iter().map(of).map(|p| [p[0], p[1], 0.0]).collect();
                let w: Vec<f64> = points.iter().map(of).map(|p| p[2]).collect();
                let c = self.curve(&at, &w);
                self.flat.push(c);
                None
            }
            Body::Surface(sides, points) => {
                let faces = self.surface(v, *sides, points);
                Some(faces.map_or(Shape::Lost, Shape::Faces))
            }
        };
        self.parm = Default::default();
        self.trims.clear();
        self.holes.clear();
        shape
    }

    fn weighed(&self, v: &Vertices, points: &[usize]) -> (Vec<P>, Vec<f64>) {
        let at = points.iter().map(|i| v.at[*i].map(f64::from)).collect();
        let weight = |i: &usize| v.weight.get(&(*i as u32)).map_or(1.0, |w| f64::from(*w));
        (at, points.iter().map(weight).collect())
    }

    /// How many control points one way has, and the knots it has as a B-spline.
    fn knots(&self, axis: usize) -> Option<(usize, Vec<f64>)> {
        let (p, u) = (self.degree[axis], &self.parm[axis]);
        if p == 0 || u.len() < 2 {
            return None;
        }
        let pieces = |points: usize| {
            let mut k = vec![u[0]; p + 1];
            for (i, t) in u.iter().enumerate().skip(1) {
                k.extend(std::iter::repeat_n(
                    *t,
                    if i + 1 < u.len() { p } else { p + 1 },
                ));
            }
            (points, k)
        };
        match self.basis {
            Basis::Bezier => Some(pieces((u.len() - 1) * p + 1)),
            Basis::Cardinal if p == 3 => Some(pieces(u.len() + 2)),
            Basis::Spline => Some((u.len().checked_sub(p + 1)?, u.clone())),
            _ => None,
        }
    }

    /// The control points of the same shape in Bézier pieces, for a row of cardinal ones.
    fn row(&self, p: Vec<[f64; 4]>) -> Vec<[f64; 4]> {
        if self.basis != Basis::Cardinal {
            return p;
        }
        let mut out = Vec::with_capacity(p.len() * 3);
        for w in p.windows(4) {
            let to = |a: usize, b: usize, c: usize| -> [f64; 4] {
                std::array::from_fn(|i| w[a][i] + (w[b][i] - w[c][i]) / 6.0)
            };
            out.extend([w[1], to(1, 2, 0), to(2, 1, 3)]);
        }
        out.extend(p.iter().rev().nth(1));
        out
    }

    fn heavy(&self, at: &[P], w: &[f64]) -> Vec<[f64; 4]> {
        let one = |(p, w): (&P, &f64)| {
            let w = if self.rational { *w } else { 1.0 };
            [p[0] * w, p[1] * w, p[2] * w, w]
        };
        at.iter().zip(w).map(one).collect()
    }

    fn curve(&self, at: &[P], w: &[f64]) -> Option<Curve> {
        let (n, k) = self.knots(0)?;
        if at.len() != n {
            return None;
        }
        let (at, w) = light(self.row(self.heavy(at, w)));
        Spline::new(self.degree[0], k, &at, Some(&w)).map(Curve::Spline)
    }

    fn surface(&self, v: &Vertices, sides: [f64; 4], points: &[usize]) -> Option<Vec<Face>> {
        let ((nu, ku), (nv, kv)) = (self.knots(0)?, self.knots(1)?);
        if points.len() != nu.checked_mul(nv)? {
            return None;
        }
        let (at, w) = self.weighed(v, points);
        let all = self.heavy(&at, &w);
        // Along u first in the file.
        let along: Vec<Vec<[f64; 4]>> = all.chunks(nu).map(|r| self.row(r.to_vec())).collect();
        let nu = along[0].len();
        let across: Vec<Vec<[f64; 4]>> = (0..nu)
            .map(|i| self.row(along.iter().map(|r| r[i]).collect()))
            .collect();
        let nv = across[0].len();
        let (at, w) = light(across.concat());
        let sheet = Sheet::new(self.degree, [ku, kv], [nu, nv], &at, Some(&w))?;
        let s = Surface::Sheet(sheet);
        let side = |axis: usize, a: f64, b: f64| {
            let (low, high) = s.range(axis)?;
            let r = (a.min(b).max(low), a.max(b).min(high));
            let whole = (high - low) * 1e-6;
            let all = r.0 - low < whole && high - r.1 < whole || r.1 - r.0 < whole;
            (!all).then_some(r)
        };
        let part = [side(0, sides[0], sides[1]), side(1, sides[2], sides[3])];
        let mut holes: Vec<Vec<[f64; 2]>> = Vec::new();
        for h in &self.holes {
            holes.push(self.ring(h)?);
        }
        if self.trims.is_empty() {
            // Holes need an outline to be in.
            let part = match holes.is_empty() {
                true => part,
                false => [0, 1].map(|a| part[a].or_else(|| s.range(a))),
            };
            let mut whole = untrimmed(s, part, false);
            let s = whole.surface.clone();
            let on = |h: Vec<[f64; 2]>| h.iter().map(|p| s.at(p[0], p[1])).collect();
            whole.loops.extend(holes.into_iter().map(on));
            return Some(vec![whole]);
        }
        let s = std::sync::Arc::new(s);
        let mut faces = Vec::new();
        for t in &self.trims {
            let outer = self.ring(t)?;
            let inner = holes.iter().filter(|h| inside(&outer, h[0]));
            let on = |h: &Vec<[f64; 2]>| h.iter().map(|p| s.at(p[0], p[1])).collect();
            let mut loops: Vec<Vec<P>> = vec![on(&outer)];
            loops.extend(inner.map(on));
            faces.push(Face {
                surface: s.clone(),
                loops,
                flip: false,
            });
        }
        Some(faces)
    }

    /// A closed loop in the parameters of the surface.
    fn ring(&self, parts: &[Part]) -> Option<Vec<[f64; 2]>> {
        let mut out: Vec<[f64; 2]> = Vec::new();
        for (from, to, i) in parts {
            let c = self.flat.get(*i)?.as_ref()?;
            let straight = matches!(c, Curve::Spline(s) if s.straight());
            let mut l = run(c, *from, *to, if straight { 8 } else { 24 });
            l.pop();
            out.extend(l.iter().map(|p| [p[0], p[1]]));
        }
        (out.len() > 2).then_some(out)
    }
}

fn light(p: Vec<[f64; 4]>) -> (Vec<P>, Vec<f64>) {
    p.iter()
        .map(|p| ([p[0] / p[3], p[1] / p[3], p[2] / p[3]], p[3]))
        .unzip()
}

/// The part of the curve asked for, all of it when that is none.
fn within(c: &Curve, a: f64, b: f64) -> (f64, f64) {
    let (low, high) = c.range().unwrap_or((a, b));
    let (x, y) = (a.clamp(low, high), b.clamp(low, high));
    if x == y { (low, high) } else { (x, y) }
}

fn inside(ring: &[[f64; 2]], p: [f64; 2]) -> bool {
    let next = ring.iter().cycle().skip(1);
    let crosses = |(a, b): (&[f64; 2], &[f64; 2])| {
        (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
    };
    ring.iter().zip(next).filter(|e| crosses(*e)).count() % 2 == 1
}
