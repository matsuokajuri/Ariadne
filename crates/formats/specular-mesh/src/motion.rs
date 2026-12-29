//! What moves in a model: joints with their tracks, surfaces held by one joint or by several
//! (skins), shapes blended into each other (morph targets) and vertices given frame by frame.
//! A reader collects it beside the model at rest; [`Motion::pose`] gives the positions and
//! normals at any time of a clip.

use std::collections::HashMap;
use std::sync::Arc;

use rayon::prelude::*;

use crate::builder::{Affine, Builder, apply3, bounds_of, cross, sub};
use crate::{Bounds, Mesh};

/// Vertices of all frames together, at most: a quarter of a gigabyte.
pub(crate) const MOST_FLIPPED: usize = 10_000_000;

/// The animations in a list of named frames (`run1`, `run2`, `pain101`, `pain102`, …), each
/// with its first frame and how many it has.
pub(crate) fn named_frames(names: &[String]) -> Vec<(String, usize, usize)> {
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    let mut last: Option<(&str, u64)> = None;
    for (i, n) in names.iter().enumerate() {
        let n = n.trim();
        let word = n.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &n[word.len()..];
        let number = digits.parse::<u64>().unwrap_or(0);
        if last.is_some_and(|(w, k)| w == word && k + 1 == number)
            && let Some(c) = out.last_mut()
        {
            c.2 += 1;
        } else {
            // Of three digits the first counts the animations of that name.
            let name = &n[..word.len() + digits.len().saturating_sub(2)];
            let name = name.trim_end_matches(['_', '-', ' ', '.']);
            out.push((name.to_owned(), i, 1));
        }
        last = Some((word, number));
    }
    out.retain(|c| c.2 > 1);
    if 2 * out.iter().map(|c| c.2).sum::<usize>() < names.len() {
        // They are named after something else.
        out = vec![(String::new(), 0, names.len())];
    }
    out
}

/// One animation of a model.
#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    /// When its first and last keys are, in seconds.
    pub start: f32,
    pub end: f32,
    pub(crate) tracks: Vec<Track>,
}

impl Clip {
    pub(crate) fn new(name: impl Into<String>, tracks: Vec<Track>) -> Clip {
        let ends = tracks.iter().filter_map(Track::span);
        let (start, end) = ends.fold((f32::INFINITY, 0.0f32), |(a, b), (c, d)| {
            (a.min(c), b.max(d))
        });
        Clip {
            name: name.into(),
            start: if start.is_finite() { start } else { 0.0 },
            end,
            tracks,
        }
    }

    /// A stretch of a longer animation: its tracks start at zero with it.
    pub(crate) fn of(name: impl Into<String>, length: f32, tracks: Vec<Track>) -> Clip {
        Clip {
            name: name.into(),
            start: 0.0,
            end: length,
            tracks,
        }
    }

    /// Seconds from the first key to the last.
    pub fn length(&self) -> f32 {
        (self.end - self.start).max(0.0)
    }
}

/// How values between two keys are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    Step,
    Line,
    /// Hermite splines: every key has an incoming tangent, a value and an outgoing tangent.
    Cubic,
}

/// Values of `width` numbers at `times` (seconds, rising).
#[derive(Clone, Debug)]
pub(crate) struct Keys {
    pub times: Vec<f32>,
    pub values: Vec<f32>,
    pub width: usize,
    pub how: How,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Move,
    /// A quaternion, x y z w.
    Turn,
    Size,
}

#[derive(Clone, Debug)]
pub(crate) enum Track {
    /// One part of a joint's own transform.
    Part { joint: u32, part: Part, keys: Keys },
    /// A joint's own transform at even times from zero on, row by row.
    Baked {
        joint: u32,
        rate: f32,
        at: Vec<[f32; 12]>,
    },
    /// How much of each of its shapes a piece takes.
    Shapes { joint: u32, keys: Keys },
    /// Whether what hangs on a joint is there at all: not where the one value is below a half.
    Seen { joint: u32, keys: Keys },
    /// The vertices of a piece: indices into [`Motion::frames`] at `times`.
    Frames {
        joint: u32,
        times: Vec<f32>,
        frames: Vec<u32>,
        /// Moves evenly from one to the next.
        blend: bool,
    },
}

/// A joint's transform within its parent.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Local {
    Whole(Affine),
    Parts {
        t: [f64; 3],
        /// x y z w
        r: [f64; 4],
        s: [f64; 3],
    },
}

