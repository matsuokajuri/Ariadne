//! The exact shapes of a 3DM archive: curves (`ON_NurbsCurve`, `ON_LineCurve`, `ON_ArcCurve`,
//! `ON_PolylineCurve`, `ON_PolyCurve`), surfaces (`ON_NurbsSurface`, `ON_PlaneSurface`,
//! `ON_RevSurface`, `ON_SumSurface`), B-reps with their edges (also as Rhino 1 and 2 kept
//! them), extrusions, points and point clouds. The field order is that of openNURBS's public sources.

use std::sync::Arc;

use super::archive::{Cur, Uuid, read_object};
use crate::curved::geom::{
    Curve, Frame, P, Place, Sheet, Surface, add, cross, dist, dot, mul, sub, unit,
};
use crate::curved::mesh::Face;
use crate::curved::{full, pieces, run, spline, untrimmed};
use crate::{Error, Result, bad};

const NURBS_CURVE: Uuid = Uuid::parse("4ED7D4DD-E947-11d3-BFE5-0010830122F0");
const LINE_CURVE: Uuid = Uuid::parse("4ED7D4DB-E947-11d3-BFE5-0010830122F0");
const POLYLINE_CURVE: Uuid = Uuid::parse("4ED7D4E6-E947-11d3-BFE5-0010830122F0");
const POLY_CURVE: Uuid = Uuid::parse("4ED7D4E0-E947-11d3-BFE5-0010830122F0");
const CURVE_ON_SURFACE: Uuid = Uuid::parse("4ED7D4D8-E947-11d3-BFE5-0010830122F0");
const ARC_CURVES: [Uuid; 2] = [
    Uuid::parse("CF33BE2A-09B4-11d4-BFFB-0010830122F0"),
    // Once a class for whole circles.
    Uuid::parse("CF33BE29-09B4-11d4-BFFB-0010830122F0"),
];
const NURBS_SURFACE: Uuid = Uuid::parse("4ED7D4DE-E947-11d3-BFE5-0010830122F0");
const PLANE_SURFACE: Uuid = Uuid::parse("4ED7D4DF-E947-11d3-BFE5-0010830122F0");
const REV_SURFACE: Uuid = Uuid::parse("A16220D3-163B-11d4-8000-0010830122F0");
const SUM_SURFACE: Uuid = Uuid::parse("C4CD5359-446D-4690-9FF5-29059732472B");
const POINT_CLOUD: Uuid = Uuid::parse("2488F347-F8FA-11d3-BFEC-0010830122F0");

pub(crate) const TEXT_DOT: Uuid = Uuid::parse("74198302-CDF4-4F95-9609-6D684F22AB37");
/// Rhino 2's arrow.
pub(crate) const ARROW: Uuid = Uuid::parse("8BD94E1A-59E1-11d4-8018-0010830122F0");

/// Curves inside curves followed this far.
const DEEP: u32 = 8;

/// A curve with the parameters its own ones stand for: in runs, each linear.
pub(crate) struct Path {
    curve: Curve,
    /// The file's parameter and the curve's.
    marks: Vec<(f64, f64)>,
}

impl Path {
    fn new(curve: Curve, file: [f64; 2], own: [f64; 2]) -> Path {
        Path {
            curve,
            marks: vec![(file[0], own[0]), (file[1], own[1])],
        }
    }

    /// The curve's own range.
    fn ends(&self) -> (f64, f64) {
        (self.marks[0].1, self.marks[self.marks.len() - 1].1)
    }

    /// The range the file gives it.
    fn file(&self) -> [f64; 2] {
        [self.marks[0].0, self.marks[self.marks.len() - 1].0]
    }

    /// The curve's parameter for one of the file's.
    fn own(&self, t: f64) -> f64 {
        let n = self.marks.len();
        let i = self.marks[1..n - 1].partition_point(|m| m.0 <= t);
        let (a, b) = (self.marks[i], self.marks[i + 1]);
        let k = (t - a.0) / (b.0 - a.0);
        match k.is_finite() {
            true => a.1 + (b.1 - a.1) * k.clamp(0.0, 1.0),
            false => a.1,
        }
    }

    /// The points of all of it.
    pub fn points(&self) -> Vec<P> {
        let (a, b) = self.ends();
        run(&self.curve, a, b, 1)
    }
}

