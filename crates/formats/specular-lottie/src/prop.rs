//! Animatable properties: a fixed value or keyframes with cubic-bezier easing (the out
//! tangent of a key and the in tangent of the next, for each number or for all), hold keys,
//! and spatial tangents for positions, followed at an even pace; shape paths interpolate
//! vertex by vertex. An expression, when it can be read, has the last word.

use std::sync::Arc;

use serde_json::Value;
use specular_drawpage::kurbo::{CubicBez, ParamCurve, ParamCurveArclen};
use specular_drawpage::{Affine, BezPath, Point};

use crate::expr::{Around, Expr, Motion};

/// Easing: the control points out of a key and into the next, x1, y1, x2, y2.
pub(crate) type Ease = [f64; 4];

/// A key of a numeric property.
#[derive(Clone, Debug)]
pub(crate) struct Key {
    pub t: f64,
    pub s: Vec<f64>,
    /// The end value (old exports; newer ones use the next key's start).
    pub e: Option<Vec<f64>>,
    /// Easing towards the next key, for each number; the last one goes for those after it,
    /// and none is even.
    pub ease: Vec<Ease>,
    pub hold: bool,
    /// Spatial tangents (positions), relative to the start and end values.
    pub to: Option<Vec<f64>>,
    pub ti: Option<Vec<f64>>,
}

#[derive(Clone, Debug)]
pub(crate) enum Prop {
    Fixed(Vec<f64>),
    Keys(Vec<Key>),
    Told(Box<Prop>, Expr),
}

/// Where properties are read: what expressions can ask about, and those not understood.
pub(crate) struct Reader<'a> {
    pub around: Arc<Around>,
    pub notes: &'a std::cell::RefCell<Vec<String>>,
}

impl Reader<'_> {
    /// Counts `what` as not drawn, once.
    pub fn note(&self, what: &str) {
        let mut n = self.notes.borrow_mut();
        if !n.iter().any(|x| x == what) {
            n.push(what.to_owned());
        }
    }

    /// The property's expression, if it has one that can be read and gives something.
    fn told(&self, v: &Value, m: &dyn Motion) -> Option<Expr> {
        let text = v.get("x")?.as_str()?;
        if text.trim().is_empty() {
            return None;
        }
        let e = Expr::parse(text, &self.around)
            .filter(|e| e.at(m, 0.0).is_some() && e.at(m, self.around.duration / 2.0).is_some());
        if e.is_none() {
            self.note("expressions");
        }
        e
    }

    pub fn prop(&self, v: Option<&Value>, default: &[f64]) -> Prop {
        let p = Prop::parse(v, default);
        match v.and_then(|v| self.told(v, &p)) {
            Some(e) => Prop::Told(Box::new(p), e),
            None => p,
        }
    }

    pub fn path(&self, v: Option<&Value>) -> PathProp {
        let p = PathProp::parse(v);
        let times = Times(p.times());
        match v.and_then(|v| self.told(v, &times)) {
            Some(e) => PathProp::Told(Box::new(p), e),
            None => p,
        }
    }
}

fn nums(v: &Value) -> Option<Vec<f64>> {
    match v {
        Value::Number(n) => Some(vec![n.as_f64()?]),
        Value::Array(a) => a.iter().map(Value::as_f64).collect(),
        _ => None,
    }
}

/// The easing of a key: each part a number or a list of them.
fn eases(key: &Value) -> Vec<Ease> {
    let part = |p: &str| key.pointer(p).and_then(nums).unwrap_or_default();
    let all = [part("/o/x"), part("/o/y"), part("/i/x"), part("/i/y")];
    let n = all.iter().map(Vec::len).max().unwrap_or(0);
    (0..n)
        .map(|i| {
            let at = |k: usize, d: f64| all[k].get(i).or(all[k].last()).copied().unwrap_or(d);
            [at(0, 0.0), at(1, 0.0), at(2, 1.0), at(3, 1.0)]
        })
        .collect()
}

fn hold(key: &Value) -> bool {
    key.get("h")
        .is_some_and(|h| h.as_i64() == Some(1) || h.as_bool() == Some(true))
}