impl Local {
    pub fn affine(&self) -> Affine {
        let (t, r, s) = match self {
            Local::Whole(a) => return *a,
            Local::Parts { t, r, s } => (t, r, s),
        };
        let l = r.iter().map(|v| v * v).sum::<f64>().sqrt();
        let [x, y, z, w] = match l > 0.0 && l.is_finite() {
            true => r.map(|v| v / l),
            false => [0.0, 0.0, 0.0, 1.0],
        };
        let m = [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - z * w),
                2.0 * (x * z + y * w),
            ],
            [
                2.0 * (x * y + z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - x * w),
            ],
            [
                2.0 * (x * z - y * w),
                2.0 * (y * z + x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ];
        Affine([0, 1, 2].map(|i| [m[i][0] * s[0], m[i][1] * s[1], m[i][2] * s[2], t[i]]))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Joint {
    /// Before this one in the list.
    pub parent: Option<u32>,
    pub rest: Local,
}

/// Which joints pull at a surface, and where each was when it was attached.
#[derive(Clone, Debug, Default)]
pub(crate) struct Skin {
    pub joints: Vec<u32>,
    pub inverse: Vec<Affine>,
}

#[derive(Clone, Debug)]
pub(crate) enum Hold {
    Joint(u32),
    /// Vertex `i` follows the joints `links[starts[i]..starts[i + 1]]` of the skin, each with
    /// its weight.
    Skin {
        skin: u32,
        starts: Vec<u32>,
        links: Vec<(u32, f32)>,
    },
}

impl Hold {
    /// From weights as they stand in a file: they need not add up to one.
    pub fn skin(skin: u32, vertices: impl Iterator<Item = Vec<(u32, f32)>>) -> Hold {
        let mut starts = vec![0];
        let mut links = Vec::new();
        for v in vertices {
            let sum: f32 = v.iter().map(|l| l.1.max(0.0)).sum();
            if sum > 0.0 && sum.is_finite() {
                let own = v.into_iter().filter(|l| l.1 > 0.0);
                links.extend(own.map(|(j, w)| (j, w / sum)));
            }
            starts.push(links.len() as u32);
        }
        Hold::Skin {
            skin,
            starts,
            links,
        }
    }
}

/// Where vertices go for one shape: only those that move.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shape {
    pub at: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
    /// As many, or none.
    pub normals: Vec<[f32; 3]>,
}

impl Shape {
    /// From the differences of all vertices.
    pub fn of(positions: &[[f32; 3]], normals: Option<&[[f32; 3]]>) -> Shape {
        let normals = normals.filter(|n| n.len() == positions.len());
        let mut s = Shape::default();
        for (i, p) in positions.iter().enumerate() {
            let n = normals.map(|n| n[i]);
            if *p == [0.0; 3] && n.is_none_or(|n| n == [0.0; 3]) {
                continue;
            }
            s.at.push(i as u32);
            s.positions.push(*p);
            s.normals.extend(n);
        }
        s
    }

    /// The same for vertices made out of those this speaks of: `from[i]` is the one vertex
    /// `i` was made from.
    pub fn through(&self, from: &[u32]) -> Shape {
        let own: HashMap<u32, usize> = self.at.iter().enumerate().map(|(k, v)| (*v, k)).collect();
        let mut s = Shape::default();
        for (i, v) in from.iter().enumerate() {
            if let Some(&k) = own.get(v) {
                s.at.push(i as u32);
                s.positions.push(self.positions[k]);
                s.normals.extend(self.normals.get(k));
            }
        }
        s
    }
}

/// Vertices next to each other in the model that are held the same way.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    /// The first of them in the model.
    pub first: usize,
    /// As the file has them.
    pub positions: Arc<Vec<[f32; 3]>>,
    /// Empty where the file has none: worked out from the triangles.
    pub normals: Arc<Vec<[f32; 3]>>,
    pub hold: Hold,
    pub shapes: Arc<Vec<Shape>>,
    /// How much of each shape without an animation.
    pub weights: Vec<f32>,
    /// Whose [`Track::Shapes`], [`Track::Seen`] and [`Track::Frames`] apply.
    pub joint: u32,
}

/// All vertices of a piece at one moment.
#[derive(Clone, Debug, Default)]
pub(crate) struct Frame {
    pub positions: Vec<[f32; 3]>,
    /// As many, or none.
    pub normals: Vec<[f32; 3]>,
}

/// See the module's documentation.
#[derive(Clone, Debug, Default)]
pub struct Motion {
    pub clips: Vec<Clip>,
    pub(crate) joints: Vec<Joint>,
    pub(crate) skins: Vec<Skin>,
    /// In the order of their vertices, none over another.
    pub(crate) pieces: Vec<Piece>,
    pub(crate) frames: Vec<Frame>,
    /// Joints with nothing to see on them unless a [`Track::Seen`] says so.
    pub(crate) hidden: Vec<u32>,
    /// Taken off every position (see [`crate::builder::Near`]).
    pub(crate) shift: [f64; 3],
}

impl Motion {
    /// Adds a joint; its number.
    pub(crate) fn joint(&mut self, parent: Option<u32>, rest: Local) -> u32 {
        let n = self.joints.len() as u32;
        self.joints.push(Joint {
            parent: parent.filter(|p| *p < n),
            rest,
        });
        n
    }