fn wrong<T>(what: &str) -> Result<T> {
    bad(format!("Rhino {what}"))
}

/// A plane: the origin, three axes, and its equation again.
fn frame(c: &mut Cur) -> Result<Frame> {
    let v = c.f64s::<16>()?;
    let at = |i: usize| [v[i], v[i + 1], v[i + 2]];
    let (x, y) = (unit(at(3)), unit(at(6)));
    let (Some(x), Some(y)) = (x, y) else {
        return wrong("plane without axes");
    };
    Frame::new(at(0), cross(x, y), Some(x)).map_or_else(|| wrong("flat plane"), Ok)
}

fn point(c: &mut Cur) -> Result<P> {
    c.f64s::<3>()
}

fn numbers(c: &mut Cur) -> Result<Vec<f64>> {
    let n = c.count(8)?;
    (0..n).map(|_| c.f64()).collect()
}

/// A curve object.
fn curve_object(c: &mut Cur, depth: u32) -> Result<Path> {
    match read_object(c)? {
        Some(mut o) => match curve(o.class, &mut o.data, depth)? {
            Some(p) => Ok(p),
            None => wrong(&format!("curve of another kind ({:?})", o.class)),
        },
        None => wrong("curve that is none"),
    }
}

/// A curve; `None` for a class that is none.
pub(crate) fn curve(class: Uuid, c: &mut Cur, depth: u32) -> Result<Option<Path>> {
    if depth > DEEP {
        return wrong("curves too deep");
    }
    if ARC_CURVES.contains(&class) {
        c.version()?;
        let f = frame(c)?;
        let r = c.f64()?;
        c.skip(72)?;
        let angles = c.f64s::<2>()?;
        let domain = c.f64s::<2>()?;
        return Ok(Some(Path::new(
            Curve::Round { f, a: r, b: r },
            domain,
            angles,
        )));
    }
    Ok(Some(match class {
        NURBS_CURVE => {
            c.version()?;
            let head: [i32; 6] = ints(c)?;
            c.skip(48)?;
            let knots = numbers(c)?;
            let n = c.count(8)?;
            let Points { at, weights } = points(c, head[0], head[1] != 0, n)?;
            let degree = usize::try_from(head[2]).unwrap_or(0).saturating_sub(1);
            let Some(curve) = spline(degree, &knots, &at, weights.as_deref()) else {
                return wrong("curve with wrong knots");
            };
            let Some((a, b)) = curve.range() else {
                return wrong("curve without ends");
            };
            Path::new(curve, [a, b], [a, b])
        }
        LINE_CURVE => {
            c.version()?;
            let (a, b) = (point(c)?, point(c)?);
            let domain = c.f64s::<2>()?;
            Path::new(Curve::Line { o: a, d: sub(b, a) }, domain, [0.0, 1.0])
        }
        POLYLINE_CURVE => {
            c.version()?;
            let n = c.count(24)?;
            let at: Vec<P> = (0..n).map(|_| point(c)).collect::<Result<_>>()?;
            let t = numbers(c)?;
            if n < 2 || t.len() != n {
                return wrong("polyline without parameters");
            }
            Path {
                curve: Curve::Poly(at),
                marks: t
                    .into_iter()
                    .enumerate()
                    .map(|(i, t)| (t, i as f64))
                    .collect(),
            }
        }
        POLY_CURVE => {
            c.version()?;
            let n = usize::try_from(c.i32()?).unwrap_or(0);
            c.skip(8 + 48)?;
            let t = numbers(c)?;
            if n == 0 || t.len() != n + 1 {
                return wrong("polycurve without parameters");
            }
            let mut list = Vec::with_capacity(n);
            for _ in 0..n {
                let p = curve_object(c, depth + 1)?;
                let (a, b) = p.ends();
                list.push((p.curve, a, b));
            }
            Path {
                curve: Curve::Chain(list),
                marks: t
                    .into_iter()
                    .enumerate()
                    .map(|(i, t)| (t, i as f64))
                    .collect(),
            }
        }
        CURVE_ON_SURFACE => {
            curve_object(c, depth + 1)?;
            if c.i32()? == 0 {
                return wrong("curve known only by its surface");
            }
            curve_object(c, depth + 1)?
        }
        _ => return Ok(None),
    }))
}

