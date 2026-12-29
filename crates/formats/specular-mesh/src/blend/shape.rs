//! One mesh of a Blender file. How it is held changed three times: triangles and quads
//! (until 2.62), polygons over arrays of structures (until 3.4), and named columns of numbers
//! since.

use std::collections::HashMap;

use super::file::View;
use crate::builder::{cross, sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Edge {
    pub ends: [u32; 2],
    pub sharp: bool,
    pub crease: f32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Shape {
    pub at: Vec<[f32; 3]>,
    pub counts: Vec<u32>,
    pub corners: Vec<u32>,
    /// The material slot of each face.
    pub slots: Vec<u16>,
    /// Faces that are smooth.
    pub round: Vec<bool>,
    /// For each corner, or none.
    pub uvs: Vec<[f32; 2]>,
    pub colours: Vec<[u8; 4]>,
    /// Only those that are sharp or have a crease.
    pub edges: Vec<Edge>,
    /// Edges between faces that turn more than this are sharp (radians).
    pub angle: Option<f32>,
    /// The groups each point belongs to, and how much; or none.
    pub weights: Vec<Vec<(u16, f32)>>,
}

const POINT: usize = 0;
const EDGE: usize = 1;
const FACE: usize = 2;
const CORNER: usize = 3;

const MOVE: i64 = 0;
const GROUPS: i64 = 2;
const LINE: i64 = 3;
const MTFACE: i64 = 5;
const WHOLE: i64 = 11;
const LOOP_UV: i64 = 16;
const BYTES: i64 = 17;
const POLY: i64 = 25;
const LOOP: i64 = 26;
const CREASE: i64 = 30;
const REAL: i64 = 10;
const PAIR: i64 = 46;
const COLOUR: i64 = 47;
const THREE: i64 = 48;
const TWO: i64 = 49;
const TRUTH: i64 = 50;

/// A named column of numbers.
struct Layer<'a> {
    kind: i64,
    name: String,
    active: bool,
    data: &'a [u8],
    /// One value for all.
    single: bool,
}

/// The columns of a part of the mesh: its points, edges, faces or corners.
fn layers<'a>(m: &View<'_, 'a>, part: usize) -> Vec<Layer<'a>> {
    let names = [
        "vdata|vert_data",
        "edata|edge_data",
        "pdata|face_data",
        "ldata|corner_data",
    ];
    let mut out = columns(m, names[part]);
    let store = m.own("attribute_storage");
    for a in store.map(|s| s.each("dna_attributes")).unwrap_or_default() {
        if a.int("domain") != part as i64 {
            continue;
        }
        let kinds = [
            TRUTH, 45, -1, WHOLE, PAIR, REAL, TWO, THREE, -1, BYTES, COLOUR,
        ];
        let kind = kinds.get(a.int("data_type") as usize).copied();
        let array = a.to("data");
        let single = a.int("storage_type") == 1 || array.is_some_and(|d| d.int("is_single") != 0);
        let name = a.raw("name").unwrap_or_default();
        let name = name.split(|c| *c == 0).next().unwrap_or_default();
        out.push(Layer {
            kind: kind.unwrap_or(-1),
            name: String::from_utf8_lossy(name).into_owned(),
            active: false,
            data: array.and_then(|d| d.raw("data")).unwrap_or_default(),
            single,
        });
    }
    out
}

fn columns<'a>(m: &View<'_, 'a>, name: &str) -> Vec<Layer<'a>> {
    let own = m.own(name).map(|d| d.each("layers")).unwrap_or_default();
    let mut out: Vec<Layer<'a>> = Vec::new();
    let mut active = HashMap::new();
    for l in own {
        let kind = l.int("type");
        // The first of a kind says which of them is the active one.
        let (chosen, met) = active.entry(kind).or_insert((l.int("active"), 0));
        out.push(Layer {
            kind,
            name: l.word("name"),
            active: chosen == met,
            data: l.raw("data").unwrap_or_default(),
            single: false,
        });
        *met += 1;
    }
    out
}

/// Structures of one kind in bare memory.
struct Rows<'a, 'f> {
    f: &'f super::file::File<'a>,
    b: &'a [u8],
    step: usize,
}

impl<'a, 'f> Rows<'a, 'f> {
    fn of(m: &View<'f, 'a>, field: &str, layer: Option<&Layer<'a>>, name: &str) -> Option<Self> {
        let b = m.raw(field).or(layer.map(|l| l.data))?;
        let f = m.file();
        let step = f.size(name)?;
        (step > 0 && !b.is_empty()).then_some(Rows { f, b, step })
    }

    fn rows(&self) -> impl Iterator<Item = &'a [u8]> {
        self.b.chunks_exact(self.step)
    }
}