    /// Where a joint is at rest.
    pub(crate) fn rest(&self, joint: u32) -> Option<Affine> {
        let mut at = self.joints.get(joint as usize)?;
        let mut w = at.rest.affine();
        while let Some(p) = at.parent {
            at = self.joints.get(p as usize)?;
            w = at.rest.affine().then_after(&w);
        }
        Some(w)
    }

    /// Bytes held.
    pub(crate) fn bytes(&self) -> usize {
        let keys = |k: &Keys| (k.times.len() + k.values.len()) * 4;
        let track = |t: &Track| match t {
            Track::Part { keys: k, .. }
            | Track::Shapes { keys: k, .. }
            | Track::Seen { keys: k, .. } => keys(k),
            Track::Baked { at, .. } => at.len() * 48,
            Track::Frames { times, frames, .. } => (times.len() + frames.len()) * 4,
        };
        let shape = |s: &Shape| s.at.len() * 16 + s.normals.len() * 12;
        let piece = |p: &Piece| {
            let hold = match &p.hold {
                Hold::Joint(_) => 0,
                Hold::Skin { starts, links, .. } => starts.len() * 4 + links.len() * 8,
            };
            (p.positions.len() + p.normals.len()) * 12
                + hold
                + p.shapes.iter().map(shape).sum::<usize>()
        };
        let frame = |f: &Frame| (f.positions.len() + f.normals.len()) * 12;
        self.clips
            .iter()
            .flat_map(|c| &c.tracks)
            .map(track)
            .sum::<usize>()
            + self.pieces.iter().map(piece).sum::<usize>()
            + self.frames.iter().map(frame).sum::<usize>()
            + self.joints.len() * size_of::<Joint>()
            + self
                .skins
                .iter()
                .map(|s| s.joints.len() * 100)
                .sum::<usize>()
    }

    /// Whether anything changes over time.
    pub(crate) fn moves(&self) -> bool {
        self.clips.iter().any(|c| c.length() > 0.0) && !self.pieces.is_empty()
    }

    /// Drops what does not hold together: numbers of joints, skins or vertices that are not
    /// there, clips without a length.
    pub(crate) fn tidy(&mut self, vertices: usize) {
        let joints = self.joints.len() as u32;
        for s in &mut self.skins {
            s.joints.truncate(s.inverse.len());
            for j in &mut s.joints {
                *j = (*j).min(joints.saturating_sub(1));
            }
        }
        self.pieces.sort_by_key(|p| p.first);
        let mut end = 0;
        let skins = &self.skins;
        self.pieces.retain(|p| {
            let n = p.positions.len();
            let held = match &p.hold {
                Hold::Joint(j) => *j < joints,
                Hold::Skin {
                    skin,
                    starts,
                    links,
                } => skins.get(*skin as usize).is_some_and(|s| {
                    starts.len() == n + 1
                        && starts.is_sorted()
                        && starts.last() == Some(&(links.len() as u32))
                        && links.iter().all(|l| (l.0 as usize) < s.joints.len())
                }),
            };
            let shapes = |s: &Shape| {
                s.positions.len() == s.at.len()
                    && (s.normals.is_empty() || s.normals.len() == s.at.len())
                    && s.at.iter().all(|i| (*i as usize) < n)
            };
            let ok = held
                && p.first >= end
                && p.first + n <= vertices
                && (p.normals.is_empty() || p.normals.len() == n)
                && p.shapes.iter().all(shapes);
            if ok {
                end = p.first + n;
            }
            ok
        });
        self.clips.retain(|c| c.length() > 0.0);
    }

    /// Works out the normals of the pieces that have none, from the triangles between their
    /// vertices; vertices with the same `key` share one.
    pub(crate) fn fill_normals(&mut self, indices: &[u32], keys: Option<&[u32]>, all: usize) {
        if self.pieces.iter().all(|p| !p.normals.is_empty()) {
            return;
        }
        let mut own = vec![[f32::NAN; 3]; all];
        for p in self.pieces.iter().filter(|p| p.normals.is_empty()) {
            own[p.first..p.first + p.positions.len()].copy_from_slice(&p.positions);
        }
        let slot = |i: usize| keys.and_then(|k| k.get(i)).map_or(i, |k| *k as usize);
        let slots = keys.map_or(all, |k| {
            k.iter()
                .map(|k| *k as usize + 1)
                .max()
                .unwrap_or(0)
                .max(all)
        });
        let mut sum = vec![[0f32; 3]; slots];
        for t in indices.chunks_exact(3) {
            let at = [t[0], t[1], t[2]].map(|i| i as usize);
            if at.iter().any(|i| *i >= all || own[*i][0].is_nan()) {
                continue;
            }
            let [a, b, c] = at.map(|i| own[i]);
            let n = cross(sub(b, a), sub(c, a));
            for i in at {
                let s = &mut sum[slot(i)];
                *s = [0, 1, 2].map(|k| s[k] + n[k]);
            }
        }
        let rest = self.worlds(None, 0.0);
        for p in self.pieces.iter_mut().filter(|p| p.normals.is_empty()) {
            // The triangles of a mirrored piece have been turned round already.
            let back = match &p.hold {
                Hold::Joint(j) => rest[*j as usize].det() < 0.0,
                Hold::Skin { .. } => false,
            };
            let of = |i: usize| {
                let n = sum[slot(p.first + i)];
                if back { n.map(|v| -v) } else { n }
            };
            p.normals = Arc::new((0..p.positions.len()).map(of).collect());
        }
    }

