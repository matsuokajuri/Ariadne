//! What moves in an FBX scene: the models as joints, skins (`Cluster` deformers), blend
//! shapes and the animation stacks, or before version 7 the takes. A model's transform is
//! made of so many parts that the curves are sampled and the whole of it kept.

use std::collections::HashMap;

use super::{IDENT, M4, Node, P, euler, invert, mul, scale, translate};
use crate::builder::{Affine, Builder};
use crate::motion::{Clip, Hold, How, Keys, Local, Motion, Shape, Skin, Track};

/// Ticks of FBX time in a second.
const TICKS: f64 = 46_186_158_000.0;
/// Looks at the curves in a second.
const RATE: f64 = 30.0;
/// Matrices kept for all clips together, at most: a quarter of a gigabyte.
const MOST: usize = 5_000_000;

/// The objects of a scene and how they hang together.
pub(super) struct Links<'a> {
    pub by_id: &'a HashMap<i64, &'a Node>,
    pub parents: &'a HashMap<i64, Vec<i64>>,
    pub children: &'a HashMap<i64, Vec<(i64, Option<String>)>>,
}

impl<'a> Links<'a> {
    fn below(&self, id: i64, name: &'a str) -> impl Iterator<Item = (i64, &'a Node, Option<&str>)> {
        (self.children.get(&id).into_iter().flatten()).filter_map(move |(c, p)| {
            let n = self.by_id.get(c).filter(|n| n.name == name)?;
            Some((*c, *n, p.as_deref()))
        })
    }

    fn above(&self, id: i64, name: &str) -> Option<i64> {
        let p = self.parents.get(&id)?.iter();
        p.copied()
            .find(|p| self.by_id.get(p).is_some_and(|n| n.name == name))
    }
}

/// The parts of a model's transform around its translation, rotation and scale.
struct Own {
    t: [f64; 3],
    r: [f64; 3],
    s: [f64; 3],
    order: i64,
    /// Between translation and rotation, between rotation and scale, after the scale.
    around: [M4; 3],
}

impl Own {
    fn of(m: &Node) -> Own {
        let v = |n: &str, d: f64| m.vec3(n).unwrap_or([d; 3]);
        let order = m.prop70("RotationOrder").and_then(|p| p.first());
        let (rp, sp) = (
            translate(v("RotationPivot", 0.0)),
            translate(v("ScalingPivot", 0.0)),
        );
        let chain = |list: &[M4]| list.iter().fold(IDENT, |a, b| mul(&a, b));
        Own {
            t: v("Lcl Translation", 0.0),
            r: v("Lcl Rotation", 0.0),
            s: v("Lcl Scaling", 1.0),
            order: order.and_then(P::int).unwrap_or(0),
            around: [
                chain(&[
                    translate(v("RotationOffset", 0.0)),
                    rp,
                    euler(v("PreRotation", 0.0), 0),
                ]),
                chain(&[
                    invert(&euler(v("PostRotation", 0.0), 0)),
                    invert(&rp),
                    translate(v("ScalingOffset", 0.0)),
                    sp,
                ]),
                invert(&sp),
            ],
        }
    }

    fn at(&self, [t, r, s]: [[f64; 3]; 3]) -> M4 {
        let m = mul(&translate(t), &self.around[0]);
        let m = mul(&mul(&m, &euler(r, self.order)), &self.around[1]);
        mul(&mul(&m, &scale(s)), &self.around[2])
    }
}

fn affine(m: &M4) -> Affine {
    Affine([m[0], m[1], m[2]])
}

/// One curve: times in seconds, values and how it goes on from each key.
#[derive(Default)]
struct Curve {
    keys: Vec<(f64, f64, Way)>,
}

#[derive(Clone, Copy)]
enum Way {
    Stay,
    Line,
    /// The slopes on leaving this key and on coming to the next.
    Bend(f64, f64),
}