fn ints<const N: usize>(c: &mut Cur) -> Result<[i32; N]> {
    let mut out = [0; N];
    for v in &mut out {
        *v = c.i32()?;
    }
    Ok(out)
}

struct Points {
    at: Vec<P>,
    weights: Option<Vec<f64>>,
}

/// Control points: as many numbers as dimensions, and a weight they are multiplied with.
fn points(c: &mut Cur, dim: i32, rational: bool, n: usize) -> Result<Points> {
    let dim = match dim {
        1..=3 => dim as usize,
        _ => return wrong("curve in more than three dimensions"),
    };
    if n.saturating_mul((dim + usize::from(rational)) * 8) > c.remaining() {
        return wrong("control points that end early");
    }
    let mut at = Vec::with_capacity(n);
    let mut weights = rational.then(|| Vec::with_capacity(n));
    for _ in 0..n {
        let mut p = [0.0; 3];
        for v in &mut p[..dim] {
            *v = c.f64()?;
        }
        if let Some(w) = &mut weights {
            let k = c.f64()?;
            p = p.map(|v| v / k);
            w.push(k);
        }
        at.push(p);
    }
    Ok(Points { at, weights })
}

/// A surface as its B-rep's faces use it.
struct Skin {
    surface: Arc<Surface>,
    /// Its normal is the other way than the file's.
    flip: bool,
    /// The whole of it as a face.
    whole: Box<dyn Fn() -> Option<Face>>,
}

fn surface_object(c: &mut Cur) -> Result<Skin> {
    match read_object(c)? {
        Some(mut o) => match surface(o.class, &mut o.data)? {
            Some(s) => Ok(s),
            None => wrong(&format!("surface of another kind ({:?})", o.class)),
        },
        None => wrong("surface that is none"),
    }
}

/// The whole of a surface; `None` for a class that is none.
pub(crate) fn surface_face(class: Uuid, c: &mut Cur) -> Result<Option<Face>> {
    match surface(class, c)? {
        Some(s) => match (s.whole)() {
            Some(f) => Ok(Some(f)),
            None => wrong("surface without extent"),
        },
        None => Ok(None),
    }
}

fn surface(class: Uuid, c: &mut Cur) -> Result<Option<Skin>> {
    match class {
        NURBS_SURFACE => {
            c.version()?;
            let head: [i32; 8] = ints(c)?;
            c.skip(48)?;
            let knots = [numbers(c)?, numbers(c)?];
            let n = c.count(8)?;
            let Points { at, weights } = points(c, head[0], head[1] != 0, n)?;
            let size = |i: usize| usize::try_from(head[i]).unwrap_or(0);
            let degree = [size(2).saturating_sub(1), size(3).saturating_sub(1)];
            let count = [size(4), size(5)];
            let made = (|| {
                let k = [
                    full(degree[0], &knots[0], count[0])?,
                    full(degree[1], &knots[1], count[1])?,
                ];
                Sheet::new(degree, k, count, &at, weights.as_deref())
            })();
            let Some(sheet) = made else {
                return wrong("surface with wrong knots");
            };
            Ok(Some(natural(Surface::Sheet(sheet), false)))
        }
        PLANE_SURFACE => {
            let (_, minor) = c.version()?;
            let f = frame(c)?;
            let domain = [c.f64s::<2>()?, c.f64s::<2>()?];
            let extents = match minor {
                0 => domain,
                _ => [c.f64s::<2>()?, c.f64s::<2>()?],
            };
            let sides = extents.map(|e| Some((e[0].min(e[1]), e[0].max(e[1]))));
            Ok(Some(Skin {
                surface: Arc::new(Surface::Plane(f)),
                flip: false,
                whole: Box::new(move || Some(untrimmed(Surface::Plane(f), sides, false))),
            }))
        }
        REV_SURFACE => {
            let (major, _) = c.version()?;
            let (from, to) = (point(c)?, point(c)?);
            let angles = c.f64s::<2>()?;
            if major > 1 {
                c.skip(16)?;
            }
            c.skip(48)?;
            let transposed = c.i32()? != 0;
            if c.u8()? == 0 {
                return wrong("turned surface without a curve");
            }
            let p = curve_object(c, 0)?;
            let (a, b) = p.ends();
            let axis = sub(to, from);
            let Some((s, back)) = Surface::spin(whole_curve(&p), from, axis) else {
                return wrong("turned surface without an axis");
            };
            let curve = p.curve;
            Ok(Some(Skin {
                surface: Arc::new(s),
                flip: back != transposed,
                whole: Box::new(move || turned(&curve, (a, b), from, axis, angles, transposed)),
            }))
        }
        SUM_SURFACE => {
            c.version()?;
            let o = point(c)?;
            c.skip(48)?;
            let (a, b) = (curve_object(c, 0)?, curve_object(c, 0)?);
            let s = Surface::Sum(bounded(&a), bounded(&b), o);
            Ok(Some(natural(s, false)))
        }
        _ => Ok(None),
    }
}

