//! Curves and surfaces: points by parameter, and the parameter a point has.

use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;

pub type P = [f64; 3];

pub fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn len(a: P) -> f64 {
    dot(a, a).sqrt()
}
pub fn dist(a: P, b: P) -> f64 {
    len(sub(a, b))
}
pub fn lerp(a: P, b: P, k: f64) -> P {
    add(mul(a, 1.0 - k), mul(b, k))
}
pub fn unit(a: P) -> Option<P> {
    let l = len(a);
    (l > 1e-300 && l.is_finite()).then(|| mul(a, 1.0 / l))
}

/// A right-angled frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub o: P,
    pub x: P,
    pub y: P,
    pub z: P,
}

impl Frame {
    /// `z` is the axis; of `x` only what is square to it counts. Without one (or a useless one)
    /// any will do.
    pub fn new(o: P, z: P, x: Option<P>) -> Option<Frame> {
        let z = unit(z)?;
        let flat =
            |v: P| unit(sub(v, mul(z, dot(v, z)))).filter(|_| len(cross(v, z)) > 1e-9 * len(v));
        let spare = if z[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let x = x.and_then(flat).or_else(|| flat(spare))?;
        Some(Frame {
            o,
            x,
            y: cross(z, x),
            z,
        })
    }
    pub fn at(&self, a: f64, b: f64, c: f64) -> P {
        add(self.o, self.along(a, b, c))
    }
    pub fn along(&self, a: f64, b: f64, c: f64) -> P {
        add(add(mul(self.x, a), mul(self.y, b)), mul(self.z, c))
    }
    pub fn local(&self, p: P) -> P {
        let d = sub(p, self.o);
        [dot(d, self.x), dot(d, self.y), dot(d, self.z)]
    }
}

/// Turning, scaling and moving.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// Three columns: where the x, y and z axes go.
    pub m: [P; 3],
    pub t: P,
}

impl Place {
    pub const SAME: Place = Place {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    pub fn scale(k: f64) -> Place {
        Place {
            m: [[k, 0.0, 0.0], [0.0, k, 0.0], [0.0, 0.0, k]],
            t: [0.0; 3],
        }
    }
    pub fn of(f: &Frame) -> Place {
        Place {
            m: [f.x, f.y, f.z],
            t: f.o,
        }
    }
    /// The reverse of a frame: from outside back into it.
    pub fn into(f: &Frame) -> Place {
        let row = |i: usize| [f.x[i], f.y[i], f.z[i]];
        let m = [row(0), row(1), row(2)];
        let back = Place { m, t: [0.0; 3] };
        Place {
            m,
            t: mul(back.turn(f.o), -1.0),
        }
    }
    pub fn turn(&self, v: P) -> P {
        add(
            add(mul(self.m[0], v[0]), mul(self.m[1], v[1])),
            mul(self.m[2], v[2]),
        )
    }
    pub fn at(&self, p: P) -> P {
        add(self.turn(p), self.t)
    }
    /// `first`, then this.
    pub fn after(&self, first: &Place) -> Place {
        Place {
            m: first.m.map(|c| self.turn(c)),
            t: self.at(first.t),
        }
    }
    pub fn flips(&self) -> bool {
        dot(cross(self.m[0], self.m[1]), self.m[2]) < 0.0
    }
    /// A normal: turned by a square matrix, by the cofactors of an uneven one.
    pub fn turn_normal(&self, n: P) -> P {
        let [a, b, c] = self.m;
        let cof = Place {
            m: [cross(b, c), cross(c, a), cross(a, b)],
            t: [0.0; 3],
        };
        let s = if self.flips() { -1.0 } else { 1.0 };
        unit(mul(cof.turn(n), s)).unwrap_or(n)
    }
    pub fn frame(&self, f: &Frame) -> Option<Frame> {
        Frame::new(self.at(f.o), self.turn(f.z), Some(self.turn(f.x)))
    }
}

const MOST: usize = 26;

/// The span a parameter falls in.
fn span(k: &[f64], p: usize, n: usize, t: f64) -> usize {
    k[p..n].partition_point(|x| *x <= t).max(1) + p - 1
}

/// The `p + 1` basis functions on this span and their derivatives.
fn basis(k: &[f64], i: usize, p: usize, t: f64) -> ([f64; MOST], [f64; MOST]) {
    let (mut n, mut low, mut l, mut r) = ([0.0; MOST], [0.0; MOST], [0.0; MOST], [0.0; MOST]);
    n[0] = 1.0;
    for j in 1..=p {
        if j == p {
            low = n;
        }
        l[j] = t - k[i + 1 - j];
        r[j] = k[i + j] - t;
        let mut s = 0.0;
        for q in 0..j {
            let d = r[q + 1] + l[j - q];
            let v = if d == 0.0 { 0.0 } else { n[q] / d };
            n[q] = s + r[q + 1] * v;
            s = l[j - q] * v;
        }
        n[j] = s;
    }
    let mut d = [0.0; MOST];
    let part = |v: f64, w: f64| if w > 0.0 { v / w } else { 0.0 };
    for (q, d) in d.iter_mut().enumerate().take(p + 1) {
        let at = i - p + q;
        let a = if q > 0 {
            part(low[q - 1], k[at + p] - k[at])
        } else {
            0.0
        };
        let b = if q < p {
            part(low[q], k[at + p + 1] - k[at + 1])
        } else {
            0.0
        };
        *d = p as f64 * (a - b);
    }
    (n, d)
}

fn sound(k: &[f64], p: usize, n: usize) -> bool {
    (1..MOST).contains(&p)
        && n > p
        && k.len() == n + p + 1
        && k.windows(2).all(|w| w[0] <= w[1])
        && k[p] < k[n]
        && k.iter().all(|x| x.is_finite())
}

/// The knots without repeats, only those of the domain.
fn breaks(k: &[f64], p: usize, n: usize) -> Vec<f64> {
    let mut o = k[p..=n].to_vec();
    let least = (k[n] - k[p]) * 1e-9;
    o.dedup_by(|b, a| *b - *a < least);
    o
}

fn divide(a: [f64; 4]) -> P {
    [a[0] / a[3], a[1] / a[3], a[2] / a[3]]
}

#[derive(Clone, Debug)]
pub struct Spline {
    p: usize,
    k: Vec<f64>,
    /// Homogeneous.
    c: Vec<[f64; 4]>,
    closed: bool,
}

fn weigh(points: &[P], weights: Option<&[f64]>) -> Option<Vec<[f64; 4]>> {
    let good = weights
        .is_none_or(|w| w.len() == points.len() && w.iter().all(|w| *w > 0.0 && w.is_finite()));
    let c = points.iter().enumerate().map(|(i, p)| {
        let w = weights.map_or(1.0, |w| w[i]);
        [p[0] * w, p[1] * w, p[2] * w, w]
    });
    (good && points.iter().flatten().all(|v| v.is_finite())).then(|| c.collect())
}

impl Spline {
    pub fn new(p: usize, k: Vec<f64>, points: &[P], weights: Option<&[f64]>) -> Option<Spline> {
        if !sound(&k, p, points.len()) {
            return None;
        }
        let mut s = Spline {
            p,
            k,
            c: weigh(points, weights)?,
            closed: false,
        };
        let (a, b) = s.range();
        let size = points
            .iter()
            .map(|q| dist(*q, points[0]))
            .fold(0.0, f64::max);
        s.closed = dist(s.at(a), s.at(b)) < size * 1e-7;
        Some(s)
    }
    /// Of degree one: lines from point to point.
    pub fn straight(&self) -> bool {
        self.p == 1
    }
    fn range(&self) -> (f64, f64) {
        (self.k[self.p], self.k[self.c.len()])
    }
    fn at(&self, t: f64) -> P {
        let (a, b) = self.range();
        let t = if self.closed && !(a..=b).contains(&t) {
            a + (t - a).rem_euclid(b - a)
        } else {
            t.clamp(a, b)
        };
        let i = span(&self.k, self.p, self.c.len(), t);
        let (n, _) = basis(&self.k, i, self.p, t);
        let mut s = [0.0; 4];
        for (c, n) in self.c[i - self.p..=i].iter().zip(n) {
            for j in 0..4 {
                s[j] += c[j] * n;
            }
        }
        divide(s)
    }
}

#[derive(Clone, Debug)]
pub enum Curve {
    Line {
        o: P,
        d: P,
    },
    /// Circles and ellipses; the parameter is the angle.
    Round {
        f: Frame,
        a: f64,
        b: f64,
    },
    Parabola {
        f: Frame,
        a: f64,
    },
    Hyperbola {
        f: Frame,
        a: f64,
        b: f64,
    },
    Spline(Spline),
    Poly(Vec<P>),
    /// Pieces end to end, each from which parameter to which; piece `n` has the parameters
    /// `n..n+1`.
    Chain(Vec<(Curve, f64, f64)>),
}

impl Curve {
    pub fn at(&self, t: f64) -> P {
        match self {
            Curve::Line { o, d } => add(*o, mul(*d, t)),
            Curve::Round { f, a, b } => f.at(a * t.cos(), b * t.sin(), 0.0),
            Curve::Parabola { f, a } => f.at(a * t * t, 2.0 * a * t, 0.0),
            Curve::Hyperbola { f, a, b } => f.at(a * t.cosh(), b * t.sinh(), 0.0),
            Curve::Spline(s) => s.at(t),
            Curve::Poly(p) => {
                let t = t.clamp(0.0, (p.len() - 1) as f64);
                let i = (t as usize).min(p.len().saturating_sub(2));
                lerp(p[i], p[(i + 1).min(p.len() - 1)], t - i as f64)
            }
            Curve::Chain(c) => {
                let t = t.clamp(0.0, c.len() as f64);
                let i = (t as usize).min(c.len() - 1);
                let (c, a, b) = &c[i];
                c.at(a + (b - a) * (t - i as f64))
            }
        }
    }