    /// Works out the normals of the frames that have none, the way those of their pieces at
    /// rest are shared.
    pub(crate) fn fill_frames(&mut self, indices: &[u32], keys: Option<&[u32]>) {
        let mut own: Vec<Vec<u32>> = vec![Vec::new(); self.pieces.len()];
        let mut taken = vec![false; self.frames.len()];
        for t in self.clips.iter().flat_map(|c| &c.tracks) {
            let Track::Frames { joint, frames, .. } = t else {
                continue;
            };
            let Some(i) = self.pieces.iter().position(|p| p.joint == *joint) else {
                continue;
            };
            let n = self.pieces[i].positions.len();
            for f in frames {
                let bare = |f: &Frame| f.normals.is_empty() && f.positions.len() == n;
                if self.frames.get(*f as usize).is_some_and(bare)
                    && !std::mem::replace(&mut taken[*f as usize], true)
                {
                    own[i].push(*f);
                }
            }
        }
        let rest = self.worlds(None, 0.0);
        for (p, own) in self.pieces.iter().zip(own) {
            if own.is_empty() {
                continue;
            }
            let (first, n) = (p.first, p.positions.len());
            let mut slots: HashMap<(u32, [i32; 3]), u32> = HashMap::new();
            let slot = |i: usize| {
                let key = keys.and_then(|k| k.get(first + i)).map_or(i as u32, |k| *k);
                let normal = unit(p.normals.get(i).copied().unwrap_or_default());
                let next = slots.len() as u32;
                *slots
                    .entry((key, normal.map(|c| (c * 1000.0).round() as i32)))
                    .or_insert(next)
            };
            let slot: Vec<u32> = (0..n).map(slot).collect();
            let inside = |t: &[u32]| {
                let at = [t[0], t[1], t[2]].map(|i| (i as usize).wrapping_sub(first));
                at.iter().all(|i| *i < n).then_some(at)
            };
            let faces: Vec<[usize; 3]> = indices.chunks_exact(3).filter_map(inside).collect();
            let back = match &p.hold {
                Hold::Joint(j) => rest.get(*j as usize).is_some_and(|w| w.det() < 0.0),
                Hold::Skin { .. } => false,
            };
            let frames = &self.frames;
            let made: Vec<(u32, Vec<[f32; 3]>)> = own
                .into_par_iter()
                .map(|f| {
                    let at = &frames[f as usize].positions;
                    let mut sum = vec![[0f32; 3]; slots.len()];
                    for t in &faces {
                        let [a, b, c] = t.map(|i| at[i]);
                        let n = cross(sub(b, a), sub(c, a));
                        let n = if back { n.map(|v| -v) } else { n };
                        for i in t {
                            let s = &mut sum[slot[*i] as usize];
                            *s = [0, 1, 2].map(|k| s[k] + n[k]);
                        }
                    }
                    (f, slot.iter().map(|s| unit(sum[*s as usize])).collect())
                })
                .collect();
            for (f, n) in made {
                self.frames[f as usize].normals = n;
            }
        }
    }

    /// Where every joint is, `at` seconds into the file's own time.
    fn worlds(&self, clip: Option<&Clip>, at: f32) -> Vec<Affine> {
        let mut own: Vec<Local> = self.joints.iter().map(|j| j.rest).collect();
        for t in clip.iter().flat_map(|c| &c.tracks) {
            match t {
                Track::Part { joint, part, keys } => {
                    let Some(j) = own.get_mut(*joint as usize) else {
                        continue;
                    };
                    if let Local::Whole(m) = j {
                        *j = parts_of(m);
                    }
                    let Local::Parts { t, r, s } = j else {
                        continue;
                    };
                    let mut v = [0f32; 4];
                    let n = if *part == Part::Turn { 4 } else { 3 };
                    if keys.width != n || !keys.read(at, *part == Part::Turn, &mut v[..n]) {
                        continue;
                    }
                    let v = v.map(f64::from);
                    match part {
                        Part::Move => *t = [v[0], v[1], v[2]],
                        Part::Turn => *r = v,
                        Part::Size => *s = [v[0], v[1], v[2]],
                    }
                }
                Track::Baked { joint, rate, at: m } => {
                    let (Some(j), Some(last)) =
                        (own.get_mut(*joint as usize), m.len().checked_sub(1))
                    else {
                        continue;
                    };
                    let f = (at * rate).clamp(0.0, last as f32);
                    let i = (f as usize).min(last);
                    let (a, b) = (&m[i], &m[(i + 1).min(last)]);
                    let k = f64::from(f - i as f32);
                    let mix = |n: usize| f64::from(a[n]) + (f64::from(b[n]) - f64::from(a[n])) * k;
                    *j = Local::Whole(Affine(
                        [0, 1, 2].map(|r| [0, 1, 2, 3].map(|c| mix(r * 4 + c))),
                    ));
                }
                Track::Shapes { .. } | Track::Seen { .. } | Track::Frames { .. } => {}
            }
        }
        let mut out: Vec<Affine> = Vec::with_capacity(own.len());
        for (j, l) in self.joints.iter().zip(&own) {
            let a = l.affine();
            out.push(match j.parent {
                Some(p) => out[p as usize].then_after(&a),
                None => a,
            });
        }
        out
    }