/// A surface that is a face as it is.
fn natural(s: Surface, flip: bool) -> Skin {
    let surface = Arc::new(s);
    let own = surface.clone();
    Skin {
        surface,
        flip,
        whole: Box::new(move || {
            Some(Face {
                surface: own.clone(),
                loops: Vec::new(),
                flip,
            })
        }),
    }
}

/// The curve with nothing beyond its ends: a line as two points, a piece of a circle as
/// the only one of a chain.
fn bounded(p: &Path) -> Curve {
    let (a, b) = p.ends();
    match &p.curve {
        Curve::Line { .. } => Curve::Poly(vec![p.curve.at(a), p.curve.at(b)]),
        _ => whole_curve(p),
    }
}

fn whole_curve(p: &Path) -> Curve {
    let (a, b) = p.ends();
    match &p.curve {
        Curve::Round { .. } if ((b - a).abs() - std::f64::consts::TAU).abs() > 1e-9 => {
            Curve::Chain(vec![(p.curve.clone(), a, b)])
        }
        c => c.clone(),
    }
}

/// The whole of a curve turned about an axis, by one angle to another.
fn turned(
    c: &Curve,
    ends: (f64, f64),
    from: P,
    axis: P,
    angles: [f64; 2],
    back: bool,
) -> Option<Face> {
    let (s, flip) = Surface::spin(
        whole_curve(&Path::new(c.clone(), [0.0, 1.0], [ends.0, ends.1])),
        from,
        axis,
    )?;
    let round = angles[1] - angles[0];
    let full = (round.abs() - std::f64::consts::TAU).abs() < 1e-7;
    let f = Frame::new(from, axis, None)?;
    let turn = |p: P, by: f64| {
        let q = f.local(p);
        let (s, k) = by.sin_cos();
        f.at(q[0] * k - q[1] * s, q[0] * s + q[1] * k, q[2])
    };
    let side = run(c, ends.0, ends.1, 1);
    let size = crate::curved::extent(&side);
    let ring = |p: P| -> Vec<P> {
        let q = f.local(p);
        if q[0].hypot(q[1]) < size * 1e-9 {
            return vec![p];
        }
        let n = (round.abs() / 0.13).ceil().clamp(1.0, 64.0) as i32;
        let at = |i: i32| turn(p, angles[0] + round * f64::from(i) / f64::from(n));
        (0..=n).map(at).collect()
    };
    let (low, mut high) = (ring(side[0]), ring(side[side.len() - 1]));
    high.reverse();
    let mut loops = Vec::new();
    let closed = dist(side[0], side[side.len() - 1]) < size * 1e-9;
    if full && !(s.range(1).is_some() && (closed || low.len() + high.len() == 2)) {
        for mut l in [low, high] {
            l.pop();
            if l.len() > 2 {
                loops.push(l);
            }
        }
    } else if !full {
        let last = |a: f64| side.iter().map(move |p| turn(*p, a));
        let mut all = low;
        all.extend(last(angles[1]));
        all.extend(high);
        all.extend(last(angles[0]).rev());
        all.dedup_by(|a, b| dist(*a, *b) < size * 1e-9);
        all.pop();
        loops.push(all);
    }
    // The other way round, seen from the other side.
    if back {
        loops.iter_mut().for_each(|l| l.reverse());
    }
    Some(Face {
        surface: Arc::new(s),
        loops,
        flip: flip != back,
    })
}