impl Motion for Prop {
    fn value(&self, t: f64) -> Vec<f64> {
        self.at(t)
    }
    fn keys(&self) -> Vec<f64> {
        match self {
            Prop::Fixed(_) => Vec::new(),
            Prop::Keys(k) => k.iter().map(|k| k.t).collect(),
            Prop::Told(p, _) => p.keys(),
        }
    }
}

impl Prop {
    pub fn parse(v: Option<&Value>, default: &[f64]) -> Prop {
        let Some(v) = v else {
            return Prop::Fixed(default.to_vec());
        };
        // Some writers give the bare value.
        if let Some(n) = nums(v) {
            return Prop::Fixed(n);
        }
        let k = v.get("k");
        let animated = v.get("a").and_then(Value::as_i64) == Some(1)
            || k.and_then(Value::as_array)
                .and_then(|a| a.first())
                .is_some_and(|f| f.get("t").is_some());
        if animated && let Some(Value::Array(keys)) = k {
            let mut out: Vec<Key> = Vec::new();
            for key in keys {
                let Some(t) = key.get("t").and_then(Value::as_f64) else {
                    continue;
                };
                let s = match key.get("s").and_then(nums) {
                    Some(s) => s,
                    // A last key of old exports carries only its time.
                    None => match out.last() {
                        Some(Key { e: Some(e), .. }) => e.clone(),
                        Some(Key { s, .. }) => s.clone(),
                        None => continue,
                    },
                };
                out.push(Key {
                    t,
                    s,
                    e: key.get("e").and_then(nums),
                    ease: eases(key),
                    hold: hold(key),
                    to: key.get("to").and_then(nums),
                    ti: key.get("ti").and_then(nums),
                });
            }
            if out.is_empty() {
                return Prop::Fixed(default.to_vec());
            }
            return Prop::Keys(out);
        }
        Prop::Fixed(k.and_then(nums).unwrap_or_else(|| default.to_vec()))
    }

    pub fn at(&self, t: f64) -> Vec<f64> {
        match self {
            Prop::Fixed(v) => v.clone(),
            Prop::Told(p, e) => e.at(&**p, t).unwrap_or_else(|| p.at(t)),
            Prop::Keys(keys) => {
                let (a, b, f) = match segment(keys, t, |k| k.t) {
                    Segment::Before => return keys[0].s.clone(),
                    Segment::After => {
                        let l = &keys[keys.len() - 1];
                        return if keys.len() > 1 && l.e.is_none() {
                            l.s.clone()
                        } else {
                            l.e.clone().unwrap_or_else(|| l.s.clone())
                        };
                    }
                    Segment::Between(i, f) => (&keys[i], &keys[i + 1], f),
                };
                if a.hold {
                    return a.s.clone();
                }
                between(a, a.e.as_ref().unwrap_or(&b.s), f)
            }
        }
    }

    pub fn num(&self, t: f64) -> f64 {
        self.at(t).first().copied().unwrap_or(0.0)
    }

    pub fn point(&self, t: f64) -> Point {
        let v = self.at(t);
        Point::new(
            v.first().copied().unwrap_or(0.0),
            v.get(1).copied().unwrap_or(0.0),
        )
    }
}

/// The value `f` of the way from key `a` to `end`.
fn between(a: &Key, end: &[f64], f: f64) -> Vec<f64> {
    let eased = |d: usize| match a.ease.get(d).or(a.ease.last()) {
        Some(e) => ease((e[0], e[1]), (e[2], e[3]), f),
        None => f,
    };
    if let (Some(to), Some(ti)) = (&a.to, &a.ti)
        && a.s.len() >= 2
        && end.len() >= 2
        && to.iter().chain(ti).any(|v| *v != 0.0)
    {
        // A position along its spatial curve, as far as the easing says.
        let g = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
        let p = |v: &[f64]| Point::new(g(v, 0), g(v, 1));
        let (p0, p3) = (p(&a.s), p(end));
        let c = CubicBez::new(p0, p0 + p(to).to_vec2(), p3 + p(ti).to_vec2(), p3);
        let e = eased(0);
        let u = if (0.0..=1.0).contains(&e) {
            c.inv_arclen(c.arclen(0.05) * e, 0.05)
        } else {
            e
        };
        let q = c.eval(u);
        let mut out = vec![q.x, q.y];
        for (d, (s, n)) in a.s.iter().zip(end).enumerate().skip(2) {
            let v = 1.0 - e;
            out.push(
                v * v * v * s
                    + 3.0 * v * v * e * (s + g(to, d))
                    + 3.0 * v * e * e * (n + g(ti, d))
                    + e * e * e * n,
            );
        }
        return out;
    }
    a.s.iter()
        .zip(end)
        .enumerate()
        .map(|(d, (x, y))| x + (y - x) * eased(d))
        .collect()
}