    /// Puts the model as it is `time` seconds into clip number `clip`, or as it rests.
    /// Vertices that no part of this holds stay as they are, and so do the normals of what
    /// has none. `normals` may be left empty.
    pub fn pose(
        &self,
        clip: Option<usize>,
        time: f32,
        positions: &mut [[f32; 3]],
        normals: &mut [[f32; 3]],
    ) {
        let clip = clip.and_then(|c| self.clips.get(c));
        let at = clip.map_or(0.0, |c| c.start + time.clamp(0.0, c.length()));
        let worlds = self.worlds(clip, at);
        let skins: Vec<Vec<Pull>> = self
            .skins
            .iter()
            .map(|s| {
                let both = s.joints.iter().zip(&s.inverse);
                both.map(|(j, i)| {
                    let w = worlds.get(*j as usize).unwrap_or(&Affine::IDENTITY);
                    Pull::new(&w.then_after(i), self.shift)
                })
                .collect()
            })
            .collect();
        let mut shapes: Vec<Option<Vec<f32>>> = vec![None; self.pieces.len()];
        let mut frames: Vec<Option<(u32, u32, f32)>> = vec![None; self.pieces.len()];
        let mut seen = vec![true; self.joints.len()];
        for j in &self.hidden {
            if let Some(s) = seen.get_mut(*j as usize) {
                *s = false;
            }
        }
        let of = |joint: u32| {
            let all = self.pieces.iter().enumerate();
            all.filter(move |(_, p)| p.joint == joint).map(|(i, _)| i)
        };
        for t in clip.iter().flat_map(|c| &c.tracks) {
            match t {
                Track::Shapes { joint, keys } => {
                    let mut v = vec![0.0; keys.width];
                    if !keys.read(at, false, &mut v) {
                        continue;
                    }
                    for i in of(*joint).filter(|i| !self.pieces[*i].shapes.is_empty()) {
                        shapes[i] = Some(v.clone());
                    }
                }
                Track::Seen { joint, keys } => {
                    let mut v = [1.0];
                    if keys.width == 1
                        && keys.read(at, false, &mut v)
                        && let Some(s) = seen.get_mut(*joint as usize)
                    {
                        *s = v[0] >= 0.5;
                    }
                }
                Track::Frames {
                    joint,
                    times,
                    frames: list,
                    blend,
                } => {
                    let (i, k) = place(times, at);
                    let n = |i: usize| list.get(i.min(list.len().saturating_sub(1))).copied();
                    if let (Some(a), Some(b)) = (n(i), n(i + 1)) {
                        let f = Some((a, b, if *blend { k } else { 0.0 }));
                        of(*joint).for_each(|i| frames[i] = f);
                    }
                }
                Track::Part { .. } | Track::Baked { .. } => {}
            }
        }
        for (i, j) in self.joints.iter().enumerate() {
            seen[i] &= j.parent.is_none_or(|p| seen[p as usize]);
        }
        // Cut the arrays up between the pieces.
        let mut work = Vec::with_capacity(self.pieces.len());
        let bare = normals.is_empty();
        let (mut left, mut turned, mut at) = (&mut *positions, normals, 0);
        for (i, p) in self.pieces.iter().enumerate() {
            let n = p.positions.len();
            let room = match bare {
                true => left.len(),
                false => left.len().min(turned.len()),
            };
            if p.first < at || p.first - at + n > room {
                break;
            }
            let (_, rest) = left.split_at_mut(p.first - at);
            let (own, rest) = rest.split_at_mut(n);
            left = rest;
            let (skip, count) = if bare { (0, 0) } else { (p.first - at, n) };
            let (_, rest) = turned.split_at_mut(skip);
            let (own_n, rest) = rest.split_at_mut(count);
            turned = rest;
            at = p.first + n;
            work.push((i, p, own, own_n));
        }
        // What is not seen has no need of a place.
        let there = |p: &&Piece| seen.get(p.joint as usize) != Some(&false);
        let work = work.into_par_iter().filter(|w| there(&w.1));
        work.for_each(|(i, p, to, to_n)| {
            let weights = shapes[i].as_deref().unwrap_or(&p.weights);
            let moved = self.own(p, weights, frames[i]);
            let (from, from_n) = match &moved {
                Some((a, b)) => (&a[..], &b[..]),
                None => (&p.positions[..], &p.normals[..]),
            };
            match &p.hold {
                Hold::Joint(j) => {
                    let w = worlds.get(*j as usize).unwrap_or(&Affine::IDENTITY);
                    let shifted = |v: [f32; 3]| {
                        let v = w.exact(v.map(f64::from));
                        [0, 1, 2].map(|k| (v[k] - self.shift[k]) as f32)
                    };
                    let nm = w.normals();
                    to.par_iter_mut()
                        .with_min_len(4096)
                        .zip(from)
                        .for_each(|(t, f)| *t = shifted(*f));
                    to_n.par_iter_mut()
                        .with_min_len(4096)
                        .zip(from_n)
                        .for_each(|(t, f)| *t = apply3(&nm, *f));
                }
                Hold::Skin {
                    skin,
                    starts,
                    links,
                } => {
                    let Some(pulls) = skins.get(*skin as usize) else {
                        return;
                    };
                    let of = |i: usize| &links[starts[i] as usize..starts[i + 1] as usize];
                    let still =
                        |v: [f32; 3]| [0, 1, 2].map(|k| (f64::from(v[k]) - self.shift[k]) as f32);
                    to.par_iter_mut()
                        .with_min_len(4096)
                        .enumerate()
                        .for_each(|(i, t)| {
                            let own = of(i);
                            *t = match own.is_empty() {
                                true => still(from[i]),
                                false => Pull::mixed(pulls, own, |p| &p.whole).at(from[i]),
                            };
                        });
                    to_n.par_iter_mut()
                        .with_min_len(4096)
                        .enumerate()
                        .take(from_n.len())
                        .for_each(|(i, t)| {
                            let own = of(i);
                            *t = match own.is_empty() {
                                true => from_n[i],
                                false => unit(Pull::mixed(pulls, own, |p| &p.normal).at(from_n[i])),
                            };
                        });
                }
            }
        });
        // Triangles without a size are not drawn. They go where something is, so that they do
        // not make the model larger.
        if self.pieces.iter().all(|p| there(&p)) {
            return;
        }
        let free = self.pieces.first().filter(|p| p.first > 0).map(|_| 0);
        let shown = self.pieces.iter().find(there).map(|p| p.first).or(free);
        for p in self.pieces.iter().filter(|p| !there(p)) {
            let to = shown.unwrap_or(p.first);
            if let Some(to) = positions.get(to).copied() {
                let n = p.positions.len();
                positions
                    .iter_mut()
                    .skip(p.first)
                    .take(n)
                    .for_each(|p| *p = to);
            }
        }
    }