/// How an archive writes edges and trims.
#[derive(Clone, Copy)]
pub(crate) struct Age {
    /// Edges have a range of parameters of their own.
    pub ranges: bool,
}

struct Edge {
    curve: i32,
    reversed: bool,
    part: [f64; 2],
    ends: [i32; 2],
}

struct Trim {
    edge: i32,
    reversed: bool,
}

struct Loop {
    trims: Vec<i32>,
    /// 1 round the face, 2 round a hole, others see [`SLIT`].
    kind: i32,
}

/// From here on loops that enclose nothing: slits, curves and points on the surface.
const SLIT: i32 = 3;

struct Side {
    loops: Vec<i32>,
    surface: i32,
    back: bool,
}

/// A list in a chunk of its own, each entry read by `one`. `Err` when the chunk is longer
/// or shorter than its entries.
fn list<T>(c: &mut Cur, mut one: impl FnMut(&mut Cur) -> Result<T>) -> Result<Vec<T>> {
    let mut b = c.chunk()?.body;
    b.version()?;
    let n = b.count(4)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(one(&mut b)?);
    }
    Ok(out)
}

/// Curves or surfaces, some of which may be missing.
fn objects<T>(c: &mut Cur, mut one: impl FnMut(&mut Cur) -> Result<T>) -> Result<Vec<Option<T>>> {
    let mut b = c.chunk()?.body;
    b.version()?;
    let n = b.count(4)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        if b.i32()? != 1 {
            out.push(None);
            continue;
        }
        // Read where the object is, whatever becomes of it.
        let mut at = b;
        b.skip_chunk()?;
        out.push(one(&mut at).ok());
    }
    Ok(out)
}

fn indices(c: &mut Cur) -> Result<Vec<i32>> {
    let n = c.count(4)?;
    (0..n).map(|_| c.i32()).collect()
}

fn pick<T>(list: &[T], i: i32) -> Option<&T> {
    usize::try_from(i).ok().and_then(|i| list.get(i))
}

/// The lists a B-rep is made of.
struct Parts {
    curves: Vec<Option<Path>>,
    skins: Vec<Option<Skin>>,
    points: Vec<P>,
    edges: Vec<Edge>,
    trims: Vec<Trim>,
    loops: Vec<Loop>,
    faces: Vec<Side>,
}

fn vertex(c: &mut Cur) -> Result<P> {
    c.i32()?;
    let p = point(c)?;
    indices(c)?;
    c.f64()?;
    Ok(p)
}

fn edge(c: &mut Cur, age: Age) -> Result<Edge> {
    let [_, curve, reversed] = ints(c)?;
    let part = c.f64s()?;
    let ends = ints(c)?;
    indices(c)?;
    c.skip(if age.ranges { 24 } else { 8 })?;
    Ok(Edge {
        curve,
        reversed: reversed != 0,
        part,
        ends,
    })
}

fn trim(c: &mut Cur) -> Result<Trim> {
    c.skip(8 + 16)?;
    let [edge, _, _, reversed] = ints(c)?;
    c.skip(12 + 16 + 48 + 16)?;
    Ok(Trim {
        edge,
        reversed: reversed != 0,
    })
}

fn ring(c: &mut Cur) -> Result<Loop> {
    c.i32()?;
    let trims = indices(c)?;
    let [kind, _] = ints(c)?;
    Ok(Loop { trims, kind })
}

fn side(c: &mut Cur) -> Result<Side> {
    c.i32()?;
    let loops = indices(c)?;
    let [surface, back, _] = ints(c)?;
    Ok(Side {
        loops,
        surface,
        back: back != 0,
    })
}