impl Curve {
    fn of(n: &Node) -> Option<Curve> {
        let times = n.ints("KeyTime")?;
        let values = n.floats("KeyValueFloat")?;
        let flags = n.ints("KeyAttrFlags").unwrap_or_default();
        let data = n.floats("KeyAttrDataFloat").unwrap_or_default();
        let runs = n.ints("KeyAttrRefCount").unwrap_or_default();
        // Which set of flags each key uses.
        let mut own = (0..flags.len()).flat_map(|i| {
            let n = runs.get(i).copied().unwrap_or(1).clamp(0, 1 << 28);
            std::iter::repeat_n(i, n as usize)
        });
        let keys = times.iter().zip(values.iter()).map(|(t, v)| {
            let i = own.next();
            let f = i.map_or(4, |i| flags[i]);
            let way = match f {
                f if f & 2 != 0 => Way::Stay,
                f if f & 8 != 0 => {
                    let at = |k| i.and_then(|i| data.get(i * 4 + k)).copied().unwrap_or(0.0);
                    Way::Bend(at(0), at(1))
                }
                _ => Way::Line,
            };
            (*t as f64 / TICKS, *v, way)
        });
        Curve::sound(keys.collect())
    }

    /// Before version 7: time, value, a letter for the way on and what goes with it.
    fn old(n: &Node) -> Option<Curve> {
        let p = &n.child("Key")?.props;
        let start = |i: usize| {
            let way = p.get(i + 2).and_then(P::str)?;
            let way = match way {
                "C" => Way::Stay,
                "L" => Way::Line,
                "U" => {
                    let slope = |k: usize| p.get(i + 4 + k).and_then(P::num);
                    match (slope(0), slope(1)) {
                        (Some(a), Some(b)) => Way::Bend(a, b),
                        _ => Way::Line,
                    }
                }
                _ => return None,
            };
            Some((p[i].num()? / TICKS, p[i + 1].num()?, way))
        };
        let mut keys = Vec::new();
        let mut i = 0;
        while i + 2 < p.len() {
            match start(i) {
                Some(k) => {
                    keys.push(k);
                    i += 3;
                }
                None => i += 1,
            }
        }
        Curve::sound(keys)
    }

    fn sound(mut keys: Vec<(f64, f64, Way)>) -> Option<Curve> {
        keys.retain(|k| k.0.is_finite() && k.1.is_finite());
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        (!keys.is_empty()).then_some(Curve { keys })
    }

    fn at(&self, t: f64) -> f64 {
        let i = self.keys.partition_point(|k| k.0 <= t);
        let (Some(a), Some(b)) = (
            i.checked_sub(1).and_then(|i| self.keys.get(i)),
            self.keys.get(i),
        ) else {
            // Before the first or after the last.
            return self.keys[i.min(self.keys.len() - 1)].1;
        };
        let d = b.0 - a.0;
        let k = if d > 0.0 { (t - a.0) / d } else { 0.0 };
        match a.2 {
            Way::Stay => a.1,
            Way::Line => a.1 + (b.1 - a.1) * k,
            Way::Bend(leave, come) => {
                let (k2, k3) = (k * k, k * k * k);
                (2.0 * k3 - 3.0 * k2 + 1.0) * a.1
                    + (k3 - 2.0 * k2 + k) * d * leave
                    + (3.0 * k2 - 2.0 * k3) * b.1
                    + (k3 - k2) * d * come
            }
        }
    }
}

/// Three curves for the axes of one property, with what holds where there is none.
#[derive(Default)]
struct Three {
    curves: [Option<Curve>; 3],
    rest: [Option<f64>; 3],
}

impl Three {
    fn any(&self) -> bool {
        self.curves.iter().any(Option::is_some)
    }

    fn at(&self, t: f64, rest: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|i| match &self.curves[i] {
            Some(c) => c.at(t),
            None => self.rest[i].unwrap_or(rest[i]),
        })
    }
}