    /// About how large it is; zero for endless lines.
    pub fn size(&self) -> f64 {
        let widest = |p: &mut dyn Iterator<Item = P>| {
            let first = p.next().unwrap_or_default();
            p.map(|q| dist(q, first)).fold(0.0, f64::max)
        };
        match self {
            Curve::Round { a, b, .. } => a.max(*b),
            Curve::Spline(s) => widest(&mut s.c.iter().map(|c| divide(*c))),
            Curve::Poly(p) => widest(&mut p.iter().copied()),
            Curve::Chain(c) => c
                .iter()
                .map(|(c, a, b)| {
                    dist(c.at(*a), c.at(*b)).max(dist(c.at(*a), c.at(f64::midpoint(*a, *b))))
                })
                .sum(),
            _ => 0.0,
        }
    }

    /// The range of the parameter; `None` for what has no ends, like a line.
    pub fn range(&self) -> Option<(f64, f64)> {
        match self {
            Curve::Line { .. } | Curve::Parabola { .. } | Curve::Hyperbola { .. } => None,
            Curve::Round { .. } => Some((0.0, TAU)),
            Curve::Spline(s) => Some(s.range()),
            Curve::Poly(p) => Some((0.0, (p.len() - 1) as f64)),
            Curve::Chain(c) => Some((0.0, c.len() as f64)),
        }
    }

    pub fn period(&self) -> Option<f64> {
        match self {
            Curve::Round { .. } => Some(TAU),
            Curve::Spline(s) if s.closed => Some(s.range().1 - s.range().0),
            _ => None,
        }
    }

    /// Parameters spread so closely that no bend is missed.
    fn scatter(&self) -> Vec<f64> {
        let fill = |b: &[f64], n: usize| {
            let mut o: Vec<f64> = b
                .windows(2)
                .flat_map(|w| (0..n).map(move |i| w[0] + (w[1] - w[0]) * i as f64 / n as f64))
                .collect();
            o.extend(b.last());
            o
        };
        match self {
            Curve::Line { .. } => vec![0.0],
            Curve::Round { .. } => fill(&[0.0, TAU], 48),
            Curve::Parabola { .. } | Curve::Hyperbola { .. } => fill(&[-8.0, 8.0], 64),
            Curve::Spline(s) => {
                let b = breaks(&s.k, s.p, s.c.len());
                let n = if s.p == 1 {
                    1
                } else {
                    (24 / b.len()).max(s.p + 1)
                };
                fill(&b, n)
            }
            Curve::Poly(p) => (0..p.len()).map(|i| i as f64).collect(),
            Curve::Chain(c) => c
                .iter()
                .enumerate()
                .flat_map(|(i, (c, a, b))| {
                    let n = if matches!(c, Curve::Line { .. }) {
                        1
                    } else {
                        24
                    };
                    (0..n).map(move |j| (i, *a, *b, j, n))
                })
                .map(|(i, _, _, j, n)| i as f64 + f64::from(j) / f64::from(n))
                .chain([c.len() as f64])
                .collect(),
        }
    }

