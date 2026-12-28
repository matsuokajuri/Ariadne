//! Lines and points as thin solids. A [`Mesh`] is triangles and nothing else, so a line
//! becomes a narrow tube and a point a small ball, both in their plain colour without
//! shading, thin against the size of the whole model. They come after the surfaces' own
//! triangles and [`Thin`] says how many there are, so nobody counts them as surfaces.

use crate::builder::{cross, sub};
use crate::{Bounds, Error, Limits, Material, Mesh, Part, Result};

/// The lines and points of a model, and what they take up in its arrays (always the last
/// triangles and vertices).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Thin {
    /// Straight pieces of line.
    pub segments: usize,
    pub points: usize,
    pub triangles: usize,
    pub vertices: usize,
}

/// One line through its points, or a set of points.
#[derive(Clone, Debug, Default)]
pub struct Strand {
    pub joined: bool,
    pub at: Vec<[f32; 3]>,
    /// sRGB, one for each point; empty: only `base`.
    pub colors: Vec<[u8; 4]>,
    /// The radius at each point where the file gives one (a hair, a cable, a drop): then it
    /// is a body of its own, and shaded. Empty: just thick enough to be seen.
    pub radii: Vec<f32>,
    /// Linear, multiplied with the colours.
    pub base: [f32; 4],
}

#[derive(Default)]
pub(crate) struct Strokes {
    list: Vec<Strand>,
}

/// The colour of what has none: neither lost on a dark ground nor on a light one.
pub(crate) const PLAIN: [f32; 4] = [0.3, 0.3, 0.3, 1.0];

/// A turn sharper than this (the cosine between a piece of line and the plane two pieces
/// meet in) is not mitred: the tube ends and starts again.
const SHARP: f32 = 0.35;

impl Strokes {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Bytes held.
    pub fn bytes(&self) -> usize {
        let own = |s: &Strand| {
            size_of::<Strand>()
                + s.at.capacity() * 12
                + (s.colors.capacity() + s.radii.capacity()) * 4
        };
        self.list.iter().map(own).sum()
    }

    /// A line through `at`. `colors`: one for each point, or none.
    pub fn line(&mut self, at: Vec<[f32; 3]>, colors: Vec<[u8; 4]>, base: [f32; 4]) {
        self.add(Strand {
            joined: true,
            at,
            colors,
            radii: Vec::new(),
            base,
        });
    }

    pub fn dots(&mut self, at: Vec<[f32; 3]>, colors: Vec<[u8; 4]>, base: [f32; 4]) {
        self.add(Strand {
            joined: false,
            at,
            colors,
            radii: Vec::new(),
            base,
        });
    }

    pub fn add(&mut self, mut s: Strand) {
        if s.colors.len() != s.at.len() {
            s.colors.clear();
        }
        if s.radii.len() != s.at.len() {
            s.radii.clear();
        }
        let sound = |p: &[f32; 3]| p.iter().all(|c| c.is_finite());
        if !s.at.iter().all(sound) {
            let ok: Vec<bool> = s.at.iter().map(sound).collect();
            let mut k = ok.iter();
            s.colors.retain(|_| k.next() == Some(&true));
            let mut k = ok.iter();
            s.radii.retain(|_| k.next() == Some(&true));
            s.at.retain(sound);
        }
        if s.at.len() > usize::from(s.joined) {
            self.list.push(s);
        }
    }

    /// Lines given as pairs of points: pairs that carry on where the last one ended become
    /// one line.
    pub fn pairs(
        &mut self,
        pairs: impl Iterator<Item = [u32; 2]>,
        at: &[[f32; 3]],
        colors: Option<&[[u8; 4]]>,
        base: [f32; 4],
    ) {
        let mut run: Vec<u32> = Vec::new();
        for [a, b] in pairs {
            if run.last() != Some(&a) {
                self.indexed(&run, at, colors, base);
                run.clear();
                run.push(a);
            }
            run.push(b);
        }
        self.indexed(&run, at, colors, base);
    }