/// One layer of a stack: what it does to each model's three properties, and to the
/// percentage of each blend shape channel.
#[derive(Default)]
struct Layer {
    /// Added to the layers below instead of taking their place.
    adds: bool,
    weight: f64,
    models: HashMap<i64, [Three; 3]>,
    shapes: HashMap<i64, Curve>,
}

struct Take {
    name: String,
    span: Option<(f64, f64)>,
    layers: Vec<Layer>,
}

impl Take {
    fn curves(&self) -> impl Iterator<Item = &Curve> {
        self.layers.iter().flat_map(|l| {
            let models = l.models.values().flatten();
            models
                .flat_map(|t| t.curves.iter().flatten())
                .chain(l.shapes.values())
        })
    }

    /// From when to when it goes, in seconds.
    fn when(&self) -> Option<(f64, f64)> {
        let keys = self
            .curves()
            .filter_map(|c| Some((c.keys.first()?.0, c.keys.last()?.0)));
        let (a, b) = keys.reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))?;
        let span = self.span.filter(|s| s.1 > s.0);
        let (start, end) = span.map_or((a, b), |s| (s.0, s.1.min(b.max(s.0))));
        let moves = self
            .curves()
            .any(|c| c.keys.windows(2).any(|k| (k[0].1 - k[1].1).abs() > 1e-6));
        (end > start && moves).then_some((start, end))
    }
}

/// A shape's channel: how much of it without an animation, and its steps in between, each
/// with the percentage at which it is reached.
struct Channel {
    id: i64,
    percent: f64,
    full: Vec<f64>,
}

impl Channel {
    /// How much of each of its shapes at a percentage.
    fn weights(&self, percent: f64) -> impl Iterator<Item = f32> {
        let at = self.full.iter().position(|f| percent < *f);
        let n = self.full.len();
        (0..n).map(move |i| {
            let f = self.full[i];
            let below = if i == 0 { 0.0 } else { self.full[i - 1] };
            let part = |a: f64, b: f64| if b > a { (percent - a) / (b - a) } else { 0.0 };
            (match at {
                Some(k) if k == i => part(below, f),
                Some(k) if k == i + 1 => 1.0 - part(f, self.full[k]),
                None if i + 1 == n => part(below, f),
                _ => 0.0,
            }) as f32
        })
    }
}

pub(super) struct Rig<'a> {
    links: Links<'a>,
    takes: Vec<Take>,
    motion: Motion,
    joints: HashMap<i64, u32>,
    /// Meshes with shapes: the joint, and the channels in the order of their shapes.
    shaped: Vec<(u32, Vec<Channel>)>,
}