    /// The parameter where `far(point)` is least. Not for lines.
    pub fn least(&self, far: impl Fn(P) -> f64) -> f64 {
        let ts = self.scatter();
        let score = |t: f64| far(self.at(t));
        let Some(best) = (0..ts.len()).min_by(|a, b| score(ts[*a]).total_cmp(&score(ts[*b])))
        else {
            return 0.0;
        };
        let (mut a, mut b) = (ts[best.saturating_sub(1)], ts[(best + 1).min(ts.len() - 1)]);
        if self.period().is_some() {
            if best == 0 {
                a = ts[0] - (ts[1] - ts[0]);
            } else if best == ts.len() - 1 {
                b = ts[best] + (ts[1] - ts[0]);
            }
        }
        // Golden section.
        const G: f64 = 0.618_033_988_749_895;
        let (mut c, mut d) = (b - G * (b - a), a + G * (b - a));
        let (mut fc, mut fd) = (score(c), score(d));
        for _ in 0..70 {
            if fc < fd {
                (b, d, fd) = (d, c, fc);
                c = b - G * (b - a);
                fc = score(c);
            } else {
                (a, c, fc) = (c, d, fd);
                d = a + G * (b - a);
                fd = score(d);
            }
            if b - a < 1e-13 * (1.0 + a.abs()) {
                break;
            }
        }
        let t = f64::midpoint(a, b);
        // Where it is an end or a knot, that very one.
        if score(ts[best]) <= score(t) {
            ts[best]
        } else {
            t
        }
    }

    pub fn find(&self, p: P) -> f64 {
        match self {
            Curve::Line { o, d } => dot(sub(p, *o), *d) / dot(*d, *d).max(1e-300),
            Curve::Round { f, a, b } => {
                let q = f.local(p);
                if (a - b).abs() < 1e-9 * a.abs() {
                    return q[1].atan2(q[0]).rem_euclid(TAU);
                }
                // An ellipse: guessed in the plane that makes it a circle, then a few steps.
                let mut t = (q[1] / b).atan2(q[0] / a);
                for _ in 0..12 {
                    let (s, c) = t.sin_cos();
                    let (x, y) = (a * c - q[0], b * s - q[1]);
                    let (dx, dy) = (-a * s, b * c);
                    let g = x * dx + y * dy;
                    let h = dx * dx + dy * dy - x * a * c - y * b * s;
                    if h <= 0.0 {
                        break;
                    }
                    t -= g / h;
                    if (g / h).abs() < 1e-14 {
                        break;
                    }
                }
                t.rem_euclid(TAU)
            }
            Curve::Parabola { f, a } => f.local(p)[1] / (2.0 * a),
            Curve::Hyperbola { f, b, .. } => (f.local(p)[1] / b).asinh(),
            _ => self.least(|q| dist(p, q)),
        }
    }

    /// The parameters to stop at from `a` to `b`, so that straight lines between them stay
    /// within `tol` of the curve and turn no more than `turn`.
    pub fn walk(&self, a: f64, b: f64, tol: f64, turn: f64) -> Vec<f64> {
        let mut stops = vec![a];
        let inner =
            |k: f64| k > a.min(b) + (b - a).abs() * 1e-9 && k < a.max(b) - (b - a).abs() * 1e-9;
        let pieces = match self {
            Curve::Line { .. } => 1,
            Curve::Spline(s) => {
                let mut k = breaks(&s.k, s.p, s.c.len());
                if s.closed {
                    let (x, y) = s.range();
                    let more: Vec<f64> = [x - y, y - x]
                        .iter()
                        .flat_map(|d| k.iter().map(move |k| k + d))
                        .collect();
                    k.extend(more);
                    k.sort_by(f64::total_cmp);
                    k.dedup_by(|b, a| *b - *a < (y - x) * 1e-9);
                }
                stops.extend(k.into_iter().filter(|k| inner(*k)));
                if s.p == 1 { 1 } else { 2 }
            }
            Curve::Poly(_) | Curve::Chain(_) => {
                let (x, y) = (a.min(b).ceil() as i64, a.max(b).floor() as i64);
                stops.extend((x..=y).map(|i| i as f64).filter(|k| inner(*k)));
                if matches!(self, Curve::Poly(_)) { 1 } else { 3 }
            }
            _ => ((b - a).abs() / 1.6).ceil().clamp(1.0, 64.0) as usize,
        };
        stops[1..].sort_by(|x, y| {
            if b >= a {
                x.total_cmp(y)
            } else {
                y.total_cmp(x)
            }
        });
        stops.push(b);
        if pieces == 1
            && !matches!(
                self,
                Curve::Round { .. } | Curve::Parabola { .. } | Curve::Hyperbola { .. }
            )
        {
            return stops;
        }
        let mut out = vec![a];
        for w in stops.windows(2) {
            for i in 0..pieces {
                let at = |i: usize| w[0] + (w[1] - w[0]) * i as f64 / pieces as f64;
                refine(&|t| self.at(t), at(i), at(i + 1), tol, turn, 9, &mut out);
            }
        }
        out
    }

    /// The whole of it as a run of points.
    pub fn whole(&self) -> Option<Vec<P>> {
        let (a, b) = self.range()?;
        Some(
            self.walk(a, b, self.size().max(1e-9) * super::FINE, super::TURN)
                .into_iter()
                .map(|t| self.at(t))
                .collect(),
        )
    }

