//! What changes over time on a stage: transforms, visibility, points, faces and instances by
//! their time samples, and skeletons with their `SkelAnimation`s, blend shapes included. All
//! of it goes on together, so it is one animation.

use super::*;
use crate::bones::{MOST, Place};
use crate::hung::{Held, Hung, Net, above, leaves, placed, plant, seen};
use crate::motion::{Clip, How, Keys, Local, Part, Shape, Skin, Track};

pub(super) struct Moves {
    /// Time codes in a second.
    pace: f64,
    /// What it is said to go from and to, in time codes.
    span: Option<(f64, f64)>,
    tracks: Vec<Track>,
    left: usize,
    skels: HashMap<String, Option<Skel>>,
    /// Something changes that is not followed.
    pub still: std::cell::Cell<bool>,
}

/// A skeleton with joints in the motion.
#[derive(Clone)]
struct Skel {
    names: Rc<Vec<String>>,
    joints: Vec<u32>,
    bind: Vec<M4>,
    /// Where its animation is.
    animation: Option<String>,
}

impl Moves {
    pub fn of(root: &Layer) -> Moves {
        let num = |n: &str| root.meta(n).and_then(V::as_f64).filter(|v| v.is_finite());
        let pace = num("timeCodesPerSecond").or_else(|| num("framesPerSecond"));
        Moves {
            pace: pace.filter(|p| *p > 0.0).unwrap_or(24.0),
            span: num("startTimeCode")
                .zip(num("endTimeCode"))
                .filter(|(a, b)| a < b),
            tracks: Vec::new(),
            left: MOST,
            skels: HashMap::new(),
            still: std::cell::Cell::new(false),
        }
    }

    pub fn keep(&mut self, tracks: impl IntoIterator<Item = Track>) {
        self.tracks.extend(tracks);
    }

    pub fn seconds(&self, time: f64) -> f32 {
        (time / self.pace) as f32
    }
}

/// The value between two samples: numbers go evenly, all else stays until the next.
pub(super) fn between(all: &[(f64, V)], at: f64) -> V {
    let own = || all.iter().filter(|(_, v)| *v != V::None);
    let before = own()
        .filter(|s| s.0 <= at)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let after = own()
        .filter(|s| s.0 > at)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let (a, b) = match (before, after) {
        (Some(a), Some(b)) => (a, b),
        (Some(one), None) | (None, Some(one)) => return one.1.clone(),
        (None, None) => return V::None,
    };
    let k = (at - a.0) / (b.0 - a.0);
    if k == 0.0 {
        return a.1.clone();
    }
    match (&a.1, &b.1) {
        (V::Num(a), V::Num(b)) => V::Num(a + (b - a) * k),
        (V::Nums { data: x, arity }, V::Nums { data: y, .. }) if x.len() == y.len() => V::Nums {
            data: x.iter().zip(y).map(|(a, b)| a + (b - a) * k).collect(),
            arity: *arity,
        },
        _ => a.1.clone(),
    }
}

