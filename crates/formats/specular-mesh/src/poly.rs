//! Polygon meshes as the scene formats give them (USD, COLLADA, 3DS, LightWave, FBX): faces of
//! any size over a position array, with normals, texture coordinates and colours per vertex,
//! per face corner, per face or constant, and a material per face. [`emit`] triangulates them
//! (fans for convex quads and triangles, ear clipping in the face's plane for larger faces),
//! transforms them into the model and adds them to a [`Builder`]. Vertices are shared where
//! every attribute is per vertex, else split per corner; computed normals stay smooth across
//! the split (or follow the reader's smoothing keys).

use crate::Result;
use crate::builder::{Affine, Builder, apply3};
use crate::smooth::{Cage, smooth};

/// How an attribute is given.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Attr<'a, T> {
    None,
    /// One per position.
    Vertex(&'a [T]),
    /// One per face corner, in face order.
    Corner(&'a [T]),
    /// One per face.
    Face(&'a [T]),
    Constant(T),
}

impl<T: Copy> Attr<'_, T> {
    fn get(&self, vertex: usize, corner: usize, face: usize) -> Option<T> {
        match self {
            Attr::None => None,
            Attr::Vertex(v) => v.get(vertex).copied(),
            Attr::Corner(v) => v.get(corner).copied(),
            Attr::Face(v) => v.get(face).copied(),
            Attr::Constant(c) => Some(*c),
        }
    }

    fn per_vertex(&self) -> bool {
        matches!(self, Attr::None | Attr::Vertex(_) | Attr::Constant(_))
    }
}

/// One polygon mesh.
#[derive(Clone, Copy)]
pub(crate) struct Poly<'a> {
    pub positions: &'a [[f32; 3]],
    /// Corners of each face.
    pub counts: &'a [u32],
    /// Position index of each corner, face after face.
    pub indices: &'a [u32],
    pub normals: Attr<'a, [f32; 3]>,
    pub uvs: Attr<'a, [f32; 2]>,
    pub colors: Attr<'a, [u8; 4]>,
    /// Material of each face (`None`: the mesh's own).
    pub face_materials: Option<&'a [Option<u32>]>,
    pub material: Option<u32>,
    /// Faces wind clockwise (USD `leftHanded`, LightWave).
    pub clockwise: bool,
    /// Smoothing key of each corner: corners with equal keys share a computed normal (3DS
    /// smoothing groups). `None`: corners of one position share it.
    pub smooth_keys: Option<&'a [u32]>,
}