    /// An edge: along the curve from point `a` to point `b`, all the way round when they are
    /// the same; at least `least` pieces.
    pub fn edge(&self, a: P, b: P, forward: bool, tol: f64, turn: f64, least: usize) -> Vec<P> {
        let (mut s, mut e) = (self.find(a), self.find(b));
        let near = dist(a, b) <= tol * 1e-3;
        if let Some(p) = self.period() {
            let slack = p * 1e-7;
            if forward {
                e = s + (e - s).rem_euclid(p);
                if e - s < slack || near {
                    e = s + p;
                }
            } else {
                e = s - (s - e).rem_euclid(p);
                if s - e < slack || near {
                    e = s - p;
                }
            }
        } else if near && let Some((x, y)) = self.range() {
            (s, e) = if forward { (x, y) } else { (y, x) };
        }
        let mut stops = self.walk(s, e, tol, turn);
        let each = least.div_ceil(stops.len() - 1);
        if each > 1 {
            stops = stops
                .windows(2)
                .flat_map(|w| (0..each).map(move |i| w[0] + (w[1] - w[0]) * i as f64 / each as f64))
                .chain([e])
                .collect();
        }
        let mut o: Vec<P> = stops.into_iter().map(|t| self.at(t)).collect();
        let last = o.len() - 1;
        o[0] = a;
        o[last] = b;
        o
    }

    pub fn moved(&self, m: &Place) -> Option<Curve> {
        // Anything but an even scale is rare; a circle is taken for a circle then too.
        let k = len(m.m[0]);
        Some(match self {
            Curve::Line { o, d } => Curve::Line {
                o: m.at(*o),
                d: m.turn(*d),
            },
            Curve::Round { f, a, b } => {
                let g = m.frame(f)?;
                // Mirrored, it runs the other way round: an axis that points to the other side.
                let g = if m.flips() {
                    Frame {
                        y: mul(g.y, -1.0),
                        z: mul(g.z, -1.0),
                        ..g
                    }
                } else {
                    g
                };
                let g = Frame {
                    y: unit(m.turn(f.y))?,
                    ..g
                };
                Curve::Round {
                    f: g,
                    a: a * k,
                    b: b * k,
                }
            }
            Curve::Parabola { f, a } => Curve::Parabola {
                f: Frame {
                    y: unit(m.turn(f.y))?,
                    ..m.frame(f)?
                },
                a: a * k,
            },
            Curve::Hyperbola { f, a, b } => Curve::Hyperbola {
                f: Frame {
                    y: unit(m.turn(f.y))?,
                    ..m.frame(f)?
                },
                a: a * k,
                b: b * k,
            },
            Curve::Spline(s) => Curve::Spline(Spline {
                c: s.c.iter().map(|c| shift(m, *c)).collect(),
                ..s.clone()
            }),
            Curve::Poly(p) => Curve::Poly(p.iter().map(|p| m.at(*p)).collect()),
            Curve::Chain(c) => Curve::Chain(
                c.iter()
                    .map(|(c, a, b)| Some((c.moved(m)?, *a, *b)))
                    .collect::<Option<_>>()?,
            ),
        })
    }
}

fn shift(m: &Place, c: [f64; 4]) -> [f64; 4] {
    let p = m.at(divide(c));
    [p[0] * c[3], p[1] * c[3], p[2] * c[3], c[3]]
}

fn refine(
    f: &dyn Fn(f64) -> P,
    a: f64,
    b: f64,
    tol: f64,
    turn: f64,
    depth: u32,
    out: &mut Vec<f64>,
) {
    let m = f64::midpoint(a, b);
    let (p, q, r) = (f(a), f(m), f(b));
    if depth > 0 && bends(p, q, r, tol, turn) {
        refine(f, a, m, tol, turn, depth - 1, out);
        refine(f, m, b, tol, turn, depth - 1, out);
    } else {
        out.push(b);
    }
}

/// The middle `q` is too far from the chord, or it turns too sharply.
fn bends(p: P, q: P, r: P, tol: f64, turn: f64) -> bool {
    let (d, e) = (sub(q, p), sub(r, q));
    let chord = sub(r, p);
    let l = len(chord);
    let off = if l > 1e-300 {
        len(cross(d, chord)) / l
    } else {
        len(d)
    };
    // A very small bend is not worth more points.
    off > tol || (off > tol * 0.02 && dot(d, e) < (turn * 0.5).cos() * len(d) * len(e))
}

#[derive(Debug)]
pub struct Sheet {
    p: [usize; 2],
    k: [Vec<f64>; 2],
    n: [usize; 2],
    c: Vec<[f64; 4]>,
    closed: [bool; 2],
    /// Sides that shrink to a point: which parameter is fixed, at what, and the point.
    poles: Vec<(usize, f64, P)>,
    size: f64,
    /// Where to start when looking for the parameters of a point.
    seeds: OnceLock<Vec<([f64; 2], P)>>,
}

impl Sheet {
    /// Control points along `v` first, then `u`.
    pub fn new(
        p: [usize; 2],
        k: [Vec<f64>; 2],
        n: [usize; 2],
        points: &[P],
        weights: Option<&[f64]>,
    ) -> Option<Sheet> {
        if !(sound(&k[0], p[0], n[0]) && sound(&k[1], p[1], n[1]) && points.len() == n[0] * n[1]) {
            return None;
        }
        let mut s = Sheet {
            p,
            k,
            n,
            c: weigh(points, weights)?,
            closed: [false; 2],
            poles: vec![],
            size: 0.0,
            seeds: OnceLock::new(),
        };
        s.settle();
        Some(s)
    }

    /// Which sides meet and which shrink to a point.
    fn settle(&mut self) {
        let size = self
            .c
            .iter()
            .map(|q| dist(divide(*q), divide(self.c[0])))
            .fold(0.0, f64::max);
        self.size = size;
        self.closed = [false; 2];
        self.poles.clear();
        let r = [self.range(0), self.range(1)];
        for a in 0..2 {
            let side = |v: f64| -> Vec<P> {
                let (x, y) = r[1 - a];
                (0..=12)
                    .map(|i| x + (y - x) * f64::from(i) / 12.0)
                    .map(|w| if a == 0 { self.at(v, w) } else { self.at(w, v) })
                    .collect()
            };
            let (low, high) = (side(r[a].0), side(r[a].1));
            let point = |s: &[P]| s.iter().all(|q| dist(*q, s[0]) < size * 1e-6);
            if low
                .iter()
                .zip(&high)
                .all(|(p, q)| dist(*p, *q) < size * 1e-6)
            {
                self.closed[a] = true;
                continue;
            }
            for (s, v) in [(&low, r[a].0), (&high, r[a].1)] {
                if point(s) {
                    self.poles.push((a, v, s[0]));
                }
            }
        }
    }

    fn range(&self, a: usize) -> (f64, f64) {
        (self.k[a][self.p[a]], self.k[a][self.n[a]])
    }

