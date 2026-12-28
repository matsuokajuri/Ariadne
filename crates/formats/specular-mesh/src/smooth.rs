//! Subdivision surfaces: Catmull and Clark's scheme with creases (sharp ones and those of a
//! finite sharpness), a few steps of it and then each point moved to where endless steps
//! would take it.

use std::collections::HashMap;

/// A surface as its control mesh. The first three numbers of a point are its position; the
/// others (a colour) are smoothed along.
pub(crate) struct Cage<const N: usize> {
    pub points: Vec<[f64; N]>,
    /// The corners of all faces, one face after the other.
    pub corners: Vec<u32>,
    /// How many corners each face has.
    pub faces: Vec<u32>,
    /// Edges that stay sharp: the points they join, and for how many steps.
    pub creases: Vec<(u32, u32, f64)>,
    /// Points that stay where they are, and for how many steps.
    pub fixed: Vec<(u32, f64)>,
    /// Texture coordinates, one for each of `corners`, or none.
    pub uvs: Vec<[f32; 2]>,
    /// A point that only one face has is a corner of the surface.
    pub square: bool,
}

/// A smooth surface. A point on a crease is there once for each side of it.
pub(crate) struct Smooth<const N: usize> {
    pub points: Vec<[f64; N]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub quads: Vec<[u32; 4]>,
    /// The face of the cage each quad is a piece of.
    pub of: Vec<u32>,
}

const NONE: u32 = u32::MAX;

/// Quads a surface may come to.
const MOST: usize = 1_500_000;

/// The steps for a cage of so many corners, each of which becomes a quad first.
fn steps(corners: usize) -> u32 {
    (0..4)
        .rev()
        .find(|s| {
            corners.saturating_mul(1 << (2 * s)) <= [MOST, 600_000, 300_000, 150_000][*s as usize]
        })
        .map_or(0, |s| s + 1)
}

struct Edge {
    ends: [u32; 2],
    /// The corners its faces have it at; more than two make it a sharp one.
    at: [u32; 2],
    sharp: f64,
}

struct Net<const N: usize> {
    points: Vec<[f64; N]>,
    corners: Vec<u32>,
    start: Vec<u32>,
    of: Vec<u32>,
    uvs: Vec<[f32; 2]>,
    creases: HashMap<(u32, u32), f64>,
    fixed: HashMap<u32, f64>,
}