pub(super) struct Reader<'f, 'a> {
    pub m: View<'f, 'a>,
}

impl<'f, 'a> Reader<'f, 'a> {
    pub fn shape(&self) -> Shape {
        let m = &self.m;
        let points = layers(m, POINT);
        let mut s = Shape {
            at: self.points(&points),
            ..Shape::default()
        };
        self.shape_keys(&mut s.at);
        self.faces(&mut s);
        if s.counts.is_empty() {
            self.old_faces(&mut s);
        }
        s.slots.resize(s.counts.len(), 0);
        s.round.resize(s.counts.len(), true);
        self.edges(&mut s);
        // "Auto smooth", until 4.1.
        if m.int("flag") & (1 << 5) != 0 && m.has("smoothresh") {
            let v = m.num("smoothresh") as f32;
            let real = m.is_real("smoothresh");
            s.angle = Some(if real { v } else { v.to_radians() });
        }
        self.weights(&mut s, &points);
        s
    }

    fn threes(&self, b: &[u8]) -> Vec<[f32; 3]> {
        let f = self.m.file();
        let rows = b.as_chunks::<12>().0.iter();
        rows.map(|r| [0, 4, 8].map(|k| f.real(r, k))).collect()
    }

    fn points(&self, layers: &[Layer<'a>]) -> Vec<[f32; 3]> {
        let m = &self.m;
        let n = m.int("totvert|verts_num").max(0) as usize;
        let named = layers.iter().find(|l| l.name == "position");
        let mut out = match named.filter(|l| l.kind == THREE) {
            Some(l) => self.threes(l.data),
            None => {
                let old = layers.iter().find(|l| l.kind == MOVE);
                let rows = Rows::of(m, "mvert", old, "MVert");
                let at = m.file().place("MVert", "co|co_legacy").map_or(0, |p| p.1);
                let Some(rows) = rows else {
                    return Vec::new();
                };
                rows.rows()
                    .map(|r| [0, 4, 8].map(|k| rows.f.real(r, at + k)))
                    .collect()
            }
        };
        out.truncate(n);
        out
    }

    /// The shapes mixed into the mesh, as much as each is turned up.
    fn shape_keys(&self, at: &mut [[f32; 3]]) {
        let Some(key) = self.m.to("key") else { return };
        // Not those that follow each other in time.
        if key.int("type") != 1 {
            return;
        }
        let blocks = key.list("block");
        let read = |k: &View<'f, 'a>| {
            let own = self.threes(k.raw("data").unwrap_or_default());
            (own.len() == at.len()).then_some(own)
        };
        let all: Vec<Option<Vec<[f32; 3]>>> = blocks.iter().map(read).collect();
        let Some(Some(base)) = all.first() else {
            return;
        };
        let mut out = base.clone();
        for (k, own) in blocks.iter().zip(&all).skip(1) {
            let by = k.num("curval") as f32;
            // Switched off.
            if by == 0.0 || k.int("flag") & 1 != 0 {
                continue;
            }
            let from = all.get(k.int("relative").max(0) as usize);
            let (Some(own), Some(Some(from))) = (own, from) else {
                continue;
            };
            for ((o, a), b) in out.iter_mut().zip(own).zip(from) {
                *o = [0, 1, 2].map(|i| o[i] + (a[i] - b[i]) * by);
            }
        }
        at.copy_from_slice(&out);
    }

    fn faces(&self, s: &mut Shape) {
        let m = &self.m;
        let f = m.file();
        let (polys, loops) = (layers(m, FACE), layers(m, CORNER));
        let ints = |b: &[u8]| -> Vec<u32> {
            let rows = b.as_chunks::<4>().0.iter();
            rows.map(|r| f.int(r, 0)).collect()
        };
        // The point of each corner.
        let all: Vec<u32> = match loops.iter().find(|l| l.name == ".corner_vert") {
            Some(l) => ints(l.data),
            None => {
                let old = loops.iter().find(|l| l.kind == LOOP);
                let at = f.place("MLoop", "v").map_or(0, |p| p.1);
                let rows = Rows::of(m, "mloop", old, "MLoop");
                let own = rows.map(|r| r.rows().map(|l| f.int(l, at)).collect());
                own.unwrap_or_default()
            }
        };
        let points = s.at.len() as u32;
        let mut from: Vec<usize> = Vec::new();
        let mut kept: Vec<usize> = Vec::new();
        let mut face = |s: &mut Shape, i: usize, a: usize, n: usize| {
            let own = all.get(a..a.saturating_add(n)).filter(|o| o.len() > 2);
            let Some(own) = own.filter(|o| o.iter().all(|v| *v < points)) else {
                return;
            };
            s.corners.extend(own);
            s.counts.push(n as u32);
            from.push(a);
            kept.push(i);
        };
        let old = polys.iter().find(|l| l.kind == POLY);
        if let Some(rows) = Rows::of(m, "mpoly", old, "MPoly") {
            let at = |n: &str| f.place("MPoly", n).map(|p| p.1);
            let (a, n) = (at("loopstart"), at("totloop"));
            let (slot, flag) = (at("mat_nr|mat_nr_legacy"), at("flag|flag_legacy"));
            for (i, r) in rows.rows().enumerate() {
                let get = |at: Option<usize>| at.map_or(0, |at| f.int(r, at) as usize);
                let faces = s.counts.len();
                face(s, i, get(a), get(n));
                if s.counts.len() > faces {
                    let own = slot.and_then(|at| r.get(at..at + 2));
                    s.slots.push(own.map_or(0, |b| f.short(b, 0)));
                    s.round.push(flag.is_none_or(|at| r[at] & 1 != 0));
                }
            }
        } else {
            let starts = m.raw("poly_offset_indices|face_offset_indices");
            let starts = ints(starts.unwrap_or_default());
            for (i, w) in starts.windows(2).enumerate() {
                face(s, i, w[0] as usize, w[1].saturating_sub(w[0]) as usize);
            }
        }
        // Since 3.4 or so these are columns of their own.
        if let Some(l) = polys.iter().find(|l| l.name == "material_index") {
            let own = ints(l.data);
            let slot = |i: &usize| own.get(if l.single { 0 } else { *i }).copied();
            s.slots = kept.iter().map(|i| slot(i).unwrap_or(0) as u16).collect();
        }
        let flat = polys.iter().find(|l| l.name == "sharp_face");
        if let Some(l) = flat {
            let flat = |i: &usize| l.data.get(if l.single { 0 } else { *i });
            s.round = kept.iter().map(|i| flat(i) != Some(&1)).collect();
        }
        // Texture coordinates: the active ones.
        let wanted = |names: &str| {
            let own = m.raw(names).unwrap_or_default();
            let own = own.split(|c| *c == 0).next().unwrap_or_default();
            String::from_utf8_lossy(own).into_owned()
        };
        let chosen = wanted("default_uv_map_name|active_uv_map_name|default_uv_map_attribute");
        let best = |kinds: &[i64], name: &str| {
            let mut all = loops
                .iter()
                .filter(|l| kinds.contains(&l.kind) && !l.name.starts_with('.'));
            let named = all.clone().find(|l| !name.is_empty() && l.name == name);
            let active = || all.clone().find(|l| l.active);
            named.or_else(active).or_else(|| all.next())
        };
        let step = f.place("MLoopUV", "uv").unwrap_or((12, 0));
        if let Some(l) = best(&[LOOP_UV, TWO], &chosen) {
            let (step, at) = if l.kind == TWO { (8, 0) } else { step };
            let uv = |c: usize| {
                let r = l.data.get(c * step..(c + 1) * step)?;
                Some([f.real(r, at), 1.0 - f.real(r, at + 4)])
            };
            s.uvs = corners(&from, &s.counts, uv);
        }
        let chosen = wanted("default_color_attribute|active_color_attribute");
        if let Some(l) = best(&[BYTES, COLOUR], &chosen) {
            s.colours = corners(&from, &s.counts, |c| colour(f, l, c));
        } else {
            let points = layers(m, POINT);
            let own = points.iter().find(|l| [BYTES, COLOUR].contains(&l.kind));
            if let Some(l) = own.filter(|l| !l.name.starts_with('.')) {
                let own = s.corners.iter().map(|v| colour(f, l, *v as usize));
                s.colours = own.map(|c| c.unwrap_or([255; 4])).collect();
            }
        }
    }

    /// Triangles and quads.
    fn old_faces(&self, s: &mut Shape) {
        let m = &self.m;
        let f = m.file();
        let Some(rows) = Rows::of(m, "mface", None, "MFace") else {
            return;
        };
        let at = |n: &str| f.place("MFace", n).map_or(0, |p| p.1);
        let ends = ["v1", "v2", "v3", "v4"].map(at);
        let (slot, flag) = (at("mat_nr"), at("flag"));
        let points = s.at.len() as u32;
        let uvs = columns(m, "fdata|fdata_legacy");
        let uvs = uvs.iter().find(|l| l.kind == MTFACE && l.active);
        let uvs = m.raw("mtface").or(uvs.map(|l| l.data)).unwrap_or_default();
        let (step, uv) = f.place("MTFace", "uv").unwrap_or((0, 0));
        let n = m.int("totface|totface_legacy").max(0) as usize;
        for (i, r) in rows.rows().take(n).enumerate() {
            let v = ends.map(|at| f.int(r, at));
            let n = if v[3] == 0 { 3 } else { 4 };
            if v[..n].iter().any(|v| *v >= points) {
                continue;
            }
            s.corners.extend(&v[..n]);
            s.counts.push(n as u32);
            s.slots.push(u16::from(r[slot]));
            s.round.push(r[flag] & 1 != 0);
            if step > 0 && !uvs.is_empty() {
                let own = uvs.get(i * step + uv..i * step + uv + 32);
                for k in 0..n {
                    let get = |at: usize| own.map_or(0.0, |o| f.real(o, k * 8 + at));
                    s.uvs.push([get(0), 1.0 - get(4)]);
                }
            }
        }
    }

    fn edges(&self, s: &mut Shape) {
        let m = &self.m;
        let f = m.file();
        let all = layers(m, EDGE);
        let points = s.at.len() as u32;
        let named = |n: &str| all.iter().find(|l| l.name == n);
        let creases = named("crease_edge").or(all.iter().find(|l| l.kind == CREASE));
        let sharp = named("sharp_edge");
        let apart = |i: usize| -> (Option<bool>, Option<f32>) {
            let at = |l: &Layer<'_>| if l.single { 0 } else { i };
            let crease = creases.and_then(|l| Some((l, l.data.get(at(l) * 4..at(l) * 4 + 4)?)));
            (
                sharp.map(|l| l.data.get(at(l)) == Some(&1)),
                crease.map(|c| f.real(c.1, 0)),
            )
        };
        let mut edge = |i: usize, ends: [u32; 2], sharp: bool, crease: f32| {
            let own = apart(i);
            let e = Edge {
                ends,
                sharp: own.0.unwrap_or(sharp),
                crease: own.1.unwrap_or(crease),
            };
            if (e.sharp || e.crease > 0.0) && ends.iter().all(|v| *v < points) {
                s.edges.push(e);
            }
        };
        if let Some(l) = named(".edge_verts") {
            if sharp.is_some() || creases.is_some() {
                for (i, r) in l.data.as_chunks::<8>().0.iter().enumerate() {
                    edge(i, [f.int(r, 0), f.int(r, 4)], false, 0.0);
                }
            }
            return;
        }
        let old = all.iter().find(|l| l.kind == LINE);
        let Some(rows) = Rows::of(m, "medge", old, "MEdge") else {
            return;
        };
        let at = |n: &str| f.place("MEdge", n).map(|p| p.1);
        let (Some(a), Some(b)) = (at("v1"), at("v2")) else {
            return;
        };
        let (flag, crease) = (at("flag|flag_legacy"), at("crease|crease_legacy"));
        for (i, r) in rows.rows().enumerate() {
            let sharp = flag.is_some_and(|at| f.short(r, at) & (1 << 9) != 0);
            let crease = crease.map_or(0.0, |at| f32::from(r[at]) / 255.0);
            edge(i, [f.int(r, a), f.int(r, b)], sharp, crease);
        }
    }

    fn weights(&self, s: &mut Shape, points: &[Layer<'a>]) {
        let m = &self.m;
        let own = m.each("dvert");
        // The column holds the same structures.
        let own = match own.is_empty() {
            false => own,
            true => {
                let vdata = m.own("vdata|vert_data").map(|d| d.each("layers"));
                let vdata = vdata.unwrap_or_default();
                let at = points.iter().position(|l| l.kind == GROUPS);
                at.and_then(|i| vdata.get(i))
                    .map(|l| l.each("data"))
                    .unwrap_or_default()
            }
        };
        if own.len() < s.at.len() {
            return;
        }
        s.weights = own
            .iter()
            .take(s.at.len())
            .map(|v| {
                let n = v.int("totweight").max(0) as usize;
                let all = v.each("dw");
                let all = all.iter().take(n);
                all.map(|w| (w.int("def_nr") as u16, w.num("weight") as f32))
                    .collect()
            })
            .collect();
    }
}

/// What each corner of the faces kept has.
fn corners<T: Default>(from: &[usize], counts: &[u32], get: impl Fn(usize) -> Option<T>) -> Vec<T> {
    let mut out = Vec::new();
    for (a, n) in from.iter().zip(counts) {
        out.extend((*a..a + *n as usize).map(|c| get(c).unwrap_or_default()));
    }
    out
}

fn colour(f: &super::file::File<'_>, l: &Layer<'_>, i: usize) -> Option<[u8; 4]> {
    let i = if l.single { 0 } else { i };
    if l.kind == BYTES {
        return l.data.get(i * 4..i * 4 + 4)?.try_into().ok();
    }
    let r = l.data.get(i * 16..i * 16 + 16)?;
    let own = [0, 4, 8].map(|k| crate::builder::linear_to_srgb8(f.real(r, k)));
    let a = (f.real(r, 12).clamp(0.0, 1.0) * 255.0) as u8;
    Some([own[0], own[1], own[2], a])
}

impl Shape {
    /// The corners of each face.
    pub fn runs(&self) -> impl Iterator<Item = std::ops::Range<usize>> {
        let mut at = 0;
        self.counts.iter().map(move |n| {
            at += *n as usize;
            at - *n as usize..at
        })
    }

    /// The direction each face looks, as long as twice its area.
    pub fn facing(&self) -> Vec<[f32; 3]> {
        self.runs()
            .map(|r| {
                let own = &self.corners[r];
                let p = |i: usize| self.at[own[i] as usize];
                let mut sum = [0.0; 3];
                for i in 2..own.len() {
                    let n = cross(sub(p(i - 1), p(0)), sub(p(i), p(0)));
                    sum = [0, 1, 2].map(|k| sum[k] + n[k]);
                }
                sum
            })
            .collect()
    }

    /// Corners that share a normal have the same number; `None`: all at a point do.
    pub fn keys(&self) -> Option<Vec<u32>> {
        let plain = self.angle.is_none() && !self.edges.iter().any(|e| e.sharp);
        if plain && self.round.iter().all(|r| *r) {
            return None;
        }
        let mut of: Vec<u32> = (0..self.corners.len() as u32).collect();
        if self.round.iter().all(|r| !r) {
            for r in self.runs() {
                let first = r.start as u32;
                of[r].fill(first);
            }
            return Some(of);
        }
        fn root(of: &mut [u32], mut i: u32) -> u32 {
            while of[i as usize] != i {
                of[i as usize] = of[of[i as usize] as usize];
                i = of[i as usize];
            }
            i
        }
        let pair = |a: u32, b: u32| (a.min(b), a.max(b));
        let sharp = self.edges.iter().filter(|e| e.sharp);
        let sharp: std::collections::HashSet<(u32, u32)> =
            sharp.map(|e| pair(e.ends[0], e.ends[1])).collect();
        let facing = self.facing();
        let unit = |n: [f32; 3]| {
            let l = n.iter().map(|c| c * c).sum::<f32>().sqrt();
            n.map(|c| if l > 0.0 { c / l } else { 0.0 })
        };
        let least = self.angle.map(f32::cos);
        // Who has met this edge: the face, and its corners at both ends.
        let mut met: HashMap<(u32, u32), (usize, [u32; 2])> = HashMap::new();
        for (face, r) in self.runs().enumerate() {
            if !self.round[face] {
                continue;
            }
            for c in r.clone() {
                let d = if c + 1 == r.end { r.start } else { c + 1 };
                let (a, b) = (self.corners[c], self.corners[d]);
                if sharp.contains(&pair(a, b)) {
                    continue;
                }
                let ends = if a < b { [c, d] } else { [d, c] }.map(|c| c as u32);
                let Some((other, theirs)) = met.get(&pair(a, b)) else {
                    met.insert(pair(a, b), (face, ends));
                    continue;
                };
                let (m, n) = (unit(facing[face]), unit(facing[*other]));
                let turn: f32 = (0..3).map(|k| m[k] * n[k]).sum();
                if least.is_some_and(|l| turn < l - 1e-5) {
                    continue;
                }
                for (x, y) in ends.into_iter().zip(*theirs) {
                    let (x, y) = (root(&mut of, x), root(&mut of, y));
                    of[x.max(y) as usize] = x.min(y);
                }
            }
        }
        Some((0..of.len() as u32).map(|i| root(&mut of, i)).collect())
    }
}