    fn inside(&self, a: usize, t: f64) -> f64 {
        let (x, y) = self.range(a);
        if self.closed[a] && !(x..=y).contains(&t) {
            x + (t - x).rem_euclid(y - x)
        } else {
            t.clamp(x, y)
        }
    }

    fn all(&self, u: f64, v: f64) -> (P, P, P) {
        let t = [self.inside(0, u), self.inside(1, v)];
        let i = [0, 1].map(|a| span(&self.k[a], self.p[a], self.n[a], t[a]));
        let (nu, du) = basis(&self.k[0], i[0], self.p[0], t[0]);
        let (nv, dv) = basis(&self.k[1], i[1], self.p[1], t[1]);
        let mut s = [[0.0; 4]; 3];
        for a in 0..=self.p[0] {
            let row = (i[0] - self.p[0] + a) * self.n[1] + i[1] - self.p[1];
            let mut r = [[0.0; 4]; 2];
            for (b, c) in self.c[row..=row + self.p[1]].iter().enumerate() {
                for j in 0..4 {
                    r[0][j] += c[j] * nv[b];
                    r[1][j] += c[j] * dv[b];
                }
            }
            for j in 0..4 {
                s[0][j] += r[0][j] * nu[a];
                s[1][j] += r[0][j] * du[a];
                s[2][j] += r[1][j] * nu[a];
            }
        }
        let p = divide(s[0]);
        let slope = |d: [f64; 4]| mul(sub([d[0], d[1], d[2]], mul(p, d[3])), 1.0 / s[0][3]);
        (p, slope(s[1]), slope(s[2]))
    }

    fn at(&self, u: f64, v: f64) -> P {
        self.all(u, v).0
    }

    fn samples(&self, a: usize) -> Vec<f64> {
        let b = breaks(&self.k[a], self.p[a], self.n[a]);
        let n = if self.p[a] == 1 {
            2
        } else {
            (12 / b.len()).max(3)
        };
        let n = if b.len() * n > 90 { 1 } else { n };
        let mut o: Vec<f64> = b
            .windows(2)
            .flat_map(|w| (0..n).map(move |i| w[0] + (w[1] - w[0]) * i as f64 / n as f64))
            .collect();
        o.extend(b.last());
        o
    }
}

/// The surface between two curves: `u` along them, `v` from the first to the second.
#[derive(Debug)]
pub struct Bridge {
    pub a: (Curve, f64, f64),
    pub b: (Curve, f64, f64),
}

impl Bridge {
    fn ends(&self, u: f64) -> (P, P) {
        let on = |c: &(Curve, f64, f64)| c.0.at(c.1 + (c.2 - c.1) * u);
        (on(&self.a), on(&self.b))
    }
}

#[derive(Debug)]
pub enum Surface {
    Plane(Frame),
    Cylinder(Frame, f64),
    /// The radius at the base, and how it changes with height.
    Cone(Frame, f64, f64),
    Sphere(Frame, f64),
    Torus(Frame, f64, f64),
    Sheet(Sheet),
    /// A curve drawn along a direction; `v` is how far.
    Pull(Curve, P),
    /// A curve turned about an axis; `u` is the angle.
    Spin(Curve, Frame),
    Bridge(Bridge),
    /// Two curves added, and a point: `u` along the first, `v` along the second.
    Sum(Curve, Curve, P),
    /// Moved along the normal.
    Offset(Box<Surface>, f64),
}

/// Which side, where it is, and the point it shrinks to.
pub type Pole = (usize, f64, P);

impl Surface {
    /// The surface of a curve drawn along a direction; a plane when it is a line.
    pub fn pull(c: Curve, d: P) -> Option<Surface> {
        if let Curve::Line { o, d: e } = &c {
            return Some(Surface::Plane(Frame::new(*o, cross(*e, d), Some(*e))?));
        }
        unit(d)?;
        Some(Surface::Pull(c, d))
    }

    /// The surface of a curve turned about an axis; a plane, cylinder or cone when it is a
    /// line. The second value: it faces the other way than defined.
    pub fn spin(c: Curve, o: P, axis: P) -> Option<(Surface, bool)> {
        if let Curve::Line { o: a, d } = &c {
            let d = unit(*d)?;
            // A point far from the axis gives the direction of x.
            let f = Frame::new(o, axis, None)?;
            let (p, q) = (f.local(*a), f.local(add(*a, d)));
            let far = if p[0].hypot(p[1]) > q[0].hypot(q[1]) {
                p
            } else {
                q
            };
            let r = far[0].hypot(far[1]);
            let f = Frame::new(o, axis, Some(f.along(far[0], far[1], 0.0)))?;
            let (p, d) = (f.local(*a), [dot(d, f.x), dot(d, f.y), dot(d, f.z)]);
            if r > 1e-12 && p[1].abs() < 1e-9 * r && d[1].abs() < 1e-9 {
                let down = d[2] < 0.0;
                return Some(if d[2].abs() < 1e-9 {
                    let o = f.at(0.0, 0.0, p[2]);
                    // A line that runs outward makes one that faces down.
                    let z = mul(f.z, if d[0] > 0.0 { -1.0 } else { 1.0 });
                    (Surface::Plane(Frame::new(o, z, Some(f.x))?), false)
                } else if d[0].abs() < 1e-9 {
                    (Surface::Cylinder(f, p[0]), down)
                } else {
                    let k = d[0] / d[2];
                    let r = p[0] - p[2] * k;
                    // The base of a cone is where its radius is positive.
                    let lift = if r > 0.0 { 0.0 } else { (1.0 - r) / k };
                    (
                        Surface::Cone(
                            Frame {
                                o: f.at(0.0, 0.0, lift),
                                ..f
                            },
                            r + lift * k,
                            k,
                        ),
                        down,
                    )
                });
            }
        }
        Some((Surface::Spin(c, Frame::new(o, axis, None)?), false))
    }