    /// Joints that stand where they are at rest, and one skin of them all; what they pull at
    /// is where it is in the model at rest.
    pub(crate) fn rig(joints: Vec<Joint>) -> Motion {
        let mut m = Motion {
            joints,
            ..Motion::default()
        };
        let rest = m.worlds(None, 0.0);
        m.skins.push(Skin {
            joints: (0..rest.len() as u32).collect(),
            inverse: rest
                .iter()
                .map(|w| w.inverse().unwrap_or(Affine::IDENTITY))
                .collect(),
        });
        m
    }

    /// The vertices from `first` on, frame by frame; the joint whose [`Track::Frames`] says
    /// when each is shown, and the number of the first. None when they are too many.
    pub(crate) fn flip(b: &mut Builder, first: u32, frames: Vec<Frame>) -> Option<(u32, u32)> {
        let rest = frames.first()?.clone();
        let m = b.motion.get_or_insert_default();
        let all = m.frames.iter().chain(&frames).map(|f| f.positions.len());
        if all.sum::<usize>() > MOST_FLIPPED {
            return None;
        }
        let from = m.frames.len() as u32;
        m.frames.extend(frames);
        let joint = m.joint(None, Local::Whole(Affine::IDENTITY));
        b.follow(
            first,
            rest.positions,
            rest.normals,
            joint,
            Hold::Joint(joint),
        );
        Some((joint, from))
    }