    /// A line through the points `run` names; numbers out of range are left out.
    pub fn indexed(
        &mut self,
        run: &[u32],
        at: &[[f32; 3]],
        colors: Option<&[[u8; 4]]>,
        base: [f32; 4],
    ) {
        let ok = || run.iter().map(|&i| i as usize).filter(|&i| i < at.len());
        if run.len() < 2 {
            return;
        }
        let colors = colors.filter(|c| c.len() == at.len());
        let c = colors.map_or(Vec::new(), |c| ok().map(|i| c[i]).collect());
        self.line(ok().map(|i| at[i]).collect(), c, base);
    }

    pub fn bounds(&self) -> Bounds {
        let mut b = Bounds::EMPTY;
        for p in self.list.iter().flat_map(|s| &s.at) {
            b.add(*p);
        }
        b
    }

    pub fn shift(&mut self, by: [f32; 3]) {
        for p in self.list.iter_mut().flat_map(|s| &mut s.at) {
            *p = sub(*p, by);
        }
    }

    /// Puts them into a finished mesh, whose bounds grow to hold them. `account` is told
    /// the bytes about to be taken.
    pub fn add_to(
        self,
        m: &mut Mesh,
        limits: &Limits,
        account: impl FnOnce(usize) -> Result<()>,
    ) -> Result<()> {
        if self.list.is_empty() {
            return Ok(());
        }
        let alone = m.indices.is_empty();
        m.bounds = m.bounds.union(&self.bounds());
        let of = |joined: bool| self.list.iter().filter(move |s| s.joined == joined);
        let segments: usize = of(true).map(|s| s.at.len() - 1).sum();
        let points: usize = of(false).map(|s| s.at.len()).sum();
        let size = match m.bounds.radius() * 2.0 {
            d if d > 0.0 => d,
            _ => 1.0,
        };
        // Beside surfaces they are the lesser part of the picture; in great numbers they
        // would cover each other.
        let crowd = |n: usize, few: f32| (few / n.max(1) as f32).powf(0.25).clamp(0.35, 1.0);
        let thick = size * if alone { 0.0012 } else { 0.0008 } * crowd(segments, 20_000.0);
        let wide = size * (0.02 * (points.max(1) as f32).powf(-0.25)).clamp(0.001, 0.01);
        let wide = if alone { wide } else { wide * 0.5 };
        if m.bounds.radius() <= 0.0 {
            // A single point still has to be looked at from somewhere.
            let (lo, hi) = (m.bounds.min, m.bounds.max);
            m.bounds.add(lo.map(|c| c - wide));
            m.bounds.add(hi.map(|c| c + wide));
        }
        let sides = match segments {
            0..50_000 => 6,
            50_000..500_000 => 4,
            _ => 3,
        };
        let ball = Ball::of(points);
        let more_vertices = (segments + of(true).count())
            .saturating_mul(sides)
            .saturating_add(points.saturating_mul(ball.at.len()));
        let more_triangles = segments
            .saturating_mul(sides * 2)
            .saturating_add(of(true).count().saturating_mul((sides - 2) * 2))
            .saturating_add(points.saturating_mul(ball.faces.len()));
        if m.positions.len().saturating_add(more_vertices) > limits.max_vertices
            || (m.indices.len() / 3).saturating_add(more_triangles) > limits.max_triangles
        {
            return Err(Error::TooLarge(format!(
                "{segments} pieces of line and {points} points"
            )));
        }
        account(more_vertices.saturating_mul(36) + more_triangles.saturating_mul(12))?;
        let (vertices, triangles) = (m.positions.len(), m.indices.len() / 3);
        if self.list.iter().any(|s| !s.colors.is_empty()) {
            m.colors.get_or_insert_with(|| vec![[255; 4]; vertices]);
        }
        m.positions.reserve(more_vertices);
        m.normals.reserve(more_vertices);
        m.indices.reserve(more_triangles * 3);
        let mut looks: Vec<(([f32; 4], bool), u32)> = Vec::new();
        for s in &self.list {
            let first = (m.indices.len() / 3) as u32;
            if s.joined {
                tube(m, s, thick, sides);
            } else {
                for (i, p) in s.at.iter().enumerate() {
                    let r = s.radii.get(i).map_or(wide, |r| r.max(wide * 0.35));
                    ball.put(m, *p, r, s.colors.get(i));
                }
            }
            let count = (m.indices.len() / 3) as u32 - first;
            if count == 0 {
                continue;
            }
            let kind = (s.base, s.radii.is_empty());
            let look = match looks.iter().find(|l| l.0 == kind) {
                Some(l) => l.1,
                None => {
                    m.materials.push(Material {
                        base_color: s.base,
                        unlit: kind.1,
                        ..Material::default()
                    });
                    let i = (m.materials.len() - 1) as u32;
                    looks.push((kind, i));
                    i
                }
            };
            match m.parts.last_mut() {
                Some(p) if p.material == Some(look) => p.count += count,
                _ => m.parts.push(Part {
                    first,
                    count,
                    material: Some(look),
                }),
            }
        }
        if let Some(uvs) = &mut m.uvs {
            uvs.resize(m.positions.len(), [0.0; 2]);
        }
        m.thin = Thin {
            segments,
            points,
            triangles: m.indices.len() / 3 - triangles,
            vertices: m.positions.len() - vertices,
        };
        Ok(())
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn along(p: [f32; 3], d: [f32; 3], k: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| p[i] + d[i] * k)
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = v.iter().map(|c| f64::from(*c).powi(2)).sum::<f64>().sqrt();
    (l > 0.0 && l.is_finite()).then(|| v.map(|c| (f64::from(c) / l) as f32))
}

fn vertex(m: &mut Mesh, p: [f32; 3], n: [f32; 3], c: Option<&[u8; 4]>) {
    m.positions.push(p);
    m.normals.push(n);
    if let Some(cs) = &mut m.colors {
        cs.push(c.copied().unwrap_or([255; 4]));
    }
}

/// Any direction square to `d`.
fn aside(d: [f32; 3]) -> [f32; 3] {
    let i = (0..3).min_by(|&a, &b| d[a].abs().total_cmp(&d[b].abs()));
    let mut e = [0.0; 3];
    e[i.unwrap_or(0)] = 1.0;
    unit(cross(d, e)).unwrap_or([1.0, 0.0, 0.0])
}

/// The directions of the edges of a tube along `d`.
fn edges(d: [f32; 3], sides: usize) -> Vec<[f32; 3]> {
    let u = aside(d);
    let v = cross(d, u);
    (0..sides)
        .map(|k| {
            let (s, c) = (k as f32 / sides as f32 * std::f32::consts::TAU).sin_cos();
            [0, 1, 2].map(|i| u[i] * c + v[i] * s)
        })
        .collect()
}

fn tube(m: &mut Mesh, s: &Strand, thick: f32, sides: usize) {
    // The points that lead somewhere, with the way to the next.
    let mut way: Vec<(usize, [f32; 3])> = Vec::with_capacity(s.at.len());
    let mut last = 0;
    for i in 1..s.at.len() {
        if let Some(d) = unit(sub(s.at[i], s.at[last])) {
            way.push((last, d));
            last = i;
        }
    }
    let Some(&(_, first)) = way.first() else {
        return;
    };
    let n = sides as u32;
    let ring = |m: &mut Mesh, i: usize, off: &[[f32; 3]]| {
        let from = m.positions.len() as u32;
        let r = s.radii.get(i).map_or(thick, |r| r.max(thick * 0.35));
        for o in off {
            vertex(
                m,
                along(s.at[i], *o, r),
                unit(*o).unwrap_or(*o),
                s.colors.get(i),
            );
        }
        from
    };
    let cap = |m: &mut Mesh, at: u32, end: bool| {
        for k in 1..n - 1 {
            let (a, b) = if end { (k, k + 1) } else { (k + 1, k) };
            m.indices.extend_from_slice(&[at, at + a, at + b]);
        }
    };
    let mut off = edges(first, sides);
    let mut from = ring(m, way[0].0, &off);
    cap(m, from, false);
    for (k, &(_, d)) in way.iter().enumerate() {
        let ahead = way.get(k + 1);
        // The plane the two pieces meet in, unless they nearly turn back.
        let meet = ahead
            .and_then(|&(_, e)| unit(along(d, e, 1.0)))
            .filter(|t| dot(d, *t) > SHARP);
        let here = ahead.map_or(last, |a| a.0);
        let to = match meet {
            Some(t) => {
                let k = 1.0 / dot(d, t);
                off.iter_mut()
                    .for_each(|o| *o = along(*o, d, -dot(*o, t) * k));
                ring(m, here, &off)
            }
            None => ring(m, here, &off),
        };
        for a in 0..n {
            let b = (a + 1) % n;
            m.indices
                .extend_from_slice(&[from + a, from + b, to + b, from + a, to + b, to + a]);
        }
        match (ahead, meet) {
            (Some(&(_, e)), Some(_)) => {
                // The same edges, square to the new way.
                for o in &mut off {
                    let flat = along(*o, e, -dot(*o, e));
                    *o = unit(flat).unwrap_or(*o);
                }
                from = to;
            }
            (Some(&(_, e)), None) => {
                cap(m, to, true);
                off = edges(e, sides);
                from = ring(m, here, &off);
                cap(m, from, false);
            }
            (None, _) => cap(m, to, true),
        }
    }
}

/// What a point is drawn as: the more there are, the plainer.
struct Ball {
    at: &'static [[f32; 3]],
    faces: &'static [[u8; 3]],
}

impl Ball {
    fn of(points: usize) -> Ball {
        const A: f32 = 0.525_731_1;
        const B: f32 = 0.850_650_8;
        const T: f32 = 0.577_350_26;
        match points {
            0..50_000 => Ball {
                at: &[
                    [-A, B, 0.0],
                    [A, B, 0.0],
                    [-A, -B, 0.0],
                    [A, -B, 0.0],
                    [0.0, -A, B],
                    [0.0, A, B],
                    [0.0, -A, -B],
                    [0.0, A, -B],
                    [B, 0.0, -A],
                    [B, 0.0, A],
                    [-B, 0.0, -A],
                    [-B, 0.0, A],
                ],
                faces: &[
                    [0, 11, 5],
                    [0, 5, 1],
                    [0, 1, 7],
                    [0, 7, 10],
                    [0, 10, 11],
                    [1, 5, 9],
                    [5, 11, 4],
                    [11, 10, 2],
                    [10, 7, 6],
                    [7, 1, 8],
                    [3, 9, 4],
                    [3, 4, 2],
                    [3, 2, 6],
                    [3, 6, 8],
                    [3, 8, 9],
                    [4, 9, 5],
                    [2, 4, 11],
                    [6, 2, 10],
                    [8, 6, 7],
                    [9, 8, 1],
                ],
            },
            50_000..500_000 => Ball {
                at: &[
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [-1.0, 0.0, 0.0],
                    [0.0, -1.0, 0.0],
                    [0.0, 0.0, -1.0],
                ],
                faces: &[
                    [0, 1, 2],
                    [1, 3, 2],
                    [3, 4, 2],
                    [4, 0, 2],
                    [1, 0, 5],
                    [3, 1, 5],
                    [4, 3, 5],
                    [0, 4, 5],
                ],
            },
            _ => Ball {
                at: &[[T, T, T], [T, -T, -T], [-T, T, -T], [-T, -T, T]],
                faces: &[[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]],
            },
        }
    }

    fn put(&self, m: &mut Mesh, p: [f32; 3], r: f32, c: Option<&[u8; 4]>) {
        let from = m.positions.len() as u32;
        for n in self.at {
            vertex(m, along(p, *n, r), *n, c);
        }
        for f in self.faces {
            m.indices.extend(f.map(|i| from + u32::from(i)));
        }
    }
}