pub(crate) enum Segment {
    Before,
    After,
    Between(usize, f64),
}

pub(crate) fn segment<K>(keys: &[K], t: f64, time: impl Fn(&K) -> f64) -> Segment {
    if keys.is_empty() || t < time(&keys[0]) {
        return Segment::Before;
    }
    for i in 0..keys.len() - 1 {
        let (t0, t1) = (time(&keys[i]), time(&keys[i + 1]));
        if t < t1 {
            let f = if t1 > t0 { (t - t0) / (t1 - t0) } else { 1.0 };
            return Segment::Between(i, f.clamp(0.0, 1.0));
        }
    }
    Segment::After
}

/// The eased fraction for `x` on the curve (0,0), `o`, `i`, (1,1).
pub(crate) fn ease(o: (f64, f64), i: (f64, f64), x: f64) -> f64 {
    let (x1, y1, x2, y2) = (o.0.clamp(0.0, 1.0), o.1, i.0.clamp(0.0, 1.0), i.1);
    if (x1 - y1).abs() < 1e-9 && (x2 - y2).abs() < 1e-9 {
        return x;
    }
    let bez = |a: f64, b: f64, s: f64| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    // Solve x(s) = x by bisection (monotonic in s for x control points in [0, 1]).
    let (mut lo, mut hi) = (0.0, 1.0);
    let mut s = x;
    for _ in 0..40 {
        let v = bez(x1, x2, s);
        if (v - x).abs() < 1e-7 {
            break;
        }
        if v < x {
            lo = s;
        } else {
            hi = s;
        }
        s = (lo + hi) / 2.0;
    }
    bez(y1, y2, s)
}

/// A bezier path: vertices with in and out tangents (relative to the vertex).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Bez {
    pub closed: bool,
    pub v: Vec<[f64; 2]>,
    pub i: Vec<[f64; 2]>,
    pub o: Vec<[f64; 2]>,
}

fn pairs(v: Option<&Value>) -> Vec<[f64; 2]> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|p| {
                    let p = nums(p).unwrap_or_default();
                    [
                        p.first().copied().unwrap_or(0.0),
                        p.get(1).copied().unwrap_or(0.0),
                    ]
                })
                .collect()
        })
        .unwrap_or_default()
}

impl Bez {
    fn parse(v: &Value) -> Option<Bez> {
        let v = match v {
            Value::Array(a) => a.first()?,
            v => v,
        };
        let verts = pairs(v.get("v"));
        let n = verts.len();
        let mut i = pairs(v.get("i"));
        let mut o = pairs(v.get("o"));
        i.resize(n, [0.0, 0.0]);
        o.resize(n, [0.0, 0.0]);
        Some(Bez {
            closed: v.get("c").and_then(Value::as_bool).unwrap_or(false),
            v: verts,
            i,
            o,
        })
    }

    /// A vertex with its tangents.
    pub fn push(&mut self, v: [f64; 2], i: [f64; 2], o: [f64; 2]) {
        self.v.push(v);
        self.i.push(i);
        self.o.push(o);
    }

    /// Straight lines through `v`.
    pub fn lines(v: Vec<[f64; 2]>, closed: bool) -> Bez {
        Bez {
            closed,
            i: vec![[0.0; 2]; v.len()],
            o: vec![[0.0; 2]; v.len()],
            v,
        }
    }

    pub fn moved(&self, m: Affine) -> Bez {
        let c = m.as_coeffs();
        let turn = |p: &[f64; 2]| [c[0] * p[0] + c[2] * p[1], c[1] * p[0] + c[3] * p[1]];
        Bez {
            closed: self.closed,
            v: self
                .v
                .iter()
                .map(|p| {
                    let q = turn(p);
                    [q[0] + c[4], q[1] + c[5]]
                })
                .collect(),
            i: self.i.iter().map(turn).collect(),
            o: self.o.iter().map(turn).collect(),
        }
    }