fn pair(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

fn plus<const N: usize>(a: &mut [f64; N], b: &[f64; N], k: f64) {
    for (a, b) in a.iter_mut().zip(b) {
        *a += b * k;
    }
}

fn mix<const N: usize>(a: &[f64; N], b: &[f64; N], k: f64) -> [f64; N] {
    std::array::from_fn(|i| a[i] * (1.0 - k) + b[i] * k)
}

fn middle(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// The smooth surface of `cage`; `None` when its numbers do not make a mesh or it has too
/// many faces to be divided even once.
pub(crate) fn smooth<const N: usize>(cage: Cage<N>) -> Option<Smooth<N>> {
    let n = cage.points.len() as u32;
    let all: u64 = cage.faces.iter().map(|&f| u64::from(f)).sum();
    if cage.points.iter().flatten().any(|v| !v.is_finite())
        || all != cage.corners.len() as u64
        || cage.corners.is_empty()
        || cage.corners.iter().any(|&c| c >= n)
        || !(cage.uvs.is_empty() || cage.uvs.len() == cage.corners.len())
    {
        return None;
    }
    let steps = steps(cage.corners.len());
    if steps == 0 {
        return None;
    }
    // Faces of fewer than three corners are none.
    let mut net = Net {
        points: cage.points,
        corners: Vec::with_capacity(cage.corners.len()),
        start: vec![0],
        of: Vec::new(),
        uvs: Vec::with_capacity(cage.uvs.len()),
        creases: HashMap::new(),
        fixed: cage.fixed.into_iter().filter(|f| f.1 > 0.0).collect(),
    };
    for (a, b, s) in cage.creases {
        if s > 0.0 {
            let e = net.creases.entry(pair(a, b)).or_insert(s);
            *e = e.max(s);
        }
    }
    let mut at = 0;
    for (i, &f) in cage.faces.iter().enumerate() {
        let own = at..at + f as usize;
        at = own.end;
        if f < 3 {
            continue;
        }
        net.corners.extend_from_slice(&cage.corners[own.clone()]);
        if !cage.uvs.is_empty() {
            net.uvs.extend_from_slice(&cage.uvs[own]);
        }
        net.start.push(net.corners.len() as u32);
        net.of.push(i as u32);
    }
    if net.of.is_empty() {
        return None;
    }
    if cage.square {
        let mut used = vec![0u32; n as usize];
        for &c in &net.corners {
            used[c as usize] += 1;
        }
        for (i, u) in used.iter().enumerate() {
            if *u == 1 {
                net.fixed.insert(i as u32, f64::INFINITY);
            }
        }
    }
    for _ in 0..steps {
        net = net.divide();
    }
    Some(net.finish())
}

impl<const N: usize> Net<N> {
    /// The edges, and the edge that leaves each corner.
    fn edges(&self) -> (Vec<Edge>, Vec<u32>) {
        let mut half: Vec<(u32, u32, u32)> = Vec::with_capacity(self.corners.len());
        for f in self.start.windows(2) {
            for i in f[0]..f[1] {
                let next = if i + 1 == f[1] { f[0] } else { i + 1 };
                let (a, b) = pair(self.corners[i as usize], self.corners[next as usize]);
                half.push((a, b, i));
            }
        }
        half.sort_unstable();
        let mut edges: Vec<Edge> = Vec::with_capacity(half.len() / 2 + 1);
        let mut leaves = vec![0; self.corners.len()];
        for (a, b, i) in half {
            match edges.last_mut() {
                Some(e) if e.ends == [a, b] => {
                    if e.at[1] == NONE {
                        e.at[1] = i;
                    } else {
                        e.sharp = f64::INFINITY;
                    }
                }
                _ => edges.push(Edge {
                    ends: [a, b],
                    at: [i, NONE],
                    sharp: self.creases.get(&(a, b)).copied().unwrap_or(0.0),
                }),
            }
            leaves[i as usize] = edges.len() as u32 - 1;
        }
        for e in &mut edges {
            if e.at[1] == NONE {
                e.sharp = f64::INFINITY;
            }
        }
        (edges, leaves)
    }

    /// What each point has around it: how many sharp edges, how sharp they are in all, and
    /// the sum of the points at their other ends.
    fn sharp_around(&self, edges: &[Edge]) -> Vec<(u32, f64, [f64; N])> {
        let mut out = vec![(0, 0.0, [0.0; N]); self.points.len()];
        for e in edges.iter().filter(|e| e.sharp > 0.0) {
            for k in 0..2 {
                let o = &mut out[e.ends[k] as usize];
                o.0 += 1;
                o.1 += e.sharp;
                plus(&mut o.2, &self.points[e.ends[1 - k] as usize], 1.0);
            }
        }
        out
    }

    fn divide(self) -> Net<N> {
        let (edges, leaves) = self.edges();
        let (nv, ne, nf) = (self.points.len(), edges.len(), self.of.len());
        let mut points = Vec::with_capacity(nv + ne + nf);
        points.resize(nv + ne, [0.0; N]);
        // The middle of each face.
        for f in self.start.windows(2) {
            let own = &self.corners[f[0] as usize..f[1] as usize];
            let mut p = [0.0; N];
            for &c in own {
                plus(&mut p, &self.points[c as usize], 1.0 / own.len() as f64);
            }
            points.push(p);
        }
        // A point for each edge.
        let mut face = vec![0u32; self.corners.len()];
        for (i, f) in self.start.windows(2).enumerate() {
            face[f[0] as usize..f[1] as usize].fill(i as u32);
        }
        // For the points there were: faces, edges, the middles of both.
        let mut around = vec![(0u32, 0u32, [0.0; N], [0.0; N]); nv];
        for (k, e) in edges.iter().enumerate() {
            let [a, b] = e.ends.map(|v| self.points[v as usize]);
            let mid = mix(&a, &b, 0.5);
            let p = if e.sharp >= 1.0 {
                mid
            } else {
                let [f, g] = e.at.map(|c| points[nv + ne + face[c as usize] as usize]);
                mix(&mix(&mid, &mix(&f, &g, 0.5), 0.5), &mid, e.sharp)
            };
            points[nv + k] = p;
            for v in e.ends {
                let o = &mut around[v as usize];
                o.1 += 1;
                plus(&mut o.3, &mid, 1.0);
            }
        }
        for (i, &c) in self.corners.iter().enumerate() {
            let o = &mut around[c as usize];
            o.0 += 1;
            plus(&mut o.2, &points[nv + ne + face[i] as usize], 1.0);
        }
        let sharp = self.sharp_around(&edges);
        for (v, old) in self.points.iter().enumerate() {
            let (nf, ne, faces, mids) = &around[v];
            if *nf == 0 {
                points[v] = *old;
                continue;
            }
            let round = {
                let n = f64::from(*nf);
                let mut p = old.map(|c| c * (n - 3.0) / n);
                plus(&mut p, faces, 1.0 / (n * n));
                plus(&mut p, mids, 2.0 / (n * f64::from(*ne)));
                p
            };
            let stiff = self.fixed.get(&(v as u32)).copied().unwrap_or(0.0);
            let (k, sum, ends) = &sharp[v];
            let bent = match k {
                0 | 1 => round,
                2 => {
                    let mut p = old.map(|c| c * 0.75);
                    plus(&mut p, ends, 0.125);
                    mix(&round, &p, (sum / 2.0).min(1.0))
                }
                k => mix(&round, old, (sum / f64::from(*k)).min(1.0)),
            };
            points[v] = mix(&bent, old, stiff.min(1.0));
        }
        let mut creases = HashMap::new();
        for (k, e) in edges.iter().enumerate().filter(|(_, e)| e.sharp > 1.0) {
            for v in e.ends {
                creases.insert((v, (nv + k) as u32), e.sharp - 1.0);
            }
        }
        let fixed = self.fixed.iter().filter(|f| *f.1 > 1.0);
        let fixed = fixed.map(|(v, s)| (*v, s - 1.0)).collect();
        let n = self.corners.len();
        let mut out = Net {
            points,
            corners: Vec::with_capacity(n * 4),
            start: (0..=n as u32).map(|i| i * 4).collect(),
            of: Vec::with_capacity(n),
            uvs: Vec::with_capacity(if self.uvs.is_empty() { 0 } else { n * 4 }),
            creases,
            fixed,
        };
        for (i, f) in self.start.windows(2).enumerate() {
            let own = f[0] as usize..f[1] as usize;
            let uv = (!self.uvs.is_empty()).then(|| {
                let own = &self.uvs[own.clone()];
                let k = 1.0 / own.len() as f32;
                own.iter()
                    .fold([0.0; 2], |a, b| [a[0] + b[0] * k, a[1] + b[1] * k])
            });
            for c in own.clone() {
                let before = if c == own.start { own.end - 1 } else { c - 1 };
                let after = if c + 1 == own.end { own.start } else { c + 1 };
                out.corners.extend([
                    self.corners[c],
                    nv as u32 + leaves[c],
                    (nv + ne + i) as u32,
                    nv as u32 + leaves[before],
                ]);
                out.of.push(self.of[i]);
                if let Some(uv) = uv {
                    let own = self.uvs[c];
                    let (next, last) =
                        (middle(own, self.uvs[after]), middle(self.uvs[before], own));
                    out.uvs.extend([own, next, uv, last]);
                }
            }
        }
        out
    }

    /// The points where they come to lie, and the normals there.
    fn finish(self) -> Smooth<N> {
        let (edges, _) = self.edges();
        let sharp = self.sharp_around(&edges);
        let mut around = vec![(0u32, [0.0; N], [0.0; N]); self.points.len()];
        for q in self.corners.chunks_exact(4) {
            for i in 0..4 {
                let o = &mut around[q[i] as usize];
                o.0 += 1;
                plus(&mut o.2, &self.points[q[(i + 2) % 4] as usize], 1.0);
            }
        }
        for e in &edges {
            for k in 0..2 {
                let far = self.points[e.ends[1 - k] as usize];
                plus(&mut around[e.ends[k] as usize].1, &far, 1.0);
            }
        }
        let points: Vec<[f64; N]> = (self.points.iter().enumerate())
            .map(|(v, old)| {
                let (n, ends, across) = &around[v];
                if *n == 0 || self.fixed.contains_key(&(v as u32)) {
                    return *old;
                }
                match &sharp[v] {
                    (0 | 1, ..) => {
                        let n = f64::from(*n);
                        let mut p = old.map(|c| c * n / (n + 5.0));
                        plus(&mut p, ends, 4.0 / (n * (n + 5.0)));
                        plus(&mut p, across, 1.0 / (n * (n + 5.0)));
                        p
                    }
                    (2, _, ends) => {
                        let mut p = old.map(|c| c * 2.0 / 3.0);
                        plus(&mut p, ends, 1.0 / 6.0);
                        p
                    }
                    _ => *old,
                }
            })
            .collect();
        // Corners that meet at a point without a crease between them share its normal.
        let mut own: Vec<u32> = (0..self.corners.len() as u32).collect();
        fn first(own: &mut [u32], mut i: u32) -> u32 {
            while own[i as usize] != i {
                own[i as usize] = own[own[i as usize] as usize];
                i = own[i as usize];
            }
            i
        }
        let next = |c: u32| if c % 4 == 3 { c - 3 } else { c + 1 };
        for e in edges.iter().filter(|e| e.sharp < 1.0) {
            let [f, g] = e.at;
            for (a, b) in [(f, g), (f, next(g)), (next(f), g), (next(f), next(g))] {
                if self.corners[a as usize] == self.corners[b as usize] {
                    let (a, b) = (first(&mut own, a), first(&mut own, b));
                    own[a.max(b) as usize] = a.min(b);
                }
            }
        }
        let mut sums = vec![[0.0f64; 3]; self.corners.len()];
        for (q, c) in self.corners.chunks_exact(4).enumerate() {
            let p: [[f64; 3]; 4] =
                std::array::from_fn(|i| std::array::from_fn(|k| points[c[i] as usize][k]));
            let (a, b): ([f64; 3], [f64; 3]) = (
                std::array::from_fn(|k| p[2][k] - p[0][k]),
                std::array::from_fn(|k| p[3][k] - p[1][k]),
            );
            let n = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            for i in 0..4 {
                let to = first(&mut own, (q * 4 + i) as u32);
                plus(&mut sums[to as usize], &n, 1.0);
            }
        }
        let mut made: HashMap<(u32, [u32; 2]), u32> = HashMap::new();
        let mut out = Smooth {
            points: Vec::with_capacity(points.len()),
            normals: Vec::with_capacity(points.len()),
            uvs: Vec::new(),
            quads: Vec::with_capacity(self.of.len()),
            of: self.of,
        };
        for q in 0..self.corners.len() / 4 {
            out.quads.push(std::array::from_fn(|i| {
                let c = q * 4 + i;
                let to = first(&mut own, c as u32);
                let uv = self.uvs.get(c).copied();
                let key = (to, uv.map_or([0; 2], |uv| uv.map(f32::to_bits)));
                *made.entry(key).or_insert_with(|| {
                    let n = sums[to as usize];
                    let long = n.iter().map(|c| c * c).sum::<f64>().sqrt();
                    out.points.push(points[self.corners[c] as usize]);
                    out.normals.push(match long > 0.0 {
                        true => n.map(|c| (c / long) as f32),
                        false => [0.0, 0.0, 1.0],
                    });
                    out.uvs.extend(uv);
                    out.points.len() as u32 - 1
                })
            }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Cage<3> {
        let points = (0..8)
            .map(|i| [i & 1, i >> 1 & 1, i >> 2].map(|c| f64::from(c) * 2.0 - 1.0))
            .collect();
        #[rustfmt::skip]
        let corners = vec![
            0, 2, 3, 1,  4, 5, 7, 6,  0, 1, 5, 4,  2, 6, 7, 3,  0, 4, 6, 2,  1, 3, 7, 5,
        ];
        Cage {
            points,
            corners,
            faces: vec![4; 6],
            creases: Vec::new(),
            fixed: Vec::new(),
            uvs: Vec::new(),
            square: true,
        }
    }

    fn far(s: &Smooth<3>) -> (f64, f64) {
        let r = s
            .points
            .iter()
            .map(|p| p.iter().map(|c| c * c).sum::<f64>().sqrt());
        r.fold((f64::MAX, 0.0), |(a, b), r| (a.min(r), b.max(r)))
    }

    #[test]
    fn a_cube_becomes_round() {
        let s = smooth(cube()).unwrap();
        assert_eq!(s.quads.len(), 6 * 256);
        assert_eq!(s.points.len(), 6 * 256 + 2);
        // The corner's limit is known: (9·1 + 4·(1/3)·3 + (−1/3)·3) / 24 of each axis.
        let (near, most) = far(&s);
        assert!(near > 0.7 && most < 1.0, "{near} {most}");
        let limit = {
            // V, its three neighbours and three opposite corners of the cage itself.
            let (n, v) = (3.0, 1.0);
            // On the cage: the sum along x of the ends (1, 1, −1) and of what is across.
            (n * n * v + 4.0 * 1.0 + (1.0 - 1.0 - 1.0)) / (n * (n + 5.0))
        };
        let top = s
            .points
            .iter()
            .map(|p| p[0].min(p[1]).min(p[2]))
            .fold(0.0, f64::max);
        assert!((top - limit).abs() < 1e-9, "{top} {limit}");
        // Every normal looks outward.
        for (p, n) in s.points.iter().zip(&s.normals) {
            let d: f64 = p.iter().zip(n).map(|(a, b)| a * f64::from(*b)).sum();
            assert!(d > 0.5);
        }
    }

    #[test]
    fn creases_stay() {
        // All edges sharp: the cube, each side with normals of its own.
        let mut c = cube();
        for f in c.corners.clone().chunks_exact(4) {
            c.creases
                .extend((0..4).map(|i| (f[i], f[(i + 1) % 4], f64::INFINITY)));
        }
        let s = smooth(c).unwrap();
        let (_, most) = far(&s);
        assert!((most - 3f64.sqrt()).abs() < 1e-9);
        let flat = |n: &[f32; 3]| n.iter().filter(|c| c.abs() > 1e-6).count() == 1;
        assert!(s.normals.iter().all(flat));
        // The rims of top and bottom sharp: circles of the B-spline there, round between.
        let mut c = cube();
        for f in [[0, 1, 3, 2], [4, 5, 7, 6]] {
            c.creases
                .extend((0..4).map(|i| (f[i], f[(i + 1) % 4], f64::INFINITY)));
        }
        let s = smooth(c).unwrap();
        let top = s
            .points
            .iter()
            .filter(|p| (p[2] - 1.0).abs() < 1e-9)
            .count();
        assert!(top > 200, "{top}");
        // Some sharpness: between the two.
        let mut c = cube();
        for f in c.corners.clone().chunks_exact(4) {
            c.creases
                .extend((0..4).map(|i| (f[i], f[(i + 1) % 4], 1.5)));
        }
        let (_, most) = far(&smooth(c).unwrap());
        assert!(most > 1.0 && most < 1.7, "{most}");
    }

    #[test]
    fn a_sheet_keeps_its_corners_and_texture() {
        let c = Cage {
            points: vec![
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 0.0],
                [4.0, 4.0, 0.0],
                [0.0, 4.0, 0.0],
            ],
            corners: vec![0, 1, 2, 3],
            faces: vec![4],
            creases: Vec::new(),
            fixed: Vec::new(),
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            square: true,
        };
        let s = smooth(c).unwrap();
        for (p, uv) in s.points.iter().zip(&s.uvs) {
            assert!((p[0] / 4.0 - f64::from(uv[0])).abs() < 1e-6 && p[2] == 0.0);
        }
        assert!(s.points.contains(&[4.0, 4.0, 0.0]));
        assert!(s.normals.iter().all(|n| n[2] > 0.99));
    }

    #[test]
    fn nonsense_makes_none() {
        let cage = |points: Vec<[f64; 3]>, corners: Vec<u32>, faces: Vec<u32>| Cage {
            points,
            corners,
            faces,
            creases: vec![(7, 9, 1.0)],
            fixed: vec![(12, 1.0)],
            uvs: Vec::new(),
            square: false,
        };
        assert!(smooth(cage(vec![], vec![], vec![])).is_none());
        assert!(smooth(cage(vec![[0.0; 3]; 2], vec![0, 1, 2], vec![3])).is_none());
        assert!(smooth(cage(vec![[0.0; 3]; 3], vec![0, 1, 2], vec![4])).is_none());
        assert!(smooth(cage(vec![[0.0; 3]; 3], vec![0, 1], vec![2])).is_none());
        // Three faces on one edge, a face twice through a point: no harm.
        let p = vec![
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0; 3],
        ];
        assert!(smooth(cage(p.clone(), vec![0, 1, 2, 0, 1, 3, 0, 1, 4], vec![3; 3])).is_some());
        assert!(smooth(cage(p, vec![0, 1, 0, 2], vec![4])).is_some());
    }
}