impl<'a> Rig<'a> {
    /// None for a scene in which nothing moves and nothing has a skin or a shape.
    pub fn of(top: &[Node], objects: &Node, links: Links<'a>) -> Option<Rig<'a>> {
        let mut takes = stacks(objects, &links);
        takes.extend(old_takes(top, objects));
        takes.retain(|t| t.when().is_some());
        if takes.is_empty() && !objects.children.iter().any(|c| c.name == "Deformer") {
            return None;
        }
        Some(Rig {
            links,
            takes,
            motion: Motion::default(),
            joints: HashMap::new(),
            shaped: Vec::new(),
        })
    }

    /// The joint of a model, and of all above it.
    fn joint(&mut self, id: i64, depth: usize) -> Option<u32> {
        if let Some(j) = self.joints.get(&id) {
            return Some(*j);
        }
        let node = *self.links.by_id.get(&id).filter(|n| n.name == "Model")?;
        let above = self.links.above(id, "Model").filter(|_| depth < 128);
        let above = above.and_then(|p| self.joint(p, depth + 1));
        let own = Own::of(node);
        let rest = Local::Whole(affine(&own.at([own.t, own.r, own.s])));
        let j = self.motion.joint(above, rest);
        self.joints.insert(id, j);
        Some(j)
    }

    /// Whether a model or one above it is moved by any take.
    fn moves(&self, mut id: i64) -> bool {
        for _ in 0..128 {
            let hit = |l: &Layer| l.models.contains_key(&id);
            if self.takes.iter().flat_map(|t| &t.layers).any(hit) {
                return true;
            }
            match self.links.above(id, "Model") {
                Some(p) => id = p,
                None => return false,
            }
        }
        false
    }

    /// Has a model hold its free-form curves and surfaces, which were made at `xf`: the
    /// vertices from `first` and the lines from `from` on.
    pub fn string(&mut self, b: &mut Builder, first: u32, from: usize, model: i64, xf: &Affine) {
        if !self.moves(model) {
            return;
        }
        let Some(joint) = self.joint(model, 0) else {
            return;
        };
        b.strokes.tie(from, joint, 0, Vec::new());
        if let Some((positions, normals)) = b.within(xf, first) {
            b.follow(first, positions, normals, joint, Hold::Joint(joint));
        }
    }

    /// Hands over the vertices made from `positions` of a geometry under a model.
    pub fn hold(
        &mut self,
        b: &mut Builder,
        first: u32,
        positions: &[[f32; 3]],
        (geometry, model, placed): (i64, i64, &M4),
    ) {
        let skins = self.skins(geometry, positions.len(), model, placed);
        let (shapes, channels) = self.shapes(geometry, positions.len());
        let rest: Vec<f32> = channels.iter().flat_map(|c| c.weights(c.percent)).collect();
        let moved = |c: &Channel| {
            let mut layers = self.takes.iter().flat_map(|t| &t.layers);
            layers.any(|l| l.shapes.contains_key(&c.id))
        };
        let shaped = rest.iter().any(|w| *w != 0.0) || channels.iter().any(moved);
        if skins.is_none() && !shaped && !self.moves(model) {
            b.own = None;
            return;
        }
        let Some(above) = self.joint(model, 0) else {
            b.own = None;
            return;
        };
        let own = self.motion.joint(Some(above), Local::Whole(affine(placed)));
        let hold = |from: &[u32]| match skins {
            Some((skin, links)) => {
                let of = |v: &u32| links.get(*v as usize).cloned().unwrap_or_default();
                Hold::skin(skin, from.iter().map(of))
            }
            None => Hold::Joint(own),
        };
        let shapes = if shaped { shapes } else { Vec::new() };
        b.hold(first, positions, own, (&shapes, rest), hold);
        if shaped {
            self.shaped.push((own, channels));
        }
    }

    /// The skin of a geometry: its number, and for each vertex which joints pull at it.
    #[allow(clippy::type_complexity)]
    fn skins(
        &mut self,
        geometry: i64,
        vertices: usize,
        model: i64,
        placed: &M4,
    ) -> Option<(u32, Vec<Vec<(u32, f32)>>)> {
        let kind = |n: &Node, k: &str| n.props.get(2).and_then(P::str) == Some(k);
        let skins: Vec<i64> = (self.links.below(geometry, "Deformer"))
            .chain(self.links.below(model, "Deformer"))
            .filter(|(_, n, _)| kind(n, "Skin"))
            .map(|s| s.0)
            .collect();
        let clusters: Vec<(i64, &Node)> = (skins.iter())
            .flat_map(|s| self.links.below(*s, "Deformer"))
            .filter(|(_, n, _)| kind(n, "Cluster"))
            .map(|c| (c.0, c.1))
            .collect();
        let mut skin = Skin::default();
        let mut links: Vec<Vec<(u32, f32)>> = vec![Vec::new(); vertices];
        for (id, c) in clusters {
            let bone = self.links.below(id, "Model").next().map(|b| b.0);
            let Some(joint) = bone.and_then(|b| self.joint(b, 0)) else {
                continue;
            };
            let matrix = |n: &str| -> Option<M4> {
                let m = c.floats(n).filter(|m| m.len() == 16)?;
                let mut out = IDENT;
                for r in 0..3 {
                    for k in 0..4 {
                        out[r][k] = m[k * 4 + r];
                    }
                }
                let sound = affine(&out).det();
                (sound.is_finite() && sound != 0.0).then_some(out)
            };
            // From the mesh to the bone when they were bound.
            let Some(to) = matrix("Transform") else {
                continue;
            };
            let (Some(at), Some(w)) = (c.ints("Indexes"), c.floats("Weights")) else {
                continue;
            };
            let n = skin.joints.len() as u32;
            skin.joints.push(joint);
            skin.inverse.push(affine(&mul(&to, placed)));
            for (v, w) in at.iter().zip(w.iter()) {
                let v = usize::try_from(*v).ok().and_then(|v| links.get_mut(v));
                if let Some(v) = v.filter(|_| *w > 0.0) {
                    v.push((n, *w as f32));
                }
            }
        }
        if skin.joints.is_empty() {
            return None;
        }
        // What no bone holds stays with the mesh.
        if links.iter().any(Vec::is_empty)
            && let Some(own) = self.joint(model, 0)
        {
            let n = skin.joints.len() as u32;
            skin.joints.push(own);
            skin.inverse.push(affine(placed));
            for v in links.iter_mut().filter(|v| v.is_empty()) {
                v.push((n, 1.0));
            }
        }
        self.motion.skins.push(skin);
        Some((self.motion.skins.len() as u32 - 1, links))
    }

    fn shapes(&self, geometry: i64, vertices: usize) -> (Vec<Shape>, Vec<Channel>) {
        let mut shapes = Vec::new();
        let mut channels = Vec::new();
        for (set, _, _) in self.links.below(geometry, "Deformer") {
            for (id, c, _) in self.links.below(set, "Deformer") {
                if c.props.get(2).and_then(P::str) != Some("BlendShapeChannel") {
                    continue;
                }
                let percent = c.child("DeformPercent").and_then(|d| d.props.first());
                let own = c.prop70("DeformPercent").and_then(|p| p.first());
                let mut full = c.floats("FullWeights").unwrap_or_default().into_owned();
                let mut steps = Vec::new();
                for (_, s, _) in self.links.below(id, "Geometry") {
                    let (Some(at), Some(v)) = (s.ints("Indexes"), s.floats("Vertices")) else {
                        continue;
                    };
                    let three = |v: &[f64]| [v[0] as f32, v[1] as f32, v[2] as f32];
                    let moved: Vec<[f32; 3]> = v.chunks_exact(3).map(three).collect();
                    let turned = s.floats("Normals").unwrap_or_default();
                    let turned: Vec<[f32; 3]> = turned.chunks_exact(3).map(three).collect();
                    let sound = at.len() == moved.len()
                        && at
                            .iter()
                            .all(|i| usize::try_from(*i).is_ok_and(|i| i < vertices));
                    if sound {
                        steps.push(Shape {
                            at: at.iter().map(|i| *i as u32).collect(),
                            normals: if turned.len() == moved.len() {
                                turned
                            } else {
                                Vec::new()
                            },
                            positions: moved,
                        });
                    }
                }
                if steps.is_empty() {
                    continue;
                }
                if full.len() != steps.len() || !full.is_sorted() {
                    let n = steps.len();
                    full = (0..n).map(|i| 100.0 * (i + 1) as f64 / n as f64).collect();
                }
                shapes.append(&mut steps);
                channels.push(Channel {
                    id,
                    percent: own.or(percent).and_then(P::num).unwrap_or(0.0),
                    full,
                });
            }
        }
        (shapes, channels)
    }

    /// Puts it all into the builder.
    pub fn done(mut self, b: &mut Builder) {
        b.animated |= !self.takes.is_empty();
        if b.motion.is_none() && !b.strokes.tied() {
            // Nothing is held.
            return;
        }
        let takes = std::mem::take(&mut self.takes);
        // Joints between those that hold something may move too.
        let long = |t: &Take| t.when().map_or(0.0, |(a, b)| b - a);
        let moved = |t: &Take| {
            let ids = t.layers.iter().flat_map(|l| l.models.keys());
            ids.filter(|m| self.joints.contains_key(m)).count()
        };
        let looks: f64 = takes.iter().map(|t| long(t) * RATE * moved(t) as f64).sum();
        let rate = (RATE * MOST as f64 / looks.max(1.0)).min(RATE);
        for t in &takes {
            let Some((start, end)) = t.when() else {
                continue;
            };
            let n = ((end - start) * rate).ceil() as usize + 1;
            let time = |k: usize| (start + k as f64 / rate).min(end);
            let mut tracks = Vec::new();
            let mut done = std::collections::HashSet::new();
            for id in t.layers.iter().flat_map(|l| l.models.keys()) {
                let (Some(joint), Some(node)) = (self.joints.get(id), self.links.by_id.get(id))
                else {
                    continue;
                };
                if !done.insert(*id) {
                    continue;
                }
                let own = Own::of(node);
                let look = |k: usize| {
                    let m = own.at(blended(&t.layers, *id, &own, time(k)));
                    let row = |r: usize, c: usize| m[r][c] as f32;
                    std::array::from_fn(|i| row(i / 4, i % 4))
                };
                tracks.push(Track::Baked {
                    joint: *joint,
                    rate: rate as f32,
                    at: (0..n).map(look).collect(),
                });
            }
            for (joint, channels) in &self.shaped {
                let mut values = Vec::new();
                for k in 0..n {
                    for c in channels {
                        let mut p = c.percent;
                        for l in &t.layers {
                            if let Some(curve) = l.shapes.get(&c.id) {
                                let v = curve.at(time(k));
                                p = if l.adds {
                                    p + v * l.weight
                                } else {
                                    p + (v - p) * l.weight
                                };
                            }
                        }
                        values.extend(c.weights(p));
                    }
                }
                tracks.push(Track::Shapes {
                    joint: *joint,
                    keys: Keys {
                        times: (0..n).map(|k| (k as f64 / rate) as f32).collect(),
                        width: values.len() / n,
                        values,
                        how: How::Line,
                    },
                });
            }
            self.motion.clips.push(Clip::new(&*t.name, tracks));
        }
        self.motion.pieces = b.motion.take().map(|m| m.pieces).unwrap_or_default();
        b.motion = Some(self.motion);
    }
}

/// A model's translation, rotation and scale at a time, all layers together.
fn blended(layers: &[Layer], id: i64, own: &Own, t: f64) -> [[f64; 3]; 3] {
    let rest = [own.t, own.r, own.s];
    let mut out = rest;
    for l in layers {
        let Some(of) = l.models.get(&id) else {
            continue;
        };
        for (k, (three, o)) in of.iter().zip(&mut out).enumerate() {
            if !three.any() {
                continue;
            }
            let none = if k == 2 { [1.0; 3] } else { [0.0; 3] };
            let v = three.at(t, if l.adds { none } else { rest[k] });
            *o = [0, 1, 2].map(|i| match (l.adds, k) {
                (true, 2) => o[i] * (1.0 + (v[i] - 1.0) * l.weight),
                (true, _) => o[i] + v[i] * l.weight,
                (false, _) => o[i] + (v[i] - o[i]) * l.weight,
            });
        }
    }
    out
}

const PROPERTIES: [&str; 3] = ["Lcl Translation", "Lcl Rotation", "Lcl Scaling"];

/// Version 7: stacks of layers of curve nodes of curves.
fn stacks(objects: &Node, links: &Links<'_>) -> Vec<Take> {
    let mut out = Vec::new();
    for s in objects.all("AnimationStack") {
        let Some(id) = s.props.first().and_then(P::int) else {
            continue;
        };
        let tick = |n: &str| Some(s.prop70(n)?.first()?.num()? / TICKS);
        let mut layers = Vec::new();
        for (l, node, _) in links.below(id, "AnimationLayer") {
            let num = |n: &str| node.prop70(n).and_then(|p| p.first()).and_then(P::num);
            let mut layer = Layer {
                adds: !layers.is_empty() && num("BlendMode").unwrap_or(0.0) == 0.0,
                weight: num("Weight").unwrap_or(100.0) / 100.0,
                ..Layer::default()
            };
            if num("Mute").is_some_and(|m| m != 0.0) {
                continue;
            }
            for (n, node, _) in links.below(l, "AnimationCurveNode") {
                let mut three = Three::default();
                for (i, axis) in ["d|X", "d|Y", "d|Z"].iter().enumerate() {
                    three.rest[i] = node.prop70(axis).and_then(|p| p.first()).and_then(P::num);
                }
                let mut one = None;
                for (_, c, to) in links.below(n, "AnimationCurve") {
                    let i = match to {
                        Some("d|X") => 0,
                        Some("d|Y") => 1,
                        Some("d|Z") => 2,
                        Some("d|DeformPercent") => {
                            one = Curve::of(c);
                            continue;
                        }
                        _ => continue,
                    };
                    three.curves[i] = Curve::of(c);
                }
                // What it belongs to, by which property.
                for target in links.parents.get(&n).into_iter().flatten() {
                    let to = links.children.get(target).into_iter().flatten();
                    let to = to
                        .filter(|c| c.0 == n)
                        .filter_map(|c| c.1.as_deref())
                        .next();
                    if to == Some("DeformPercent") {
                        if let Some(c) = one.take() {
                            layer.shapes.insert(*target, c);
                        }
                        continue;
                    }
                    let k = PROPERTIES.iter().position(|p| to == Some(p));
                    if let Some(k) = k.filter(|_| three.any()) {
                        let own = layer.models.entry(*target).or_default();
                        own[k] = std::mem::take(&mut three);
                    }
                }
            }
            layers.push(layer);
        }
        out.push(Take {
            name: super::name_of(s),
            span: tick("LocalStart").zip(tick("LocalStop")),
            layers,
        });
    }
    out
}

/// Before version 7: takes, with channels in channels for every model.
fn old_takes(top: &[Node], objects: &Node) -> Vec<Take> {
    // Objects were given numbers; their names stand after them.
    let ids: HashMap<&str, i64> = objects
        .all("Model")
        .filter_map(|m| Some((m.props.get(1)?.str()?, m.props.first()?.int()?)))
        .collect();
    let named = |n: &Node, name: &str| n.props.first().and_then(P::str) == Some(name);
    let mut out = Vec::new();
    for t in top
        .iter()
        .filter(|n| n.name == "Takes")
        .flat_map(|t| t.all("Take"))
    {
        let mut layer = Layer {
            weight: 1.0,
            ..Layer::default()
        };
        for m in t.all("Model") {
            let id = m.props.first().and_then(P::str).and_then(|n| ids.get(n));
            let (Some(id), Some(c)) = (id, m.all("Channel").find(|c| named(c, "Transform"))) else {
                continue;
            };
            let mut own: [Three; 3] = Default::default();
            for (three, name) in own.iter_mut().zip(["T", "R", "S"]) {
                let Some(c) = c.all("Channel").find(|c| named(c, name)) else {
                    continue;
                };
                for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
                    if let Some(c) = c.all("Channel").find(|c| named(c, axis)) {
                        three.curves[i] = Curve::old(c);
                        three.rest[i] = c
                            .child("Default")
                            .and_then(|d| d.props.first())
                            .and_then(P::num);
                    }
                }
            }
            if own.iter().any(Three::any) {
                layer.models.insert(*id, own);
            }
        }
        let span = t.child("LocalTime").and_then(|l| {
            Some((
                l.props.first()?.num()? / TICKS,
                l.props.get(1)?.num()? / TICKS,
            ))
        });
        out.push(Take {
            name: t.props.first().and_then(P::str).unwrap_or("").to_owned(),
            span,
            layers: vec![layer],
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{Bounds, Limits, Mesh, MeshFormat, NoResolver, read};

    fn open(d: &[u8]) -> Mesh {
        read(MeshFormat::Fbx, d, &NoResolver, &Limits::default()).unwrap()
    }

    fn box_of(m: &Mesh, piece: usize) -> Bounds {
        let p = &m.motion.as_ref().unwrap().pieces[piece];
        let mut b = Bounds::EMPTY;
        for v in &m.positions[p.first..p.first + p.positions.len()] {
            b.add(*v);
        }
        b
    }

    fn near(b: Bounds, min: [f32; 3], max: [f32; 3]) {
        let both = b.min.iter().zip(&min).chain(b.max.iter().zip(&max));
        let far = both.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(far < 0.05, "{b:?}, wanted {min:?} {max:?}");
    }

    #[test]
    fn skins_shapes_and_stacks() {
        let mut m = open(include_bytes!("bar.fbx"));
        assert!(m.notes.is_empty(), "{:?}", m.notes);
        let own = m.motion.clone().unwrap();
        let clips: Vec<_> = own.clips.iter().map(|c| (&*c.name, c.length())).collect();
        assert_eq!(clips, [("Bend", 2.0), ("Hop", 1.0)]);
        // The bar stands where its bones are, not where its model is.
        near(box_of(&m, 0), [-5.0, 0.0, -5.0], [5.0, 40.0, 5.0]);
        near(box_of(&m, 1), [20.0, 1.0, 0.0], [30.0, 11.0, 10.0]);
        // The upper bone, turned by 90 degrees before, turns about what was the z axis.
        m.move_to(Some(0), 1.0);
        let b = box_of(&m, 0);
        assert!((b.max[1] - 25.0).abs() < 0.1 && b.size()[0] > 24.0, "{b:?}");
        assert!((b.size()[2] - 10.0).abs() < 0.05, "{b:?}");
        // Half way the first of the two shapes is there in full, a quarter earlier half of
        // it, and later half of each.
        assert!((box_of(&m, 1).max[1] - 21.0).abs() < 0.05);
        m.move_to(Some(0), 0.5);
        assert!((box_of(&m, 1).max[1] - 16.0).abs() < 0.05);
        m.move_to(Some(0), 1.5);
        near(box_of(&m, 1), [20.0, 1.0, 0.0], [30.0, 21.0, 15.0]);
        // The other one: a slope of 40 at first, and what the node says of the axis that
        // has no curve.
        m.move_to(Some(1), 0.0);
        near(box_of(&m, 1), [20.0, 1.0, 7.0], [30.0, 11.0, 17.0]);
        m.move_to(Some(1), 0.5);
        near(box_of(&m, 1), [20.0, 11.0, 7.0], [30.0, 21.0, 17.0]);
        near(box_of(&m, 0), [-5.0, 0.0, -5.0], [5.0, 40.0, 5.0]);
    }

    #[test]
    fn takes_of_version_six() {
        let mut m = open(include_bytes!("take.fbx"));
        let own = m.motion.clone().unwrap();
        assert_eq!(own.clips.len(), 1);
        assert_eq!(
            (&*own.clips[0].name, own.clips[0].length()),
            ("Take 001", 2.0)
        );
        m.move_to(Some(0), 0.5);
        near(box_of(&m, 0), [50.0, 10.0, 3.0], [60.0, 20.0, 13.0]);
        // Stays until the next key.
        m.move_to(Some(0), 1.5);
        near(box_of(&m, 0), [100.0, 15.0, 3.0], [110.0, 25.0, 13.0]);
    }

    #[test]
    fn damaged_files_are_harmless() {
        let d = include_bytes!("bar.fbx");
        for i in (0..d.len()).step_by(37).filter(|i| d[*i].is_ascii_digit()) {
            let mut b = d.to_vec();
            b[i] = b'9';
            if let Ok(mut m) = read(MeshFormat::Fbx, &b, &NoResolver, &Limits::default()) {
                m.move_to(Some(0), 0.7);
            }
        }
    }
}