/// The faces of a B-rep, `None` for those that cannot be made out.
pub(crate) fn brep(c: &mut Cur, age: Age) -> Result<Vec<Option<Face>>> {
    let parts = match c.version()? {
        (3, _) => {
            c.skip_chunk()?;
            Parts {
                curves: objects(c, |c| curve_object(c, 0))?,
                skins: objects(c, surface_object)?,
                points: list(c, vertex)?,
                edges: list(c, |c| edge(c, age))?,
                trims: list(c, trim)?,
                loops: list(c, ring)?,
                faces: list(c, side)?,
            }
        }
        (2, _) => trimmed_surfaces(c)?,
        // The first way: the same lists without chunks round them.
        (1, _) => {
            bare(c, |c| c.skip_chunk())?;
            Parts {
                curves: bare(c, |c| Ok(curve_object(c, 0).ok()))?,
                skins: bare(c, |c| Ok(surface_object(c).ok()))?,
                points: bare(c, vertex)?,
                edges: bare(c, |c| edge(c, age))?,
                trims: bare(c, trim)?,
                loops: bare(c, ring)?,
                faces: bare(c, side)?,
            }
        }
        (major, _) => {
            return Err(Error::Unsupported(format!("B-rep version {major}")));
        }
    };
    Ok(faces(parts))
}

/// A list with nothing round it but its length.
fn bare<T>(c: &mut Cur, mut one: impl FnMut(&mut Cur) -> Result<T>) -> Result<Vec<T>> {
    let n = c.count(4)?;
    (0..n).map(|_| one(c)).collect()
}

/// B-reps as Rhino 2 kept them: trimmed surfaces with the edges they share.
fn trimmed_surfaces(c: &mut Cur) -> Result<Parts> {
    let counts: [i32; 4] = ints(c)?;
    let least = c.remaining() / 8;
    let [sides, edges, rings, cuts] = counts.map(|n| usize::try_from(n).unwrap_or(0));
    if [sides, edges, rings, cuts].iter().any(|n| *n > least) {
        return wrong("more parts than the file holds");
    }
    c.skip(4 + 48)?;
    for _ in 0..cuts {
        curve(POLY_CURVE, c, 0)?;
    }
    let curves: Vec<Option<Path>> = (0..edges)
        .map(|_| curve(POLY_CURVE, c, 0))
        .collect::<Result<_>>()?;
    let skins: Vec<Option<Skin>> = (0..sides)
        .map(|_| surface(NURBS_SURFACE, c))
        .collect::<Result<_>>()?;
    let (mut faces, mut loops, mut trims) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..sides {
        let [_, _, back, _] = ints(c)?;
        c.skip(48)?;
        let mut own = Vec::new();
        for _ in 0..c.i32()?.max(0) {
            let [_, kind] = ints(c)?;
            c.skip(32)?;
            let mut list = Vec::new();
            for _ in 0..c.i32()?.max(0) {
                c.skip(8 + 1)?;
                let [edge, reversed, _, _] = ints(c)?;
                c.skip(16)?;
                list.push(trims.len() as i32);
                trims.push(Trim {
                    edge,
                    reversed: reversed != 0,
                });
            }
            own.push(loops.len() as i32);
            // Slits cut nothing out.
            let kind = if kind < 0 { SLIT } else { kind + 1 };
            loops.push(Loop { trims: list, kind });
        }
        faces.push(Side {
            loops: own,
            surface: n as i32,
            back: back != 0,
        });
    }
    let whole = |(i, p): (usize, &Option<Path>)| Edge {
        curve: i as i32,
        reversed: false,
        part: p.as_ref().map_or([0.0; 2], Path::file),
        ends: [-1; 2],
    };
    Ok(Parts {
        edges: curves.iter().enumerate().map(whole).collect(),
        curves,
        skins,
        points: Vec::new(),
        trims,
        loops,
        faces,
    })
}