    /// A piece's vertices in its own frame, if they are not as they rest.
    #[allow(clippy::type_complexity)]
    fn own(
        &self,
        p: &Piece,
        weights: &[f32],
        frame: Option<(u32, u32, f32)>,
    ) -> Option<(Vec<[f32; 3]>, Vec<[f32; 3]>)> {
        let n = p.positions.len();
        let mut out = match frame {
            Some((a, b, k)) => {
                let (a, b) = (self.frames.get(a as usize)?, self.frames.get(b as usize)?);
                if a.positions.len() != n || b.positions.len() != n {
                    return None;
                }
                let mix = |a: &[[f32; 3]], b: &[[f32; 3]]| -> Vec<[f32; 3]> {
                    if k == 0.0 || a.len() != b.len() {
                        return a.to_vec();
                    }
                    let one = |(a, b): (&[f32; 3], &[f32; 3])| {
                        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k)
                    };
                    a.iter().zip(b).map(one).collect()
                };
                let normals = match a.normals.len() == n {
                    true => mix(&a.normals, &b.normals),
                    false => p.normals.to_vec(),
                };
                Some((mix(&a.positions, &b.positions), normals))
            }
            None => None,
        };
        for (s, w) in p.shapes.iter().zip(weights) {
            if *w == 0.0 || !w.is_finite() {
                continue;
            }
            let (at, normals) =
                out.get_or_insert_with(|| (p.positions.to_vec(), p.normals.to_vec()));
            let add = |to: &mut [f32; 3], d: &[f32; 3]| {
                *to = [0, 1, 2].map(|k| to[k] + d[k] * w);
            };
            for (i, d) in s.at.iter().zip(&s.positions) {
                add(&mut at[*i as usize], d);
            }
            if !normals.is_empty() {
                for (i, d) in s.at.iter().zip(&s.normals) {
                    add(&mut normals[*i as usize], d);
                }
            }
        }
        out
    }

    /// The box a model with these vertices stays in during a clip, by `steps` looks at it.
    pub fn reach(&self, clip: usize, steps: usize, positions: &[[f32; 3]]) -> Bounds {
        let mut out = Bounds::EMPTY;
        let Some(c) = self.clips.get(clip) else {
            return out;
        };
        let mut at = positions.to_vec();
        let steps = steps.max(2);
        for i in 0..steps {
            let t = c.length() * i as f32 / (steps - 1) as f32;
            self.pose(Some(clip), t, &mut at, &mut []);
            for p in at.iter().filter(|p| p.iter().all(|v| v.is_finite())) {
                out.add(*p);
            }
        }
        out
    }
}

impl Mesh {
    /// Moves to `time` seconds into animation `clip`, or back to rest.
    pub fn move_to(&mut self, clip: Option<usize>, time: f32) {
        if let Some(m) = self.motion.clone() {
            m.pose(clip, time, &mut self.positions, &mut self.normals);
            self.bounds = bounds_of(&self.positions, &self.indices);
        }
    }
}

/// A joint's pull at the vertices bound to it.
struct Pull {
    whole: Matrix,
    normal: Matrix,
}

#[derive(Clone, Copy)]
struct Matrix([[f32; 4]; 3]);

impl Matrix {
    fn at(&self, p: [f32; 3]) -> [f32; 3] {
        let m = &self.0;
        [0, 1, 2].map(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
    }
}

impl Pull {
    fn new(a: &Affine, shift: [f64; 3]) -> Pull {
        let m = &a.0;
        let n = a.normals();
        // Joints of different sizes must count alike.
        let size = n.iter().flatten().fold(0.0f64, |m, v| m.max(v.abs()));
        let k = if size > 0.0 { 1.0 / size } else { 0.0 };
        Pull {
            whole: Matrix(
                [0, 1, 2]
                    .map(|r| [m[r][0], m[r][1], m[r][2], m[r][3] - shift[r]].map(|v| v as f32)),
            ),
            normal: Matrix(
                [0, 1, 2].map(|r| [n[r][0] * k, n[r][1] * k, n[r][2] * k, 0.0].map(|v| v as f32)),
            ),
        }
    }