    pub fn at(&self, u: f64, v: f64) -> P {
        match self {
            Surface::Plane(f) => f.at(u, v, 0.0),
            Surface::Cylinder(f, r) => f.at(r * u.cos(), r * u.sin(), v),
            Surface::Cone(f, r, k) => {
                let r = r + v * k;
                f.at(r * u.cos(), r * u.sin(), v)
            }
            Surface::Sphere(f, r) => {
                f.at(r * v.cos() * u.cos(), r * v.cos() * u.sin(), r * v.sin())
            }
            Surface::Torus(f, a, b) => {
                let r = a + b * v.cos();
                f.at(r * u.cos(), r * u.sin(), b * v.sin())
            }
            Surface::Sheet(s) => s.at(u, v),
            Surface::Pull(c, d) => add(c.at(u), mul(*d, v)),
            Surface::Spin(c, f) => {
                let q = f.local(c.at(v));
                let (s, k) = u.sin_cos();
                f.at(q[0] * k - q[1] * s, q[0] * s + q[1] * k, q[2])
            }
            Surface::Bridge(b) => {
                let (p, q) = b.ends(u);
                lerp(p, q, v)
            }
            Surface::Sum(a, b, o) => add(add(a.at(u), b.at(v)), *o),
            Surface::Offset(s, d) => add(s.at(u, v), mul(s.normal(u, v), *d)),
        }
    }

    /// The natural range of a parameter; `None` without ends.
    pub fn range(&self, a: usize) -> Option<(f64, f64)> {
        match self {
            Surface::Plane(_) => None,
            Surface::Cylinder(..) | Surface::Cone(..) | Surface::Spin(..) if a == 0 => {
                Some((0.0, TAU))
            }
            Surface::Cylinder(..) | Surface::Cone(..) => None,
            Surface::Sphere(..) => Some(if a == 0 {
                (0.0, TAU)
            } else {
                (-FRAC_PI_2, FRAC_PI_2)
            }),
            Surface::Torus(..) => Some((0.0, TAU)),
            Surface::Sheet(s) => Some(s.range(a)),
            Surface::Pull(c, _) if a == 0 => c.range(),
            Surface::Pull(..) => None,
            Surface::Spin(c, _) => c.range(),
            Surface::Bridge(_) => Some((0.0, 1.0)),
            Surface::Sum(c, _, _) if a == 0 => c.range(),
            Surface::Sum(_, c, _) => c.range(),
            Surface::Offset(s, _) => s.range(a),
        }
    }

    pub fn period(&self, a: usize) -> Option<f64> {
        match self {
            Surface::Cylinder(..) | Surface::Cone(..) | Surface::Sphere(..) | Surface::Spin(..)
                if a == 0 =>
            {
                Some(TAU)
            }
            Surface::Torus(..) => Some(TAU),
            Surface::Sheet(s) if s.closed[a] => Some(s.range(a).1 - s.range(a).0),
            Surface::Pull(c, _) if a == 0 => c.period(),
            Surface::Spin(c, _) => c.period(),
            Surface::Sum(c, _, _) if a == 0 => c.period(),
            Surface::Sum(_, c, _) => c.period(),
            Surface::Offset(s, _) => s.period(a),
            _ => None,
        }
    }

    pub fn poles(&self) -> Vec<Pole> {
        match self {
            Surface::Cone(f, r, k) if *k != 0.0 => vec![(1, -r / k, f.at(0.0, 0.0, -r / k))],
            Surface::Sphere(f, r) => vec![
                (1, -FRAC_PI_2, f.at(0.0, 0.0, -r)),
                (1, FRAC_PI_2, f.at(0.0, 0.0, *r)),
            ],
            // A torus thicker than its hole: it shrinks to two points on the axis.
            Surface::Torus(f, a, b) if b >= a => {
                let v = (-a / b).acos();
                [v, TAU - v]
                    .map(|v| (1, v, f.at(0.0, 0.0, b * v.sin())))
                    .to_vec()
            }
            Surface::Sheet(s) => s.poles.clone(),
            Surface::Spin(c, f) => {
                let Some((a, b)) = c.range() else {
                    return vec![];
                };
                let mut o = vec![];
                for v in [a, b] {
                    let q = f.local(c.at(v));
                    let mid = f.local(c.at(f64::midpoint(a, b)));
                    if q[0].hypot(q[1]) < 1e-7 * (mid[0].hypot(mid[1]) + dist(q, mid)) {
                        o.push((1, v, f.at(0.0, 0.0, q[2])));
                    }
                }
                o
            }
            Surface::Offset(s, _) => s
                .poles()
                .into_iter()
                .map(|(a, v, _)| {
                    (
                        a,
                        v,
                        if a == 1 {
                            self.at(0.0, v)
                        } else {
                            self.at(v, 0.0)
                        },
                    )
                })
                .collect(),
            _ => vec![],
        }
    }

    fn slopes(&self, u: f64, v: f64) -> (P, P) {
        if let Surface::Sheet(s) = self {
            let (_, a, b) = s.all(u, v);
            return (a, b);
        }
        // Differences for the rest; the step goes by the size of the parameter, and inward at
        // the rim.
        let step = |a: usize, t: f64| {
            let r = self.range(a);
            let h = r.map_or(1.0, |r| r.1 - r.0).min(1.0) * 1e-6;
            let (lo, hi) = r
                .filter(|_| self.period(a).is_none())
                .unwrap_or((f64::MIN, f64::MAX));
            ((t - h).max(lo), (t + h).min(hi))
        };
        let ((a, b), (c, d)) = (step(0, u), step(1, v));
        (
            mul(sub(self.at(b, v), self.at(a, v)), 1.0 / (b - a)),
            mul(sub(self.at(u, d), self.at(u, c)), 1.0 / (d - c)),
        )
    }

    /// The unit normal: the direction of `u` crossed with that of `v`.
    pub fn normal(&self, u: f64, v: f64) -> P {
        match self {
            Surface::Plane(f) => f.z,
            Surface::Cylinder(f, _) => f.along(u.cos(), u.sin(), 0.0),
            Surface::Cone(f, r, k) => {
                let s = if r + v * k < 0.0 { -1.0 } else { 1.0 };
                unit(f.along(u.cos() * s, u.sin() * s, -k * s)).unwrap_or(f.z)
            }
            Surface::Sphere(f, _) => f.along(v.cos() * u.cos(), v.cos() * u.sin(), v.sin()),
            Surface::Torus(f, _, _) => f.along(v.cos() * u.cos(), v.cos() * u.sin(), v.sin()),
            Surface::Offset(s, _) => s.normal(u, v),
            _ => {
                let (mut u, mut v) = (u, v);
                for i in 0..4 {
                    let (a, b) = self.slopes(u, v);
                    let n = cross(a, b);
                    if len(n) > 1e-9 * (dot(a, a) + dot(b, b))
                        && let Some(n) = unit(n)
                    {
                        return n;
                    }
                    // Where it shrinks to a point there is no normal: look a little further in.
                    let k = 1e-4 * 8f64.powi(i);
                    let toward = |a: usize, t: f64| {
                        self.range(a)
                            .map_or(t, |r| t + (f64::midpoint(r.0, r.1) - t) * k)
                    };
                    (u, v) = (toward(0, u), toward(1, v));
                }
                [0.0, 0.0, 1.0]
            }
        }
    }