fn faces(parts: Parts) -> Vec<Option<Face>> {
    let Parts {
        curves,
        skins,
        points,
        edges,
        trims,
        loops,
        faces,
    } = parts;
    // Edges round a bent face need points enough to follow it.
    let mut bent = vec![false; edges.len()];
    for f in &faces {
        let flat = pick(&skins, f.surface)
            .and_then(Option::as_ref)
            .is_none_or(|s| {
                matches!(
                    *s.surface,
                    Surface::Plane(_) | Surface::Cylinder(..) | Surface::Cone(..)
                )
            });
        if flat {
            continue;
        }
        for t in f
            .loops
            .iter()
            .filter_map(|l| pick(&loops, *l))
            .flat_map(|l| &l.trims)
        {
            let edge = pick(&trims, *t).and_then(|t| usize::try_from(t.edge).ok());
            if let Some(b) = edge.and_then(|e| bent.get_mut(e)) {
                *b = true;
            }
        }
    }
    let lines: Vec<Option<Vec<P>>> = edges
        .iter()
        .zip(&bent)
        .map(|(e, bent)| {
            let p = pick(&curves, e.curve)?.as_ref()?;
            let least = if *bent { 12 } else { 1 };
            let mut l = run(&p.curve, p.own(e.part[0]), p.own(e.part[1]), least);
            if e.reversed {
                l.reverse();
            }
            // Edges that meet have the very same point there.
            let n = l.len();
            let size = crate::curved::extent(&l);
            for (i, v) in [(0, e.ends[0]), (n - 1, e.ends[1])] {
                if let Some(v) = pick(&points, v)
                    && dist(*v, l[i]) < size * 0.01
                {
                    l[i] = *v;
                }
            }
            Some(l)
        })
        .collect();
    faces
        .iter()
        .map(|f| {
            let skin = pick(&skins, f.surface)?.as_ref()?;
            let mut rings = Vec::new();
            for l in f.loops.iter().filter_map(|l| pick(&loops, *l)) {
                // Slits, curves and points that lie on the surface cut nothing out.
                if l.kind >= SLIT {
                    continue;
                }
                let mut ring: Vec<P> = Vec::new();
                for t in &l.trims {
                    let t = pick(&trims, *t)?;
                    // No edge where the surface shrinks to a point.
                    if t.edge < 0 {
                        continue;
                    }
                    let mut line = pick(&lines, t.edge)?.clone()?;
                    if t.reversed {
                        line.reverse();
                    }
                    line.pop();
                    ring.extend(line);
                }
                ring.dedup();
                if f.back {
                    ring.reverse();
                }
                if ring.len() > 1 {
                    rings.push(ring);
                }
            }
            if rings.is_empty() && !f.loops.is_empty() {
                let mut whole = (skin.whole)()?;
                if f.back {
                    whole.flip = !whole.flip;
                    whole.loops.iter_mut().for_each(|l| l.reverse());
                }
                return Some(whole);
            }
            Some(Face {
                surface: skin.surface.clone(),
                loops: rings,
                flip: skin.flip != f.back,
            })
        })
        .collect()
}