    /// The other way round, a closed one from the same vertex.
    #[must_use]
    pub fn reversed(mut self) -> Bez {
        self.v.reverse();
        self.i.reverse();
        self.o.reverse();
        std::mem::swap(&mut self.i, &mut self.o);
        if self.closed && !self.v.is_empty() {
            self.v.rotate_right(1);
            self.i.rotate_right(1);
            self.o.rotate_right(1);
        }
        self
    }

    /// Its curves, the closing one too.
    pub fn curves(&self) -> Vec<CubicBez> {
        let n = self.v.len();
        let last = if self.closed { n } else { n.saturating_sub(1) };
        (0..last)
            .map(|a| {
                let b = (a + 1) % n;
                let (va, vb) = (self.v[a], self.v[b]);
                CubicBez::new(
                    (va[0], va[1]),
                    (va[0] + self.o[a][0], va[1] + self.o[a][1]),
                    (vb[0] + self.i[b][0], vb[1] + self.i[b][1]),
                    (vb[0], vb[1]),
                )
            })
            .collect()
    }

    /// Curves that follow each other, not closed.
    pub fn from_curves(c: &[CubicBez]) -> Bez {
        let mut out = Bez::default();
        let to = |a: Point, b: Point| [b.x - a.x, b.y - a.y];
        for (k, c) in c.iter().enumerate() {
            if k == 0 {
                out.push([c.p0.x, c.p0.y], [0.0; 2], to(c.p0, c.p1));
            } else if let Some(o) = out.o.last_mut() {
                *o = to(c.p0, c.p1);
            }
            out.push([c.p3.x, c.p3.y], to(c.p3, c.p2), [0.0; 2]);
        }
        out
    }

    fn lerp(&self, b: &Bez, f: f64) -> Bez {
        if self.v.len() != b.v.len() {
            return if f < 1.0 { self.clone() } else { b.clone() };
        }
        let mix = |x: &[[f64; 2]], y: &[[f64; 2]]| {
            x.iter()
                .zip(y)
                .map(|(p, q)| [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f])
                .collect()
        };
        Bez {
            closed: self.closed,
            v: mix(&self.v, &b.v),
            i: mix(&self.i, &b.i),
            o: mix(&self.o, &b.o),
        }
    }

    /// Adds itself to `p`, straight pieces as lines.
    pub fn draw(&self, p: &mut BezPath) {
        let Some(v) = self.v.first() else {
            return;
        };
        p.move_to((v[0], v[1]));
        for c in self.curves() {
            if c.p1 == c.p0 && c.p2 == c.p3 {
                p.line_to(c.p3);
            } else {
                p.curve_to(c.p1, c.p2, c.p3);
            }
        }
        if self.closed {
            p.close_path();
        }
    }

    pub fn path(&self) -> BezPath {
        let mut p = BezPath::new();
        self.draw(&mut p);
        p
    }
}

/// A key of a path.
#[derive(Clone, Debug)]
pub(crate) struct PathKey {
    pub t: f64,
    pub s: Bez,
    /// The end (old exports).
    pub e: Option<Bez>,
    pub ease: Ease,
    pub hold: bool,
}

/// A shape path property.
#[derive(Clone, Debug)]
pub(crate) enum PathProp {
    Fixed(Bez),
    Keys(Vec<PathKey>),
    /// An expression that says which time's path to take.
    Told(Box<PathProp>, Expr),
}

/// A path's keys, its value at each time the time itself.
struct Times(Vec<f64>);

impl Motion for Times {
    fn value(&self, t: f64) -> Vec<f64> {
        vec![t]
    }
    fn keys(&self) -> Vec<f64> {
        self.0.clone()
    }
}

impl PathProp {
    pub fn parse(v: Option<&Value>) -> PathProp {
        let Some(v) = v else {
            return PathProp::Fixed(Bez::default());
        };
        let k = v.get("k");
        if let Some(Value::Array(keys)) = k
            && keys.first().is_some_and(|f| f.get("t").is_some())
        {
            let mut out: Vec<PathKey> = Vec::new();
            for key in keys {
                let Some(t) = key.get("t").and_then(Value::as_f64) else {
                    continue;
                };
                let s = match key.get("s").and_then(Bez::parse) {
                    Some(s) => s,
                    None => match out.last() {
                        Some(k) => k.e.clone().unwrap_or_else(|| k.s.clone()),
                        None => continue,
                    },
                };
                out.push(PathKey {
                    t,
                    s,
                    e: key.get("e").and_then(Bez::parse),
                    ease: eases(key).first().copied().unwrap_or([0.0, 0.0, 1.0, 1.0]),
                    hold: hold(key),
                });
            }
            if !out.is_empty() {
                return PathProp::Keys(out);
            }
        }
        PathProp::Fixed(k.and_then(Bez::parse).unwrap_or_default())
    }