    /// The parameters nearest to a point. `near` is what a point beside it has: quicker, and
    /// less likely to jump elsewhere.
    pub fn find(&self, p: P, near: Option<[f64; 2]>) -> [f64; 2] {
        match self {
            Surface::Plane(f) => {
                let q = f.local(p);
                [q[0], q[1]]
            }
            Surface::Cylinder(f, _) => {
                let q = f.local(p);
                [q[1].atan2(q[0]), q[2]]
            }
            Surface::Cone(f, r, k) => {
                let q = f.local(p);
                // The half of a cone beyond its tip: half a turn away.
                let s = if r + q[2] * k < 0.0 { -1.0 } else { 1.0 };
                [(q[1] * s).atan2(q[0] * s), q[2]]
            }
            Surface::Sphere(f, _) => {
                let q = f.local(p);
                [q[1].atan2(q[0]), q[2].atan2(q[0].hypot(q[1]))]
            }
            Surface::Torus(f, a, _) => {
                let q = f.local(p);
                [q[1].atan2(q[0]), q[2].atan2(q[0].hypot(q[1]) - a)]
            }
            Surface::Pull(c, d) => {
                let e = mul(*d, 1.0 / dot(*d, *d));
                let u = c.least(|q| {
                    let w = sub(p, q);
                    len(sub(w, mul(*d, dot(w, e))))
                });
                [u, dot(sub(p, c.at(u)), e)]
            }
            Surface::Spin(c, f) => {
                let q = f.local(p);
                let r = q[0].hypot(q[1]);
                let v = match c {
                    // A slanted line turned about: the nearest in the plane of radius and
                    // height.
                    Curve::Line { .. } => {
                        let (a, b) = (f.local(c.at(0.0)), f.local(c.at(1.0)));
                        if (b[2] - a[2]).abs() > 1e-12 {
                            (q[2] - a[2]) / (b[2] - a[2])
                        } else {
                            0.0
                        }
                    }
                    _ => c.least(|w| {
                        let w = f.local(w);
                        (w[0].hypot(w[1]) - r).hypot(w[2] - q[2])
                    }),
                };
                let w = f.local(c.at(v));
                [q[1].atan2(q[0]) - w[1].atan2(w[0]), v]
            }
            Surface::Offset(s, _) => s.find(p, near),
            Surface::Sheet(s) => {
                if let Some(n) = near {
                    let (t, d) = self.close_in(p, n);
                    if d < s.size * 1e-5 {
                        return t;
                    }
                }
                let seeds = s.seeds.get_or_init(|| {
                    let (us, vs) = (s.samples(0), s.samples(1));
                    us.iter()
                        .flat_map(|u| vs.iter().map(|v| ([*u, *v], s.at(*u, *v))))
                        .collect()
                });
                self.nearest(p, seeds, near)
            }
            Surface::Bridge(_) => {
                let seeds: Vec<_> = (0..=32)
                    .flat_map(|i| (0..=4).map(move |j| [f64::from(i) / 32.0, f64::from(j) / 4.0]))
                    .map(|t| (t, self.at(t[0], t[1])))
                    .collect();
                self.nearest(p, &seeds, near)
            }
            Surface::Sum(a, b, _) => {
                if let Some(n) = near {
                    let (t, d) = self.close_in(p, n);
                    if d < (a.size() + b.size()) * 1e-5 {
                        return t;
                    }
                }
                let (us, vs) = (a.scatter(), b.scatter());
                let seeds: Vec<_> = us
                    .iter()
                    .flat_map(|u| vs.iter().map(move |v| [*u, *v]))
                    .map(|t| (t, self.at(t[0], t[1])))
                    .collect();
                self.nearest(p, &seeds, near)
            }
        }
    }

    fn nearest(&self, p: P, seeds: &[([f64; 2], P)], near: Option<[f64; 2]>) -> [f64; 2] {
        let mut order: Vec<(f64, [f64; 2])> =
            seeds.iter().map(|(t, q)| (dist(p, *q), *t)).collect();
        let n = order.len().min(6);
        if order.len() > n {
            order.select_nth_unstable_by(n, |a, b| a.0.total_cmp(&b.0));
            order.truncate(n);
        }
        let mut best = (f64::MAX, [0.0; 2]);
        for t in order.into_iter().map(|o| o.1).chain(near) {
            let (t, d) = self.close_in(p, t);
            if d < best.0 {
                best = (d, t);
            }
        }
        best.1
    }

    /// Step by step closer from `t`: the parameters it stops at and how far that is.
    fn close_in(&self, p: P, t: [f64; 2]) -> ([f64; 2], f64) {
        let keep = |a: usize, x: f64| match (self.period(a), self.range(a)) {
            (None, Some((lo, hi))) => x.clamp(lo, hi),
            _ => x,
        };
        let (mut t, mut d) = (t, dist(p, self.at(t[0], t[1])));
        for _ in 0..24 {
            let (a, b) = self.slopes(t[0], t[1]);
            let e = sub(p, self.at(t[0], t[1]));
            let (aa, ab, bb) = (dot(a, a), dot(a, b), dot(b, b));
            let (aa, bb) = (aa * (1.0 + 1e-12) + 1e-300, bb * (1.0 + 1e-12) + 1e-300);
            let det = aa * bb - ab * ab;
            let (x, y) = (dot(a, e), dot(b, e));
            let step = if det > 1e-14 * aa * bb {
                [(x * bb - y * ab) / det, (y * aa - x * ab) / det]
            } else {
                [x / aa * 0.5, y / bb * 0.5]
            };
            // Next to a pole a step round it means nothing and comes out as large as it likes.
            let step = [0, 1].map(|a| match self.period(a) {
                Some(p) => step[a].clamp(-0.25 * p, 0.25 * p),
                None => step[a],
            });
            let mut k = 1.0;
            let mut moved = false;
            for _ in 0..8 {
                let n = [keep(0, t[0] + step[0] * k), keep(1, t[1] + step[1] * k)];
                let m = dist(p, self.at(n[0], n[1]));
                if m < d {
                    moved = d - m > d * 1e-6;
                    (t, d) = (n, m);
                    break;
                }
                k *= 0.5;
            }
            if !moved {
                break;
            }
        }
        (t, d)
    }