impl<'a> Poly<'a> {
    pub fn new(positions: &'a [[f32; 3]], counts: &'a [u32], indices: &'a [u32]) -> Poly<'a> {
        Poly {
            positions,
            counts,
            indices,
            normals: Attr::None,
            uvs: Attr::None,
            colors: Attr::None,
            face_materials: None,
            material: None,
            clockwise: false,
            smooth_keys: None,
        }
    }
}

/// The smoothing keys of faces that are smooth where they meet at no more than an angle (in
/// radians, `angle` of a face; none at 0) and are of one `group`.
pub(crate) fn keys_by_angle(p: &Poly, angle: impl Fn(usize) -> (f32, u32)) -> Vec<u32> {
    let mut faces = Vec::with_capacity(p.counts.len());
    let mut held: Vec<Vec<(u32, u32)>> = vec![Vec::new(); p.positions.len()];
    let mut at = 0;
    for (f, &n) in p.counts.iter().enumerate() {
        let own = p.indices.get(at..at + n as usize).unwrap_or(&[]);
        let place = |i: usize| (p.positions.get(own[i] as usize)).map_or([0.0; 3], |p| *p);
        // Newell's: right for faces of any number of corners.
        let mut turn = [0f32; 3];
        for i in 0..own.len() {
            let (a, b) = (place(i), place((i + 1) % own.len()));
            for (k, t) in turn.iter_mut().enumerate() {
                let (u, v) = ((k + 1) % 3, (k + 2) % 3);
                *t += (a[u] - b[u]) * (a[v] + b[v]);
            }
            if let Some(h) = held.get_mut(own[i] as usize) {
                h.push((f as u32, (at + i) as u32));
            }
        }
        let l = turn.iter().map(|v| v * v).sum::<f32>().sqrt();
        faces.push((turn.map(|v| v / l.max(1e-20)), angle(f)));
        at += n as usize;
    }
    let mut keys: Vec<u32> = (0..p.indices.len() as u32).collect();
    for own in held.iter().filter(|h| (2..=64).contains(&h.len())) {
        let mut open: Vec<usize> = Vec::new();
        let mut done = vec![false; own.len()];
        for i in 0..own.len() {
            if std::mem::replace(&mut done[i], true) {
                continue;
            }
            open.push(i);
            while let Some(a) = open.pop() {
                keys[own[a].1 as usize] = own[i].1;
                let (na, (angle, group)) = faces[own[a].0 as usize];
                if angle <= 0.0 {
                    continue;
                }
                for b in 0..own.len() {
                    let (nb, (_, other)) = faces[own[b].0 as usize];
                    let turned = (0..3).map(|k| na[k] * nb[k]).sum::<f32>();
                    if !done[b] && other == group && turned >= angle.min(3.2).cos() - 1e-4 {
                        done[b] = true;
                        open.push(b);
                    }
                }
            }
        }
    }
    keys
}

/// The smoothing keys of triangles in smoothing groups: two of them that meet at a point are
/// smooth there when they have a group in common (`group` of a face, a bit for each; 0 is
/// flat).
pub(crate) fn keys_by_group(indices: &[u32], group: impl Fn(usize) -> u32) -> Vec<u32> {
    let mut keys: Vec<u32> = (0..indices.len() as u32).collect();
    let mut order = keys.clone();
    order.sort_by_key(|k| indices[*k as usize]);
    for own in order.chunk_by(|a, b| indices[*a as usize] == indices[*b as usize]) {
        // Which groups go together, and their key: no two have a group in common.
        let mut sets: Vec<(u32, u32)> = Vec::new();
        for (n, k) in own.iter().enumerate() {
            let bits = group(*k as usize / 3);
            if bits == 0 {
                continue;
            }
            let (mut all, mut key) = (bits, *k);
            let mut joined = Vec::new();
            sets.retain(|(other, to)| {
                if other & bits == 0 {
                    return true;
                }
                all |= other;
                key = key.min(*to);
                joined.push(*to);
                false
            });
            if joined.len() > 1 {
                for k in &own[..n] {
                    let k = &mut keys[*k as usize];
                    if joined.contains(k) {
                        *k = key;
                    }
                }
            }
            keys[*k as usize] = key;
            sets.push((all, key));
        }
    }
    keys
}

/// Adds `p`, transformed by `xf`, to `b`. Faces with fewer than three corners or a corner
/// out of range are skipped (noted).
pub(crate) fn emit(b: &mut Builder, p: &Poly, xf: &Affine) -> Result<()> {
    let n = p.positions.len();
    let corners: usize = p.counts.iter().map(|&c| c as usize).sum();
    if corners > p.indices.len() {
        b.note_once("a mesh has fewer face indices than its face sizes need");
    }
    let flip = (xf.det() < 0.0) != p.clockwise;
    let nm = xf.normals();
    let shared = p.normals.per_vertex()
        && p.uvs.per_vertex()
        && p.colors.per_vertex()
        && p.smooth_keys.is_none();
    // Smoothing keys continue after those already in the builder.
    let key_base = *b.keys().1;
    let mut smooth_slots: std::collections::HashMap<u32, u32> = Default::default();
    let mut next_slot = key_base + n as u32;
    *b.keys().1 = next_slot;
    b.keyed |= p.smooth_keys.is_some();
    let mut vertex_of = |b: &mut Builder, v: usize, corner: usize, face: usize| -> Result<u32> {
        let pos = xf.exact(p.positions[v].map(f64::from));
        let pos = b.near.place(pos);
        let normal = p.normals.get(v, corner, face).map(|q| apply3(&nm, q));
        let uv = p.uvs.get(v, corner, face);
        let colour = p.colors.get(v, corner, face);
        let i = b.vertex(pos, normal, colour, uv)?;
        if let Some(own) = &mut b.own {
            own.from.push(v as u32);
            own.normals.extend(p.normals.get(v, corner, face));
        }
        let key = match p.smooth_keys.and_then(|k| k.get(corner)) {
            Some(&k) => *smooth_slots.entry(k).or_insert_with(|| {
                next_slot += 1;
                next_slot - 1
            }),
            None => key_base + v as u32,
        };
        // The vertex just added got a key of its own.
        let (keys, next) = b.keys();
        *next = next_slot;
        if let Some(k) = keys.last_mut() {
            *k = key;
        }
        Ok(i)
    };
    let mut first_shared: Option<u32> = None;
    if shared {
        b.reserve_vertices(n)?;
        let start = b.vertex_count();
        for v in 0..n {
            vertex_of(b, v, 0, 0)?;
        }
        first_shared = Some(start);
    }
    let mut skipped = 0usize;
    let mut at = 0usize;
    let mut tris = Vec::new();
    let mut corner_vertex: Vec<u32> = Vec::new();
    for (face, &count) in p.counts.iter().enumerate() {
        let count = count as usize;
        let Some(ix) = p.indices.get(at..at + count) else {
            break;
        };
        let start = at;
        at += count;
        if count < 3 || ix.iter().any(|&i| i as usize >= n) {
            skipped += 1;
            continue;
        }
        let m = p
            .face_materials
            .and_then(|f| f.get(face).copied().flatten())
            .or(p.material);
        b.material(m);
        corner_vertex.clear();
        for (k, &v) in ix.iter().enumerate() {
            corner_vertex.push(match first_shared {
                Some(s) => s + v,
                None => vertex_of(b, v as usize, start + k, face)?,
            });
        }
        tris.clear();
        triangulate(p.positions, ix, &mut tris);
        for t in &tris {
            let [a, c, d] = t.map(|k| corner_vertex[k]);
            if flip {
                b.triangle(a, d, c)?;
            } else {
                b.triangle(a, c, d)?;
            }
        }
    }
    if skipped > 0 {
        b.note(format!(
            "{skipped} faces with fewer than three corners or bad indices skipped"
        ));
    }
    Ok(())
}

/// What a subdivision surface says besides its control mesh.
#[derive(Clone, Debug, Default)]
pub struct Creases {
    /// Runs of points joined by sharp edges, one run after the other.
    pub runs: Vec<u32>,
    /// How many points each run has.
    pub lengths: Vec<u32>,
    /// One for each run, or one for each edge of all runs.
    pub sharpness: Vec<f64>,
    pub corners: Vec<u32>,
    pub corner_sharpness: Vec<f64>,
    /// Faces that are not there.
    pub holes: Vec<u32>,
    /// Points only one face has are not corners of the surface.
    pub round: bool,
}

impl Creases {
    /// Sharpness from here on counts as endless.
    const ENDLESS: f64 = 10.0;