impl Stage<'_> {
    /// The times an attribute has different values at; none when it does not change.
    pub(super) fn times(&self, nodes: &[Node], name: &str) -> Vec<f64> {
        for n in nodes {
            let path = format!("{}.{name}", n.path);
            let Some(s) = self.layers[n.layer].specs.get(&path) else {
                continue;
            };
            if let Some(V::Samples(all)) = s.get("timeSamples") {
                if all.iter().all(|s| s.1 == V::None) {
                    continue;
                }
                if all.windows(2).all(|w| w[0].1 == w[1].1) {
                    return Vec::new();
                }
                let mut t: Vec<f64> = all.iter().map(|s| s.0).filter(|t| t.is_finite()).collect();
                t.sort_by(f64::total_cmp);
                t.dedup();
                return t;
            }
            if s.get("default").is_some_and(|v| *v != V::None) {
                return Vec::new();
            }
        }
        Vec::new()
    }

    fn any_times(&self, nodes: &[Node], names: &[&str]) -> Vec<f64> {
        let mut all: Vec<f64> = names.iter().flat_map(|n| self.times(nodes, n)).collect();
        all.sort_by(f64::total_cmp);
        all.dedup();
        all
    }

    /// Does something as the stage is at one time.
    pub(super) fn at<T>(&self, time: f64, f: impl FnOnce(&Self) -> T) -> T {
        let before = self.time.replace(Some(time));
        let out = f(self);
        self.time.set(before);
        out
    }

    /// What `nodes` stand for hangs on a joint if its place or its being there changes;
    /// `parent` is where its parent is. What it hangs on then, and where it is.
    pub(super) fn enter(
        &mut self,
        nodes: &[Node],
        parent: &M4,
        held: Held,
        hidden: Option<Vec<f64>>,
        b: &mut Builder,
    ) -> (Held, M4) {
        let (local, reset) = self.xform(nodes);
        let world = if reset { local } else { mul(parent, &local) };
        let order = self.attr(nodes, "xformOpOrder").and_then(|v| v.strs());
        let order = order.unwrap_or_default();
        let names: Vec<&str> = (order.iter())
            .map(|o| o.strip_prefix("!invert!").unwrap_or(o))
            .collect();
        let times = self.any_times(nodes, &names);
        if times.is_empty() && hidden.is_none() {
            // What resets its place does not move with those above either.
            return (if reset { None } else { held }, world);
        }
        let around = if reset { IDENTITY } else { *parent };
        let above = held.filter(|_| !reset);
        let Some((own, stands)) = plant(b, above, &affine(&around), &affine(&local)) else {
            return (held, world);
        };
        let m = b.motion.get_or_insert_default();
        if let Some(when) = hidden {
            let shown = |s: &Self| {
                let v = s.attr(nodes, "visibility");
                v.as_ref().and_then(V::as_str) != Some("invisible")
            };
            if !shown(self) {
                m.hidden.push(own);
            }
            let all = when
                .iter()
                .map(|t| (t / self.moves.pace, self.at(*t, shown)));
            let track = seen(own, all.collect::<Vec<_>>().into_iter());
            self.moves.keep([track]);
        }
        if !times.is_empty() {
            let pace = self.moves.pace;
            let seconds: Vec<f64> = times.iter().map(|t| t / pace).collect();
            let mut left = self.moves.left.saturating_sub(times.len());
            let place = |t: f64| affine(&self.at(t * pace, |s| s.xform(nodes).0));
            let tracks = placed(own, &seconds, &mut left, place);
            self.moves.left = left;
            self.moves.keep(tracks);
        }
        let a = stands.0;
        (Some((own, stands)), [a[0], a[1], a[2], IDENTITY[3]])
    }

    /// The times a prim comes and goes at.
    pub(super) fn blinks(&self, nodes: &[Node]) -> Option<Vec<f64>> {
        Some(self.times(nodes, "visibility")).filter(|t| !t.is_empty())
    }

    /// Whether a mesh needs to be held: it hangs on something, or its points move.
    pub(super) fn lively(&self, nodes: &[Node]) -> bool {
        self.held.is_some()
            || !self.times(nodes, "points").is_empty()
            || self.attr(nodes, "primvars:skel:jointIndices").is_some()
            || !self
                .targets(nodes, "skel:blendShapeTargets", "targetPaths")
                .is_empty()
    }

    /// Times at which a mesh has other faces than before.
    pub(super) fn turns_over(&self, nodes: &[Node]) -> Vec<f64> {
        let faces = ["faceVertexCounts", "faceVertexIndices"];
        if self.any_times(nodes, &faces).is_empty() {
            return Vec::new();
        }
        self.any_times(nodes, &[faces[0], faces[1], "points"])
    }

    /// A mesh whose faces change.
    pub(super) fn unfold(
        &mut self,
        path: &str,
        nodes: &[Node],
        world: &M4,
        bound: Option<&str>,
        times: &[f64],
        b: &mut Builder,
    ) -> Result<()> {
        let around = self.held;
        let seconds: Vec<f64> = times.iter().map(|t| t / self.moves.pace).collect();
        let sizes: Vec<usize> = (times.iter())
            .map(|t| {
                let v = self.at(*t, |s| s.attr(nodes, "faceVertexIndices"));
                v.as_ref().and_then(V::nums).map_or(0, |v| v.len())
            })
            .collect();
        let make = |b: &mut Builder, i: usize, held: Held| {
            self.held = held;
            let before = self.time.replace(Some(times[i]));
            let done = self.mesh(path, nodes, world, bound, b);
            self.time.set(before);
            self.held = around;
            done
        };
        let (tracks, all) = leaves(b, around, &affine(world), &seconds, |i| sizes[i], make)?;
        self.moves.keep(tracks);
        if !all && self.moves.tracks.is_empty() {
            self.moves.still.set(true);
        }
        Ok(())
    }

    /// Holds a mesh just made: on what it hangs on, by its skeleton, with its shapes, and its
    /// points as they change.
    pub(super) fn hold(
        &mut self,
        path: &str,
        nodes: &[Node],
        world: &M4,
        first: u32,
        net: Net<'_>,
        b: &mut Builder,
    ) {
        let Some(hung) = b.hang(self.held, &affine(world), first) else {
            return;
        };
        let changing = !self
            .any_times(nodes, &["faceVertexCounts", "faceVertexIndices"])
            .is_empty();
        let times = self.times(nodes, "points");
        if !times.is_empty() && !changing {
            let picks = b.room(times.len(), hung.size());
            let points: Vec<Option<Vec<[f32; 3]>>> = (picks.iter())
                .map(|k| self.at(times[*k], |s| s.points(nodes)))
                .collect();
            let made = b.flip(&hung, net, picks.len(), |i| points[i].clone());
            match made.filter(|_| !picks.is_empty()) {
                Some(from) => self.moves.keep([Track::Frames {
                    joint: hung.joint,
                    times: picks
                        .iter()
                        .map(|k| self.moves.seconds(times[*k]))
                        .collect(),
                    frames: (from..from + picks.len() as u32).collect(),
                    blend: true,
                }]),
                None => self.moves.still.set(true),
            }
        }
        let Some(skeleton) = self.above_target(path, "skel:skeleton") else {
            return;
        };
        let Some(skel) = self.skeleton(&skeleton, b) else {
            return;
        };
        self.skin(nodes, &skel, &hung, net, b);
        self.shapes(nodes, &skel, &hung, net, b);
    }

    fn points(&self, nodes: &[Node]) -> Option<Vec<[f32; 3]>> {
        let v = self.attr(nodes, "points")?;
        let d = v.nums()?;
        let own = d.as_chunks::<3>().0;
        Some(own.iter().map(|p| p.map(|v| v as f32)).collect())
    }

    /// The first target of a relationship that is passed on from a prim to those in it.
    fn above_target(&mut self, path: &str, name: &str) -> Option<String> {
        let mut at = path;
        loop {
            let nodes = self.prim(at);
            if let Some(t) = self.targets(&nodes, name, "targetPaths").into_iter().next() {
                return Some(t);
            }
            if at == "/" {
                return None;
            }
            at = parent_path(at);
        }
    }

    fn matrices(&self, nodes: &[Node], name: &str) -> Vec<M4> {
        let v = self.attr(nodes, name);
        let v = v.as_ref().and_then(V::nums).unwrap_or_default();
        v.as_chunks::<16>().0.iter().map(turned).collect()
    }

    fn skeleton(&mut self, path: &str, b: &mut Builder) -> Option<Skel> {
        if let Some(s) = self.moves.skels.get(path) {
            return s.clone();
        }
        let made = self.plant(path, b);
        self.moves.skels.insert(path.to_owned(), made.clone());
        made
    }

    fn plant(&mut self, path: &str, b: &mut Builder) -> Option<Skel> {
        // Where it is, with what is above it.
        let mut way = vec![path.to_owned()];
        while way.last().is_some_and(|p| parent_path(p) != "/") {
            let up = parent_path(way.last()?).to_owned();
            way.push(up);
        }
        let (mut held, mut world): (Held, M4) = (None, IDENTITY);
        for p in way.iter().rev() {
            let nodes = self.prim(p);
            (held, world) = self.enter(&nodes, &world, held, None, b);
        }
        let nodes = self.prim(path);
        let names = self.attr(&nodes, "joints").and_then(|v| v.strs())?;
        let bind = self.matrices(&nodes, "bindTransforms");
        if names.is_empty() || bind.len() < names.len() {
            return None;
        }
        let mut rest = self.matrices(&nodes, "restTransforms");
        let index: HashMap<&str, usize> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        let parent = |i: usize| {
            let (up, _) = names[i].rsplit_once('/')?;
            index.get(up).copied().filter(|p| *p != i)
        };
        if rest.len() < names.len() {
            let own = |i: usize| match parent(i) {
                Some(p) => mul(&invert(&bind[p]), &bind[i]),
                None => bind[i],
            };
            rest = (0..names.len()).map(own).collect();
        }
        let (up, around) = above(held, &affine(&world))?;
        let root = b
            .motion
            .get_or_insert_default()
            .joint(up, Local::Whole(around));
        // Parents first: a path is longer than that of its parent.
        let mut order: Vec<usize> = (0..names.len()).collect();
        order.sort_by_key(|i| names[*i].len());
        let mut joints = vec![root; names.len()];
        for i in order {
            let up = parent(i).map_or(root, |p| joints[p]);
            let m = b.motion.get_or_insert_default();
            joints[i] = m.joint(Some(up), Local::Whole(affine(&rest[i])));
        }
        let animation = self.above_target(path, "skel:animationSource");
        if let Some(a) = &animation {
            let a = self.prim(a);
            self.dance(&a, &index, &joints, b);
        }
        Some(Skel {
            names: Rc::new(names),
            joints,
            bind,
            animation,
        })
    }

    /// The tracks of a `SkelAnimation`; the joints stand as it starts.
    fn dance(&mut self, a: &[Node], index: &HashMap<&str, usize>, joints: &[u32], b: &mut Builder) {
        let names = self
            .attr(a, "joints")
            .and_then(|v| v.strs())
            .unwrap_or_default();
        let parts = [
            ("translations", 3, Part::Move),
            ("rotations", 4, Part::Turn),
            ("scales", 3, Part::Size),
        ];
        for (what, width, part) in parts {
            let mut times = self.times(a, what);
            let still = times.is_empty();
            if still {
                times.push(0.0);
            }
            let each: Vec<Vec<f64>> = (times.iter())
                .map(|t| {
                    let of = |s: &Self| s.attr(a, what);
                    let v = if still { of(self) } else { self.at(*t, of) };
                    v.as_ref()
                        .and_then(V::nums)
                        .unwrap_or_default()
                        .into_owned()
                })
                .collect();
            for (k, name) in names.iter().enumerate() {
                let Some(joint) = index.get(name.as_str()).map(|i| joints[*i]) else {
                    continue;
                };
                let run = k * width..(k + 1) * width;
                if each.iter().any(|v| v.len() < run.end) || self.moves.left < times.len() {
                    continue;
                }
                let one = |v: &Vec<f64>| -> Vec<f32> {
                    let v = &v[run.clone()];
                    // Written with w first.
                    let v = if width == 4 {
                        vec![v[1], v[2], v[3], v[0]]
                    } else {
                        v.to_vec()
                    };
                    v.iter().map(|v| *v as f32).collect()
                };
                let j = &mut b.motion.get_or_insert_default().joints[joint as usize];
                let mut p = Place::of(&j.rest.affine());
                match (part, &one(&each[0])[..]) {
                    (Part::Move, &[x, y, z]) => p.at = [x, y, z],
                    (Part::Size, &[x, y, z]) => p.size = [x, y, z],
                    (_, &[x, y, z, w]) => p.turn = [x, y, z, w],
                    _ => {}
                }
                j.rest = p.local();
                if still {
                    continue;
                }
                self.moves.left -= times.len();
                let keys = Keys {
                    times: times.iter().map(|t| (t / self.moves.pace) as f32).collect(),
                    values: each.iter().flat_map(one).collect(),
                    width,
                    how: How::Line,
                };
                self.moves.keep([Track::Part { joint, part, keys }]);
            }
        }
    }

    fn skin(&mut self, nodes: &[Node], skel: &Skel, hung: &Hung, net: Net<'_>, b: &mut Builder) {
        let list = |name: &str| -> Vec<f64> {
            let v = self.attr(nodes, name);
            v.as_ref()
                .and_then(V::nums)
                .unwrap_or_default()
                .into_owned()
        };
        let (which, much) = (
            list("primvars:skel:jointIndices"),
            list("primvars:skel:jointWeights"),
        );
        let points = net.mesh.positions.len();
        if which.is_empty() || which.len() != much.len() || points == 0 {
            return;
        }
        let said = self.prop_field(nodes, "primvars:skel:jointIndices", "interpolation");
        let one = said.as_ref().and_then(V::as_str) == Some("constant");
        let each = if one {
            which.len()
        } else {
            which.len() / points
        };
        if each == 0 {
            return;
        }
        // Its own order of joints, when it has one.
        let own = self.attr(nodes, "skel:joints").and_then(|v| v.strs());
        let map = |i: f64| -> Option<u32> {
            let i = i as usize;
            let k = match &own {
                Some(own) => skel.names.iter().position(|n| Some(n) == own.get(i))?,
                None => i,
            };
            (k < skel.joints.len()).then_some(k as u32)
        };
        let names: HashMap<u32, Option<u32>> =
            (which.iter()).map(|i| (*i as u32, map(*i))).collect();
        let row = |p: usize| -> Vec<(u32, f32)> {
            let at = if one { 0 } else { p * each };
            let both = which[at..at + each].iter().zip(&much[at..at + each]);
            let live = both.filter(|(_, w)| **w > 0.0);
            live.filter_map(|(i, w)| Some((names.get(&(*i as u32)).copied()??, *w as f32)))
                .collect()
        };
        let links: Vec<Vec<(u32, f32)>> = (0..points).map(row).collect();
        let place = self.matrices(nodes, "primvars:skel:geomBindTransform");
        let place = place.first().copied().unwrap_or(IDENTITY);
        let m = b.motion.get_or_insert_default();
        m.skins.push(Skin {
            joints: skel.joints.clone(),
            inverse: (skel.bind.iter())
                .map(|m| affine(&mul(&invert(m), &place)))
                .collect(),
        });
        let n = m.skins.len() as u32 - 1;
        b.pull(hung, n, net, &links);
    }

    fn shapes(&mut self, nodes: &[Node], skel: &Skel, hung: &Hung, net: Net<'_>, b: &mut Builder) {
        let names = self.attr(nodes, "skel:blendShapes").and_then(|v| v.strs());
        let names = names.unwrap_or_default();
        let targets = self.targets(nodes, "skel:blendShapeTargets", "targetPaths");
        let Some(animation) = &skel.animation else {
            return;
        };
        if names.is_empty() || targets.is_empty() {
            return;
        }
        let points = net.mesh.positions.len();
        let mut shapes = Vec::new();
        for t in targets.iter().take(names.len()) {
            let own = self.prim(t);
            let list = |name: &str| -> Vec<f64> {
                let v = self.attr(&own, name);
                v.as_ref()
                    .and_then(V::nums)
                    .unwrap_or_default()
                    .into_owned()
            };
            let off = list("offsets");
            let which = list("pointIndices");
            let mut all = vec![[0f32; 3]; points];
            for (i, o) in off.as_chunks::<3>().0.iter().enumerate() {
                let at = which.get(i).map_or(i, |i| *i as usize);
                if let Some(p) = all
                    .get_mut(at)
                    .filter(|_| which.is_empty() || i < which.len())
                {
                    *p = o.map(|v| v as f32);
                }
            }
            let all = hung.spread(net, &all).unwrap_or_default();
            shapes.push(Shape::of(&all, None));
        }
        let a = self.prim(animation);
        let order = self
            .attr(&a, "blendShapes")
            .and_then(|v| v.strs())
            .unwrap_or_default();
        let place: Vec<Option<usize>> = names
            .iter()
            .map(|n| order.iter().position(|o| o == n))
            .collect();
        let row = |s: &Self| -> Vec<f32> {
            let v = s.attr(&a, "blendShapeWeights");
            let v = v.as_ref().and_then(V::nums).unwrap_or_default();
            let of = |p: &Option<usize>| p.and_then(|p| v.get(p)).map_or(0.0, |v| *v as f32);
            place.iter().take(shapes.len()).map(of).collect()
        };
        let rest = row(self);
        let times = self.times(&a, "blendShapeWeights");
        let width = shapes.len();
        if !times.is_empty() {
            let keys = Keys {
                times: times.iter().map(|t| (t / self.moves.pace) as f32).collect(),
                values: times.iter().flat_map(|t| self.at(*t, row)).collect(),
                width,
                how: How::Line,
            };
            let joint = hung.joint;
            self.moves.keep([Track::Shapes { joint, keys }]);
        }
        let shapes = std::sync::Arc::new(shapes);
        let pieces = b.motion.iter_mut().flat_map(|m| &mut m.pieces);
        for p in pieces.filter(|p| p.joint == hung.joint) {
            p.shapes = shapes.clone();
            p.weights = rest.clone();
        }
    }

    /// Where the instances of a `PointInstancer` are, one joint for each when they move.
    pub(super) fn swarm(
        &mut self,
        nodes: &[Node],
        count: usize,
        world: &M4,
        place: impl Fn(&Self) -> Vec<M4>,
        b: &mut Builder,
    ) -> Option<Vec<u32>> {
        let times = self.any_times(nodes, &["positions", "orientations", "scales"]);
        if times.is_empty() {
            return None;
        }
        let all = count.saturating_mul(times.len());
        if all > self.moves.left || !self.times(nodes, "protoIndices").is_empty() {
            self.moves.still.set(true);
            return None;
        }
        self.moves.left -= all;
        let (up, around) = above(self.held, &affine(world))?;
        let root = b
            .motion
            .get_or_insert_default()
            .joint(up, Local::Whole(around));
        let rest = place(self);
        let m = b.motion.get_or_insert_default();
        let joints: Vec<u32> = (rest.iter().take(count))
            .map(|r| m.joint(Some(root), Local::Whole(affine(r))))
            .collect();
        let each: Vec<Vec<Place>> = (times.iter())
            .map(|t| {
                let of = |m: Option<&M4>| Place::of(&affine(m.unwrap_or(&IDENTITY)));
                let all = self.at(*t, &place);
                (0..count).map(|i| of(all.get(i))).collect()
            })
            .collect();
        let when: Vec<f32> = times.iter().map(|t| (t / self.moves.pace) as f32).collect();
        for (i, joint) in joints.iter().enumerate() {
            let mut put = |part, width, of: &dyn Fn(&Place) -> Vec<f32>| {
                let keys = Keys {
                    times: when.clone(),
                    values: each.iter().flat_map(|e| of(&e[i])).collect(),
                    width,
                    how: How::Line,
                };
                let joint = *joint;
                self.moves.keep([Track::Part { joint, part, keys }]);
            };
            put(Part::Move, 3, &|p| p.at.to_vec());
            put(Part::Turn, 4, &|p| p.turn.to_vec());
            put(Part::Size, 3, &|p| p.size.to_vec());
        }
        Some(joints)
    }

    /// Hands over what was collected.
    pub(super) fn done(&mut self, b: &mut Builder) {
        let tracks = std::mem::take(&mut self.moves.tracks);
        b.animated |= !tracks.is_empty() || self.moves.still.get();
        if self.moves.still.get() && !tracks.is_empty() {
            b.note(crate::PARTLY);
        }
        if tracks.is_empty() {
            return;
        }
        let mut clip = Clip::new("", tracks);
        if let Some((a, z)) = self.moves.span {
            let (a, z) = ((a / self.moves.pace) as f32, (z / self.moves.pace) as f32);
            // Where nothing moves in that time, it is not to be believed.
            if a < clip.end && z > clip.start {
                (clip.start, clip.end) = (a, z);
            }
        }
        if let Some(m) = &mut b.motion {
            m.clips.push(clip);
        }
    }
}

/// A matrix as it is stored: for row vectors, the transpose of ours.
fn turned(d: &[f64; 16]) -> M4 {
    [0, 1, 2, 3].map(|r| [0, 1, 2, 3].map(|c| d[c * 4 + r]))
}