    /// Where to stop in `[a, b]` of parameter `axis`; `cross` is the range of the other one.
    pub fn stops(
        &self,
        axis: usize,
        a: f64,
        b: f64,
        cross: (f64, f64),
        tol: f64,
        turn: f64,
    ) -> Vec<f64> {
        let round = |r: f64| {
            let r = r.abs().max(1e-300);
            let step = (2.0 * (1.0 - tol / r).max(-1.0).acos()).min(turn);
            (((b - a) / step).ceil() as usize).clamp(1, 720)
        };
        let even = |n: usize| {
            (0..=n)
                .map(|i| a + (b - a) * i as f64 / n as f64)
                .collect::<Vec<_>>()
        };
        match self {
            Surface::Plane(_) => return even(1),
            Surface::Cylinder(_, r) => return even(if axis == 0 { round(*r) } else { 1 }),
            Surface::Cone(_, r, k) => {
                let r = (r + cross.0 * k).abs().max((r + cross.1 * k).abs());
                return even(if axis == 0 { round(r) } else { 1 });
            }
            Surface::Sphere(_, r) => return even(round(*r)),
            Surface::Torus(_, x, y) => return even(round(if axis == 0 { x + y } else { *y })),
            Surface::Pull(c, _) => {
                return if axis == 0 {
                    c.walk(a, b, tol, turn)
                } else {
                    even(1)
                };
            }
            Surface::Sum(c, d, _) => {
                return if axis == 0 { c } else { d }.walk(a, b, tol, turn);
            }
            Surface::Offset(s, d) if matches!(**s, Surface::Plane(_)) && d.is_finite() => {
                return even(1);
            }
            _ => {}
        }
        // Several parallel lines together: a piece is divided when any of them bends there.
        const LINES: usize = 9;
        let at = |i: usize, t: f64| {
            let w = cross.0 + (cross.1 - cross.0) * i as f64 / (LINES - 1) as f64;
            if axis == 0 {
                self.at(t, w)
            } else {
                self.at(w, t)
            }
        };
        let mut marks = vec![a];
        let first = match self {
            Surface::Sheet(s) => {
                let (x, y) = s.range(axis);
                let k = breaks(&s.k[axis], s.p[axis], s.n[axis]);
                let turns: &[f64] = if s.closed[axis] {
                    &[-1.0, 0.0, 1.0]
                } else {
                    &[0.0]
                };
                marks.extend(
                    turns
                        .iter()
                        .flat_map(|d| k.iter().map(move |k| k + d * (y - x)))
                        .filter(|k| *k > a + (b - a) * 1e-6 && *k < b - (b - a) * 1e-6),
                );
                if s.p[axis] == 1 { 1 } else { 2 }
            }
            Surface::Bridge(_) if axis == 1 => return even(4),
            _ => 8,
        };
        marks.push(b);
        marks.sort_by(f64::total_cmp);
        marks.dedup_by(|y, x| *y - *x < (b - a) * 1e-6);
        let mut out = vec![a];
        let mut stack = vec![];
        for w in marks.windows(2) {
            for i in 0..first {
                let t = |i: i32| w[0] + (w[1] - w[0]) * f64::from(i) / f64::from(first);
                stack.push((t(i), t(i + 1), 7));
                while let Some((x, y, depth)) = stack.pop() {
                    let m = f64::midpoint(x, y);
                    if depth > 0
                        && (0..LINES).any(|i| bends(at(i, x), at(i, m), at(i, y), tol, turn))
                    {
                        stack.push((m, y, depth - 1));
                        stack.push((x, m, depth - 1));
                    } else {
                        out.push(y);
                    }
                }
            }
        }
        // Of degree one it is straight between knots: no need to stop at each.
        out
    }

    /// About how large the whole surface is; zero for an endless one.
    pub fn size(&self) -> f64 {
        let (Some(u), Some(v)) = (self.range(0), self.range(1)) else {
            return 0.0;
        };
        let at = |i: i32, r: (f64, f64)| r.0 + (r.1 - r.0) * f64::from(i) / 5.0;
        let first = self.at(u.0, v.0);
        (0..36)
            .map(|i| dist(first, self.at(at(i / 6, u), at(i % 6, v))))
            .fold(0.0, f64::max)
    }

    pub fn moved(&self, m: &Place) -> Option<Surface> {
        let k = len(m.m[0]);
        Some(match self {
            Surface::Plane(f) => Surface::Plane(m.frame(f)?),
            Surface::Cylinder(f, r) => Surface::Cylinder(m.frame(f)?, r * k),
            Surface::Cone(f, r, t) => Surface::Cone(m.frame(f)?, r * k, *t),
            Surface::Sphere(f, r) => Surface::Sphere(m.frame(f)?, r * k),
            Surface::Torus(f, a, b) => Surface::Torus(m.frame(f)?, a * k, b * k),
            Surface::Sheet(s) => {
                let mut n = Sheet {
                    p: s.p,
                    k: s.k.clone(),
                    n: s.n,
                    c: s.c.iter().map(|c| shift(m, *c)).collect(),
                    closed: s.closed,
                    poles: vec![],
                    size: 0.0,
                    seeds: OnceLock::new(),
                };
                n.settle();
                Surface::Sheet(n)
            }
            Surface::Pull(c, d) => Surface::Pull(c.moved(m)?, m.turn(*d)),
            Surface::Spin(c, f) => Surface::Spin(c.moved(m)?, m.frame(f)?),
            Surface::Bridge(b) => Surface::Bridge(Bridge {
                a: (b.a.0.moved(m)?, b.a.1, b.a.2),
                b: (b.b.0.moved(m)?, b.b.1, b.b.2),
            }),
            Surface::Sum(a, b, o) => Surface::Sum(a.moved(m)?, b.moved(m)?, sub(m.turn(*o), m.t)),
            Surface::Offset(s, d) => Surface::Offset(Box::new(s.moved(m)?), d * k),
        })
    }
}
