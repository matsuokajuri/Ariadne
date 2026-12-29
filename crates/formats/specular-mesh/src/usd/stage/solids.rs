//! `NurbsPatch` with its trimming curves, and the outside of `TetMesh`.

use super::*;
use crate::curved::geom::{Curve, P, Sheet, Spline, Surface};
use crate::curved::{full, patches, run, untrimmed};

impl Stage<'_> {
    fn list(&self, nodes: &[Node], name: &str) -> Vec<f64> {
        let v = self.attr(nodes, name);
        let v = v.as_ref().and_then(V::nums);
        v.map_or(Vec::new(), |n| n.into_owned())
    }

    /// What a surface without texture coordinates looks like.
    fn plain(&mut self, nodes: &[Node], bound: Option<&str>, b: &mut Builder) -> Option<u32> {
        if let Some(m) = bound.and_then(|m| self.material(m, None, b)) {
            return Some(m);
        }
        let colour = self.primvar(nodes, "displayColor")?;
        let c = colour.value.nums()?;
        let c = c.get(..3)?;
        Some(b.add_material(Material {
            name: String::new(),
            base_color: [c[0] as f32, c[1] as f32, c[2] as f32, 1.0],
            ..Material::default()
        }))
    }

    /// `None` inside when it makes no sense.
    pub(super) fn patch(
        &mut self,
        nodes: &[Node],
        world: &M4,
        bound: Option<&str>,
        b: &mut Builder,
    ) -> Result<Option<()>> {
        let Some(face) = self.face(nodes) else {
            return Ok(None);
        };
        let Some(made) = patches(&[face]).pop().flatten() else {
            return Ok(None);
        };
        let look = self.plain(nodes, bound, b);
        b.material(look);
        crate::curved::add(b, &made, &affine(world))?;
        Ok(Some(()))
    }

    fn face(&self, nodes: &[Node]) -> Option<crate::curved::mesh::Face> {
        let size = |name: &str| -> Option<usize> {
            let v = self.attr(nodes, name)?.as_f64()?;
            (1.0..1e6).contains(&v).then_some(v as usize)
        };
        let n = [size("uVertexCount")?, size("vVertexCount")?];
        let order = [size("uOrder")?, size("vOrder")?];
        let at = self.list(nodes, "points");
        let at: Vec<P> = at.as_chunks::<3>().0.to_vec();
        if n[0].checked_mul(n[1])? != at.len() || order.iter().any(|o| !(2..=32).contains(o)) {
            return None;
        }
        // Rows along u in the file; the surface wants those along v first.
        let turned = |i: usize| i % n[1] * n[0] + i / n[1];
        let points: Vec<P> = (0..at.len()).map(|i| at[turned(i)]).collect();
        let w = self.list(nodes, "pointWeights");
        let w = (w.len() == at.len()).then(|| -> Vec<f64> {
            let own = |i: usize| w[turned(i)];
            (0..w.len()).map(own).collect()
        });
        let k = [
            full(order[0] - 1, &self.list(nodes, "uKnots"), n[0])?,
            full(order[1] - 1, &self.list(nodes, "vKnots"), n[1])?,
        ];
        let p = [order[0] - 1, order[1] - 1];
        let sheet = Surface::Sheet(Sheet::new(p, k, n, &points, w.as_deref())?);
        let side = |a: usize, name: &str| {
            let own = self.list(nodes, name);
            let r = sheet.range(a)?;
            let own = (own.len() == 2).then(|| (own[0].max(r.0), own[1].min(r.1)))?;
            (own.1 - own.0 > 1e-9 * (r.1 - r.0) && own != r).then_some(own)
        };
        let sides = [side(0, "uRange"), side(1, "vRange")];
        let left = self.attr(nodes, "orientation");
        let left = left.as_ref().and_then(V::as_str) == Some("leftHanded");
        let mut face = untrimmed(sheet, sides, left);
        let loops = self.trims(nodes, &face.surface)?;
        if !loops.is_empty() {
            face.loops = loops;
        }
        Some(face)
    }

    /// The curves that cut a patch, as points on it.
    fn trims(&self, nodes: &[Node], on: &Surface) -> Option<Vec<Vec<P>>> {
        let list = |n: &str| self.list(nodes, &format!("trimCurve:{n}"));
        let whole = |v: Vec<f64>| -> Vec<usize> { v.iter().map(|x| x.max(0.0) as usize).collect() };
        let (orders, counts) = (whole(list("orders")), whole(list("vertexCounts")));
        let (knots, points, ranges) = (list("knots"), list("points"), list("ranges"));
        let (mut curve, mut knot, mut point) = (0, 0, 0);
        let mut loops = Vec::new();
        for n in whole(list("counts")) {
            let mut ring: Vec<P> = Vec::new();
            for _ in 0..n {
                let (order, count) = (*orders.get(curve)?, *counts.get(curve)?);
                let p = points.get(point * 3..(point + count) * 3)?;
                // The third number is the weight, and the others are multiplied by it.
                let weight = |c: &[f64]| if c[2] > 0.0 { c[2] } else { 1.0 };
                let at: Vec<P> = p
                    .chunks_exact(3)
                    .map(|c| [c[0] / weight(c), c[1] / weight(c), 0.0])
                    .collect();
                let w: Vec<f64> = p.chunks_exact(3).map(weight).collect();
                let k = full(
                    order.checked_sub(1)?,
                    knots.get(knot..knot + count + order)?,
                    count,
                )?;
                let line = Curve::Spline(Spline::new(order - 1, k, &at, Some(&w))?);
                let r = line.range()?;
                let own = ranges.get(curve * 2..curve * 2 + 2);
                let own = own.map_or(r, |o| (o[0].max(r.0), o[1].min(r.1)));
                let line = run(&line, own.0, own.1, 16);
                ring.extend(line.iter().map(|q| on.at(q[0], q[1])));
                curve += 1;
                knot += count + order;
                point += count;
            }
            let near = on.size() * 1e-7;
            ring.dedup_by(|a, b| crate::curved::geom::dist(*a, *b) < near);
            if ring.len() > 1 && crate::curved::geom::dist(ring[0], ring[ring.len() - 1]) < near {
                ring.pop();
            }
            if ring.len() > 2 {
                loops.push(ring);
            }
        }
        Some(loops)
    }

    pub(super) fn tetrahedra(
        &mut self,
        nodes: &[Node],
        world: &M4,
        bound: Option<&str>,
        b: &mut Builder,
    ) -> Result<()> {
        let at: Vec<[f32; 3]> = self
            .list(nodes, "points")
            .chunks_exact(3)
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .collect();
        let whole = |v: Vec<f64>| -> Vec<u32> {
            let one = |x: &f64| if *x < 0.0 { u32::MAX } else { *x as u32 };
            v.iter().map(one).collect()
        };
        let mut faces = whole(self.list(nodes, "surfaceFaceVertexIndices"));
        if faces.is_empty() {
            // The outside: the triangles that only one tetrahedron has.
            let all = whole(self.list(nodes, "tetVertexIndices"));
            let mut seen: HashMap<[u32; 3], Option<[u32; 3]>> = HashMap::new();
            for t in all.chunks_exact(4) {
                for f in [[1, 2, 3], [0, 3, 2], [0, 1, 3], [0, 2, 1]] {
                    let f = f.map(|i: usize| t[i]);
                    let mut key = f;
                    key.sort_unstable();
                    let twice = |v: &mut Option<[u32; 3]>| *v = None;
                    seen.entry(key).and_modify(twice).or_insert(Some(f));
                }
            }
            let mut left: Vec<[u32; 3]> = seen.into_values().flatten().collect();
            left.sort_unstable();
            faces = left.into_iter().flatten().collect();
        }
        let counts = vec![3; faces.len() / 3];
        let left = self.attr(nodes, "orientation");
        let mut p = Poly::new(&at, &counts, &faces);
        p.material = self.plain(nodes, bound, b);
        p.clockwise = left.as_ref().and_then(V::as_str) == Some("leftHanded");
        emit(b, &p, &affine(world))
    }
}