    fn mixed(all: &[Pull], own: &[(u32, f32)], of: impl Fn(&Pull) -> &Matrix) -> Matrix {
        let mut m = [[0f32; 4]; 3];
        for (j, w) in own {
            let o = &of(&all[*j as usize]).0;
            for (r, o) in m.iter_mut().zip(o) {
                for (v, o) in r.iter_mut().zip(o) {
                    *v += o * w;
                }
            }
        }
        Matrix(m)
    }
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 && l.is_finite() {
        v.map(|c| c / l)
    } else {
        v
    }
}

/// The key at or before `at`, and how far it is to the next, from 0 to 1.
fn place(times: &[f32], at: f32) -> (usize, f32) {
    let i = times.partition_point(|t| *t <= at);
    if i == 0 {
        return (0, 0.0);
    }
    if i >= times.len() {
        return (times.len().saturating_sub(1), 0.0);
    }
    let (a, b) = (times[i - 1], times[i]);
    let k = if b > a { (at - a) / (b - a) } else { 0.0 };
    (i - 1, k)
}

impl Keys {
    /// The values at a time; `turn`: they are quaternions. False when there are none.
    fn read(&self, at: f32, turn: bool, out: &mut [f32]) -> bool {
        let w = self.width;
        let per = if self.how == How::Cubic { 3 } else { 1 };
        let n = self.times.len();
        if n == 0 || w == 0 || out.len() != w || self.values.len() < n * w * per {
            return false;
        }
        let (i, k) = place(&self.times, at);
        // Key `i`'s tangent before, value, tangent after.
        let part = |i: usize, which: usize| {
            let first = (i * per + which) * w;
            &self.values[first..first + w]
        };
        let mid = usize::from(self.how == How::Cubic);
        let a = part(i, mid);
        if k == 0.0 || i + 1 >= n || self.how == How::Step {
            out.copy_from_slice(a);
            return true;
        }
        let b = part(i + 1, mid);
        if self.how == How::Cubic {
            let d = self.times[i + 1] - self.times[i];
            let (leave, come) = (part(i, 2), part(i + 1, 0));
            let (k2, k3) = (k * k, k * k * k);
            for (c, o) in out.iter_mut().enumerate() {
                *o = (2.0 * k3 - 3.0 * k2 + 1.0) * a[c]
                    + (k3 - 2.0 * k2 + k) * d * leave[c]
                    + (3.0 * k2 - 2.0 * k3) * b[c]
                    + (k3 - k2) * d * come[c];
            }
        } else if turn && w == 4 {
            out.copy_from_slice(&slerp(
                [a[0], a[1], a[2], a[3]],
                [b[0], b[1], b[2], b[3]],
                k,
            ));
        } else {
            for (c, o) in out.iter_mut().enumerate() {
                *o = a[c] + (b[c] - a[c]) * k;
            }
        }
        true
    }
}

/// From one turn to another the short way round.
pub(crate) fn slerp(a: [f32; 4], b: [f32; 4], k: f32) -> [f32; 4] {
    let dot: f32 = a.iter().zip(&b).map(|(a, b)| a * b).sum();
    let (b, dot) = match dot < 0.0 {
        true => (b.map(|v| -v), -dot),
        false => (b, dot),
    };
    let (p, q) = if dot > 0.9995 {
        (1.0 - k, k)
    } else {
        let angle = dot.acos();
        let s = angle.sin();
        (((1.0 - k) * angle).sin() / s, (k * angle).sin() / s)
    };
    [0, 1, 2, 3].map(|i| a[i] * p + b[i] * q)
}

/// A transform as a move, a turn and sizes; what is skewed in it is lost.
pub(crate) fn parts_of(m: &Affine) -> Local {
    let m = &m.0;
    let col = |c: usize| [m[0][c], m[1][c], m[2][c]];
    let long = |v: [f64; 3]| v.iter().map(|c| c * c).sum::<f64>().sqrt();
    let mut s = [0, 1, 2].map(|c| long(col(c)));
    if Affine(*m).det() < 0.0 {
        s[0] = -s[0];
    }
    let r = [0, 1, 2].map(|r| [0, 1, 2].map(|c| if s[c] == 0.0 { 0.0 } else { m[r][c] / s[c] }));
    Local::Parts {
        t: col(3),
        r: turn_of(&r),
        s,
    }
}

/// A rotation as a quaternion, x y z w.
pub(crate) fn turn_of(m: &[[f64; 3]; 3]) -> [f64; 4] {
    let trace = m[0][0] + m[1][1] + m[2][2];
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        return [
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
            s / 4.0,
        ];
    }
    // The largest of the diagonal goes first.
    let i = match m[0][0] >= m[1][1] {
        true if m[0][0] >= m[2][2] => 0,
        false if m[1][1] >= m[2][2] => 1,
        _ => 2,
    };
    let (j, k) = ((i + 1) % 3, (i + 2) % 3);
    let s = (1.0 + m[i][i] - m[j][j] - m[k][k]).max(0.0).sqrt() * 2.0;
    if s == 0.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let mut q = [0.0; 4];
    q[i] = s / 4.0;
    q[j] = (m[j][i] + m[i][j]) / s;
    q[k] = (m[k][i] + m[i][k]) / s;
    q[3] = (m[k][j] - m[j][k]) / s;
    q
}

impl Track {
    /// The first and last key.
    fn span(&self) -> Option<(f32, f32)> {
        let times = match self {
            Track::Part { keys, .. } | Track::Shapes { keys, .. } | Track::Seen { keys, .. } => {
                &keys.times
            }
            Track::Frames { times, .. } => times,
            Track::Baked { rate, at, .. } => {
                let last = at.len().checked_sub(1)?;
                return (*rate > 0.0).then(|| (0.0, last as f32 / rate));
            }
        };
        let (a, b) = (*times.first()?, *times.last()?);
        (a.is_finite() && b.is_finite()).then_some((a, b))
    }
}

#[cfg(test)]
mod tests;