    /// Closes every path (the oldest exports say so apart).
    pub fn close(&mut self) {
        match self {
            PathProp::Fixed(b) => b.closed = true,
            PathProp::Keys(k) => {
                for k in k {
                    k.s.closed = true;
                    if let Some(e) = &mut k.e {
                        e.closed = true;
                    }
                }
            }
            PathProp::Told(p, _) => p.close(),
        }
    }

    fn times(&self) -> Vec<f64> {
        match self {
            PathProp::Fixed(_) => Vec::new(),
            PathProp::Keys(k) => k.iter().map(|k| k.t).collect(),
            PathProp::Told(p, _) => p.times(),
        }
    }

    pub fn at(&self, t: f64) -> Bez {
        match self {
            PathProp::Fixed(b) => b.clone(),
            PathProp::Told(p, e) => {
                let to = e.at(&Times(p.times()), t).and_then(|v| v.first().copied());
                p.at(to.unwrap_or(t))
            }
            PathProp::Keys(keys) => match segment(keys, t, |k| k.t) {
                Segment::Before => keys[0].s.clone(),
                Segment::After => {
                    let l = &keys[keys.len() - 1];
                    l.e.clone().unwrap_or_else(|| l.s.clone())
                }
                Segment::Between(i, f) => {
                    let (a, b) = (&keys[i], &keys[i + 1]);
                    if a.hold {
                        return a.s.clone();
                    }
                    let end = a.e.as_ref().unwrap_or(&b.s);
                    let e = a.ease;
                    a.s.lerp(end, ease((e[0], e[1]), (e[2], e[3]), f))
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &str) -> Prop {
        Prop::parse(Some(&serde_json::from_str(s).unwrap()), &[0.0])
    }

    #[test]
    fn keys_interpolate() {
        let p = read(
            r#"{"a":1,"k":[{"t":0,"s":[0,0],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":10,"s":[10,20]}]}"#,
        );
        assert_eq!(p.at(5.0), vec![5.0, 10.0]);
        assert_eq!(p.at(-1.0), vec![0.0, 0.0]);
        assert_eq!(p.at(20.0), vec![10.0, 20.0]);
        // Ease in-out: slow at the ends.
        assert!(ease((0.42, 0.0), (0.58, 1.0), 0.1) < 0.05);
        assert!((ease((0.42, 0.0), (0.58, 1.0), 0.5) - 0.5).abs() < 1e-6);
    }

    /// Each number goes its own way.
    #[test]
    fn numbers_ease_apart() {
        let p = read(
            r#"{"a":1,"k":[{"t":0,"s":[0,0],"o":{"x":[0,1],"y":[0,0]},"i":{"x":[1,1],"y":[1,0]}},{"t":10,"s":[10,10]}]}"#,
        );
        let v = p.at(5.0);
        assert!((v[0] - 5.0).abs() < 1e-6 && v[1] < 2.0, "{v:?}");
    }

    /// Along a curve the way covered counts, not the curve's own measure.
    #[test]
    fn positions_go_at_an_even_pace() {
        let p = read(
            r#"{"a":1,"k":[{"t":0,"s":[0,0],"to":[0,0],"ti":[-90,0],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":10,"s":[100,0]}]}"#,
        );
        assert!((p.at(5.0)[0] - 50.0).abs() < 0.5, "{:?}", p.at(5.0));
    }

    #[test]
    fn paths_turn_round() {
        let mut b = Bez::lines(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]], true);
        b.o[0] = [0.5, 0.0];
        let r = b.clone().reversed();
        assert_eq!(r.v, vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.0]]);
        assert_eq!(r.i[0], [0.5, 0.0]);
        assert_eq!(r.reversed(), b);
        assert_eq!(Bez::from_curves(&b.curves()).v.len(), 4);
    }
}
