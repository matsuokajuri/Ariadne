//! NURBS nodes: X3D's surfaces (whole or trimmed) and curves, and those of VRML 97's
//! amendment, which keeps the control points in the node itself.

use super::geom::Look;
use super::scene::Scene;
use crate::Result;
use crate::builder::{Affine, Builder};
use crate::curved::geom::{Curve, P, Sheet, Surface};
use crate::curved::{add, full, patches, run, spline, untrimmed};
use crate::strokes::PLAIN;

/// Control points of a surface or curve at most.
const MOST: usize = 4_000_000;

fn three(v: &[f64]) -> Vec<P> {
    v.as_chunks::<3>().0.to_vec()
}

fn control(sc: &Scene, g: u32) -> Vec<P> {
    let node = sc.node(g, "controlPoint").or_else(|| sc.node(g, "coord"));
    three(&match node {
        Some(c) => sc.nums(c, "point"),
        None => sc.nums(g, "controlPoint"),
    })
}

/// The file's knots, or even ones that reach the ends.
fn knots(own: &[f64], n: usize, order: usize) -> Option<Vec<f64>> {
    if own.windows(2).all(|w| w[0] <= w[1])
        && own.first() < own.last()
        && let Some(k) = full(order - 1, own, n)
    {
        return Some(k);
    }
    let inner = n.checked_sub(order)?;
    let mut k = vec![0.0; order];
    k.extend((1..=inner).map(|i| i as f64));
    k.extend(vec![(inner + 1) as f64; order]);
    Some(k)
}

fn weights(sc: &Scene, g: u32, n: usize) -> Option<Vec<f64>> {
    let w = sc.nums(g, "weight");
    (w.len() == n && w.iter().all(|w| *w > 0.0)).then_some(w)
}

fn curve(sc: &Scene, g: u32, at: &[P], w: Option<&[f64]>) -> Option<Curve> {
    let order = sc.num(g, "order", 3.0) as usize;
    if !(2..=32).contains(&order) || at.len() > MOST {
        return None;
    }
    let k = knots(&sc.nums(g, "knot"), at.len(), order)?;
    spline(order - 1, &k, at, w)
}

fn whole(c: &Curve) -> Option<Vec<P>> {
    let (from, to) = c.range()?;
    Some(run(c, from, to, 1))
}

/// The lines of a contour, in the parameters of the surface.
fn contour(sc: &Scene, n: u32) -> Option<Vec<[f64; 2]>> {
    let mut out: Vec<[f64; 2]> = Vec::new();
    for k in sc.nodes(n, "children") {
        let own = match sc.nums(k, "controlPoint") {
            v if v.is_empty() => sc.nums(k, "point"),
            v => v,
        };
        let own = own.as_chunks::<2>().0;
        if sc.kind(k) != "NurbsCurve2D" {
            out.extend(own);
            continue;
        }
        let at: Vec<P> = own.iter().map(|p| [p[0], p[1], 0.0]).collect();
        let w = weights(sc, k, at.len());
        let line = whole(&curve(sc, k, &at, w.as_deref())?)?;
        out.extend(line.iter().map(|p| [p[0], p[1]]));
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    (out.len() > 2).then_some(out)
}

/// Adds the node; `None` when it makes no sense or is of another kind.
pub(super) fn add_to(
    sc: &Scene,
    b: &mut Builder,
    g: u32,
    xf: &Affine,
    look: &Look,
) -> Option<Result<()>> {
    let kind = sc.kind(g);
    let at = control(sc, g);
    let w = weights(sc, g, at.len());
    if kind == "NurbsCurve" {
        let line = whole(&curve(sc, g, &at, w.as_deref())?)?;
        let line = line.iter().map(|p| b.near.place(xf.exact(*p))).collect();
        b.strokes.line(line, Vec::new(), look.line.unwrap_or(PLAIN));
        return Some(Ok(()));
    }
    if !matches!(
        kind,
        "NurbsPatchSurface" | "NurbsTrimmedSurface" | "NurbsSurface"
    ) {
        return None;
    }
    let of = |name: &str, none: f64| -> Option<usize> {
        usize::try_from(sc.num(g, name, none) as i64).ok()
    };
    let n = [of("uDimension", 0.0)?, of("vDimension", 0.0)?];
    let order = [of("uOrder", 3.0)?, of("vOrder", 3.0)?];
    if order.iter().any(|o| !(2..=32).contains(o))
        || n[0].checked_mul(n[1])? != at.len()
        || at.is_empty()
        || at.len() > MOST
    {
        return None;
    }
    let k = [
        knots(&sc.nums(g, "uKnot"), n[0], order[0])?,
        knots(&sc.nums(g, "vKnot"), n[1], order[1])?,
    ];
    // Rows along u in the file; here v runs first.
    let turned = |i: usize| i % n[1] * n[0] + i / n[1];
    let all: Vec<P> = (0..at.len()).map(|i| at[turned(i)]).collect();
    let w: Option<Vec<f64>> = w.map(|w| (0..at.len()).map(|i| w[turned(i)]).collect());
    let sheet = Sheet::new([order[0] - 1, order[1] - 1], k, n, &all, w.as_deref())?;
    let mut face = untrimmed(Surface::Sheet(sheet), [None, None], false);
    let mut loops = Vec::new();
    for c in sc.nodes(g, "trimmingContour") {
        let line = contour(sc, c)?;
        let mut ring = Vec::new();
        for (i, p) in line.iter().enumerate() {
            let q = line[(i + 1) % line.len()];
            // Straight there is not straight in space.
            ring.extend((0..8).map(|k| {
                let k = f64::from(k) / 8.0;
                let on = |a: usize| p[a] + (q[a] - p[a]) * k;
                face.surface.at(on(0), on(1))
            }));
        }
        loops.push(ring);
    }
    if !loops.is_empty() {
        face.loops = loops;
    }
    let p = patches(&[face]).pop()??;
    b.material(look.material);
    Some(add(b, &p, xf))
}