/// The faces of an extrusion: a profile drawn along a line, with lids.
pub(crate) fn extrusion(c: &mut Cur) -> Result<Vec<Option<Face>>> {
    let (mut b, major, minor) = c.versioned_chunk()?;
    if major != 1 {
        return Err(Error::Unsupported(format!("extrusion version {major}")));
    }
    let profile = curve_object(&mut b, 0)?;
    let (from, to) = (point(&mut b)?, point(&mut b)?);
    let part = b.f64s::<2>()?;
    let up = point(&mut b)?;
    let mitred = [b.bool()?, b.bool()?];
    let normals = [point(&mut b)?, point(&mut b)?];
    b.skip(16 + 1)?;
    let outlines = if minor >= 1 { b.i32()? } else { 1 };
    let lids = match minor {
        0 | 1 => [false; 2],
        _ => [b.bool()?, b.bool()?],
    };
    let along = sub(to, from);
    let (Some(z), Some(y)) = (unit(along), unit(up)) else {
        return wrong("extrusion without a direction");
    };
    let x = cross(y, z);
    let ends = part.map(|t| add(from, mul(along, t)));
    // How far beyond or before its end a line of the extrusion stops where the end is cut
    // at a slant.
    let slant = |end: usize, p: P| {
        let n = normals[end];
        let on = [dot(sub(p, ends[0]), x), dot(sub(p, ends[0]), y)];
        match mitred[end] && n[2].abs() > 1e-9 {
            true => -(n[0] * on[0] + n[1] * on[1]) / n[2],
            false => 0.0,
        }
    };
    let long = dist(ends[0], ends[1]);
    let place = Place {
        m: [x, y, z],
        t: ends[0],
    };
    let Some(curve) = profile.curve.moved(&place) else {
        return wrong("extrusion without a profile");
    };
    let (a, b) = profile.ends();
    let outlines: Vec<(f64, f64)> = match (&curve, outlines) {
        (Curve::Chain(l), 2..) if l.len() == outlines as usize => {
            (0..l.len()).map(|i| (i as f64, i as f64 + 1.0)).collect()
        }
        _ => vec![(a, b)],
    };
    let mut faces = Vec::new();
    let mut rims: [Vec<Vec<P>>; 2] = Default::default();
    let mut outward = true;
    for (nth, (a, b)) in outlines.into_iter().enumerate() {
        let mut list = Vec::new();
        pieces(&curve, a, b, &mut list);
        let runs: Vec<Vec<P>> = list.iter().map(|(c, a, b)| run(c, *a, *b, 1)).collect();
        let (Some(first), Some(last)) = (runs.first(), runs.last()) else {
            continue;
        };
        let size = crate::curved::extent(runs.iter().flatten());
        let closed = dist(first[0], last[last.len() - 1]) < size * 1e-6;
        let ring: Vec<P> = runs
            .iter()
            .flat_map(|r| &r[..r.len() - 1])
            .copied()
            .collect();
        if closed && nth == 0 {
            // Seen from the end it runs to, counter-clockwise.
            let flat = |p: &P| [dot(sub(*p, ends[0]), x), dot(sub(*p, ends[0]), y)];
            let area: f64 = (0..ring.len())
                .map(|i| (flat(&ring[i]), flat(&ring[(i + 1) % ring.len()])))
                .map(|(p, q)| p[0] * q[1] - p[1] * q[0])
                .sum();
            outward = area >= 0.0;
        }
        let low = |p: &P| add(*p, mul(z, slant(0, *p)));
        let high = |p: &P| add(*p, mul(z, long + slant(1, *p)));
        if closed {
            rims[0].push(ring.iter().map(low).collect());
            rims[1].push(ring.iter().map(high).collect());
        }
        for ((c, ..), r) in list.into_iter().zip(&runs) {
            let round = dist(r[0], r[r.len() - 1]) < size * 1e-9;
            let r = &r[..r.len() - usize::from(round)];
            let mut over: Vec<P> = r.iter().rev().map(high).collect();
            let mut loops = vec![r.iter().map(low).collect::<Vec<P>>()];
            if round {
                loops.push(over);
            } else {
                loops[0].append(&mut over);
            }
            if !outward {
                loops.iter_mut().for_each(|l| l.reverse());
            }
            faces.push(Surface::pull(c, z).map(|s| Face {
                surface: Arc::new(s),
                loops,
                flip: !outward,
            }));
        }
    }
    for (end, loops) in rims.into_iter().enumerate() {
        if !lids[end] || loops.is_empty() {
            continue;
        }
        let n = match mitred[end] {
            true => place.turn(normals[end]),
            false => z,
        };
        let out = if end == 0 { mul(n, -1.0) } else { n };
        let plane = Frame::new(low_or(&loops, ends[end]), out, None);
        faces.push(plane.map(|f| Face {
            surface: Arc::new(Surface::Plane(f)),
            loops,
            flip: false,
        }));
    }
    Ok(faces)
}

fn low_or(loops: &[Vec<P>], other: P) -> P {
    loops.iter().flatten().next().copied().unwrap_or(other)
}

/// Words at a point, and their font.
pub(crate) fn words(c: &mut Cur) -> Result<(P, String, String)> {
    c.version()?;
    let at = point(c)?;
    c.i32()?;
    Ok((at, c.string()?, c.string()?))
}

/// A single point, or a cloud of them with the colours it has.
pub(crate) fn dots(class: Uuid, c: &mut Cur) -> Result<(Vec<P>, Vec<[u8; 4]>)> {
    let (_, minor) = c.version()?;
    if class != POINT_CLOUD {
        return Ok((vec![point(c)?], Vec::new()));
    }
    let n = c.count(24)?;
    let at: Vec<P> = (0..n).map(|_| point(c)).collect::<Result<_>>()?;
    c.skip(128 + 48 + 4)?;
    let mut colours = Vec::new();
    if minor >= 1 {
        let n = c.count(24)?;
        c.skip(n * 24)?;
        let n = c.count(4)?;
        if n == at.len() {
            for _ in 0..n {
                let [r, g, b, _] = c.color()?;
                colours.push([r, g, b, 255]);
            }
        }
    }
    Ok((at, colours))
}