    fn edges(&self) -> Vec<(u32, u32, f64)> {
        let each = self.sharpness.len() != self.lengths.len();
        let mut out = Vec::new();
        let (mut at, mut edge) = (0usize, 0usize);
        for (i, &n) in self.lengths.iter().enumerate() {
            let Some(run) = self.runs.get(at..at.saturating_add(n as usize)) else {
                break;
            };
            at += n as usize;
            for w in run.windows(2) {
                let s = self.sharpness.get(if each { edge } else { i });
                out.push((w[0], w[1], Self::endless(s)));
                edge += 1;
            }
        }
        out
    }

    fn endless(s: Option<&f64>) -> f64 {
        match s {
            Some(&s) if s < Self::ENDLESS => s,
            Some(s) if s.is_nan() => 0.0,
            _ => f64::INFINITY,
        }
    }
}

/// The control mesh `p`, with four numbers for each of its points.
fn cage(p: &Poly, creases: &Creases, with: impl Fn(usize) -> [f64; 4]) -> Cage<7> {
    let corners: usize = p.counts.iter().map(|&c| c as usize).sum();
    Cage {
        points: (p.positions.iter().enumerate())
            .map(|(i, q)| {
                let c = with(i);
                let q = q.map(f64::from);
                [q[0], q[1], q[2], c[0], c[1], c[2], c[3]]
            })
            .collect(),
        corners: p.indices.get(..corners).unwrap_or_default().to_vec(),
        faces: p.counts.to_vec(),
        creases: creases.edges(),
        fixed: (creases.corners.iter().enumerate())
            .map(|(i, &v)| (v, Creases::endless(creases.corner_sharpness.get(i))))
            .collect(),
        uvs: match p.uvs {
            Attr::None => Vec::new(),
            _ => {
                let mut out = Vec::with_capacity(corners);
                let mut at = 0;
                for (face, &n) in p.counts.iter().enumerate() {
                    for corner in at..at + n as usize {
                        let v = p.indices.get(corner).map_or(0, |v| *v as usize);
                        out.push(p.uvs.get(v, corner, face).unwrap_or_default());
                    }
                    at += n as usize;
                }
                out
            }
        },
        square: !creases.round,
    }
}

/// What four numbers of each point of `p` become along the smooth surface: one for each point
/// that [`emit_smooth`] makes. None when that cannot be made.
pub(crate) fn along(
    p: &Poly,
    creases: &Creases,
    with: impl Fn(usize) -> [f64; 4],
) -> Option<Vec<[f64; 4]>> {
    let mut p = *p;
    p.uvs = Attr::None;
    let made = smooth(cage(&p, creases, with))?;
    Some(
        made.points
            .iter()
            .map(|v| [v[3], v[4], v[5], v[6]])
            .collect(),
    )
}

/// Adds the smooth surface `p` is the control mesh of; the mesh itself, with a note, when it
/// is too large to be smoothed.
pub(crate) fn emit_smooth(b: &mut Builder, p: &Poly, creases: &Creases, xf: &Affine) -> Result<()> {
    let corners: usize = p.counts.iter().map(|&c| c as usize).sum();
    let rgba = |c: Option<[u8; 4]>| c.map_or([1.0; 4], |c| c.map(|v| f64::from(v) / 255.0));
    let colour = |i: usize| match p.colors {
        Attr::Vertex(v) => rgba(v.get(i).copied()),
        _ => [0.0; 4],
    };
    let cage = cage(p, creases, colour);
    // Colours of single corners have nothing to be smoothed along, unless all that meet at
    // a point are the same.
    if let Attr::Corner(all) = p.colors {
        let mut own: Vec<Option<[u8; 4]>> = vec![None; p.positions.len()];
        let same = p.indices.iter().zip(all).all(|(&i, c)| {
            let Some(slot) = own.get_mut(i as usize) else {
                return true;
            };
            *slot.get_or_insert(*c) == *c
        });
        if same && all.len() >= corners {
            let own: Vec<[u8; 4]> = own.into_iter().map(|c| c.unwrap_or([255; 4])).collect();
            let mut p = *p;
            p.colors = Attr::Vertex(&own);
            return emit_smooth(b, &p, creases, xf);
        }
    }
    let made = match p.colors {
        Attr::Corner(_) => None,
        _ => smooth(cage),
    };
    let Some(mut s) = made else {
        b.note_once("subdivision surfaces are shown as their control cage");
        return emit(b, p, xf);
    };
    if !creases.holes.is_empty() {
        let holes: std::collections::HashSet<u32> = creases.holes.iter().copied().collect();
        let mut of = s.of.iter();
        s.quads
            .retain(|_| !of.next().is_some_and(|f| holes.contains(f)));
        s.of.retain(|f| !holes.contains(f));
    }
    if p.clockwise {
        for n in &mut s.normals {
            *n = n.map(|c| -c);
        }
    }
    let positions: Vec<[f32; 3]> = s
        .points
        .iter()
        .map(|p| [p[0], p[1], p[2]].map(|c| c as f32))
        .collect();
    let counts = vec![4; s.quads.len()];
    let colors: Vec<[u8; 4]> = match p.colors {
        Attr::Vertex(_) => (s.points.iter())
            .map(|p| [p[3], p[4], p[5], p[6]].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
            .collect(),
        Attr::Face(c) => {
            s.of.iter()
                .map(|&f| c.get(f as usize).copied().unwrap_or([255; 4]))
                .collect()
        }
        _ => Vec::new(),
    };
    let materials: Option<Vec<Option<u32>>> = p.face_materials.map(|m| {
        s.of.iter()
            .map(|&f| m.get(f as usize).copied().flatten())
            .collect()
    });
    let mut q = Poly::new(&positions, &counts, s.quads.as_flattened());
    q.normals = Attr::Vertex(&s.normals);
    if !s.uvs.is_empty() {
        q.uvs = Attr::Vertex(&s.uvs);
    }
    q.colors = match p.colors {
        Attr::Vertex(_) => Attr::Vertex(&colors),
        Attr::Face(_) => Attr::Face(&colors),
        other => other,
    };
    q.face_materials = materials.as_deref();
    q.material = p.material;
    q.clockwise = p.clockwise;
    if let Some(own) = &mut b.own {
        own.smooth = true;
    }
    emit(b, &q, xf)
}

/// Triangles (as corner numbers) of the face whose corners are `ix`: a fan for triangles
/// and convex quads, else ear clipping in the plane of the face's Newell normal (a fan when
/// that fails).
pub(crate) fn triangulate(pos: &[[f32; 3]], ix: &[u32], out: &mut Vec<[usize; 3]>) {
    let n = ix.len();
    let fan = |out: &mut Vec<[usize; 3]>| {
        for k in 1..n - 1 {
            out.push([0, k, k + 1]);
        }
    };
    if n == 3 {
        out.push([0, 1, 2]);
        return;
    }
    let p: Vec<[f64; 3]> = ix.iter().map(|&i| pos[i as usize].map(f64::from)).collect();
    // Newell normal.
    let mut nrm = [0f64; 3];
    for k in 0..n {
        let (a, b) = (p[k], p[(k + 1) % n]);
        nrm[0] += (a[1] - b[1]) * (a[2] + b[2]);
        nrm[1] += (a[2] - b[2]) * (a[0] + b[0]);
        nrm[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let axis = (0..3)
        .max_by(|&a, &b| nrm[a].abs().total_cmp(&nrm[b].abs()))
        .unwrap_or(2);
    if nrm[axis].abs().partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        fan(out);
        return;
    }
    let (u, v) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let sign = nrm[axis].signum();
    let q: Vec<[f64; 2]> = p.iter().map(|a| [a[u], a[v] * sign]).collect();
    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    if n == 4 {
        // Convex quads: split along the shorter diagonal's side that keeps both halves
        // positive; else the other.
        let ok = |a, b, c| cross(q[a], q[b], q[c]) > 0.0;
        if ok(0, 1, 2) && ok(0, 2, 3) {
            out.extend([[0, 1, 2], [0, 2, 3]]);
        } else if ok(1, 2, 3) && ok(1, 3, 0) {
            out.extend([[1, 2, 3], [1, 3, 0]]);
        } else {
            fan(out);
        }
        return;
    }
    let mut left: Vec<usize> = (0..n).collect();
    let before = out.len();
    let mut guard = 0;
    while left.len() > 3 && guard < n * n {
        guard += 1;
        let m = left.len();
        let mut clipped = false;
        for k in 0..m {
            let (a, b, c) = (left[(k + m - 1) % m], left[k], left[(k + 1) % m]);
            if cross(q[a], q[b], q[c]) <= 0.0 {
                continue;
            }
            let inside = left.iter().any(|&o| {
                o != a
                    && o != b
                    && o != c
                    && cross(q[a], q[b], q[o]) >= 0.0
                    && cross(q[b], q[c], q[o]) >= 0.0
                    && cross(q[c], q[a], q[o]) >= 0.0
            });
            if inside {
                continue;
            }
            out.push([a, b, c]);
            left.remove(k);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if left.len() == 3 {
        out.push([left[0], left[1], left[2]]);
    } else {
        out.truncate(before);
        fan(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concave_faces_clip_into_ears() {
        // An L: a fan from corner 0 would cover the notch.
        let pos = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        let ix = [0, 1, 2, 3, 4, 5];
        let mut t = Vec::new();
        triangulate(&pos, &ix, &mut t);
        assert_eq!(t.len(), 4);
        let area: f32 = t
            .iter()
            .map(|&[a, b, c]| {
                let (a, b, c) = (pos[a], pos[b], pos[c]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
            })
            .sum();
        assert!((area - 3.0).abs() < 1e-5, "{area}");
    }

    #[test]
    fn shared_and_split_vertices() {
        let pos = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let counts = [4];
        let ix = [0, 1, 2, 3];
        let mut b = Builder::new(&crate::Limits::default());
        emit(&mut b, &Poly::new(&pos, &counts, &ix), &Affine::IDENTITY).unwrap();
        assert_eq!((b.vertex_count(), b.triangle_count()), (4, 2));
        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let mut p = Poly::new(&pos, &counts, &ix);
        p.uvs = Attr::Corner(&uv);
        emit(&mut b, &p, &Affine::IDENTITY).unwrap();
        assert_eq!((b.vertex_count(), b.triangle_count()), (8, 4));
        let m = b.finish().unwrap();
        // Computed normals face +z (counter-clockwise faces).
        assert!(m.normals.iter().all(|n| n[2] > 0.99));
    }

    #[test]
    fn a_smooth_surface_keeps_what_its_faces_had() {
        // Two squares side by side, seen from below, the second one a hole.
        let pos = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
        ];
        let (counts, ix) = ([4, 4], [0, 1, 4, 3, 1, 2, 5, 4]);
        let mut b = Builder::new(&crate::Limits::default());
        let grey = b.add_material(crate::Material::default());
        let mut p = Poly::new(&pos, &counts, &ix);
        let colors = [
            [0, 0, 0, 255],
            [0, 0, 0, 255],
            [0; 4],
            [255; 4],
            [255; 4],
            [0; 4],
        ];
        p.colors = Attr::Vertex(&colors);
        p.clockwise = true;
        let own = [Some(grey), None];
        p.face_materials = Some(&own);
        let creases = Creases {
            holes: vec![1],
            ..Creases::default()
        };
        emit_smooth(&mut b, &p, &creases, &Affine::IDENTITY).unwrap();
        let m = b.finish().unwrap();
        assert_eq!(m.triangle_count(), 256 * 2);
        assert_eq!(m.parts.len(), 1);
        assert_eq!(m.parts[0].material, Some(grey));
        assert!(m.bounds.max[0] < 1.01 && m.bounds.max[1] == 1.0);
        assert!(m.normals.iter().all(|n| n[2] < -0.99));
        assert!(m.notes.is_empty(), "{:?}", m.notes);
    }

    #[test]
    fn creases_are_read_by_run_or_by_edge() {
        let mut c = Creases {
            runs: vec![1, 2, 3, 7, 8],
            lengths: vec![3, 2],
            sharpness: vec![2.0, 10.0],
            ..Creases::default()
        };
        let inf = f64::INFINITY;
        assert_eq!(c.edges(), [(1, 2, 2.0), (2, 3, 2.0), (7, 8, inf)]);
        c.sharpness = vec![1.0, 2.0, 3.0];
        assert_eq!(c.edges(), [(1, 2, 1.0), (2, 3, 2.0), (7, 8, 3.0)]);
        c.lengths = vec![9];
        assert!(c.edges().is_empty());
    }
}
