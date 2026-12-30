//! What moves in a Maya scene: transforms with keys as joints, skins and blend shapes. A
//! transform is made of so many parts that the keys are sampled and the whole of it kept.

use std::collections::HashMap;

use super::parse::File;
use super::{DEEP, made};
use crate::builder::{Affine, Builder};
use crate::motion::{Clip, Hold, How, Keys, Local, Motion, Shape, Skin, Track};

/// Looks at the keys in a second.
const RATE: f64 = 30.0;
/// Matrices kept, at most: a quarter of a gigabyte.
const MOST: usize = 5_000_000;

/// From a matrix with the points as rows.
pub(super) fn affine(m: &[f64; 16]) -> Affine {
    Affine([0, 1, 2].map(|r| [m[r], m[4 + r], m[8 + r], m[12 + r]]))
}

fn shift(v: [f64; 3], by: f64) -> Affine {
    let mut m = Affine::IDENTITY;
    (0..3).for_each(|r| m.0[r][3] = v[r] * by);
    m
}

fn turn(axis: usize, a: f64) -> Affine {
    let (s, c) = a.sin_cos();
    let mut m = Affine::IDENTITY;
    let (i, j) = ((axis + 1) % 3, (axis + 2) % 3);
    m.0[i][i] = c;
    m.0[i][j] = -s;
    m.0[j][i] = s;
    m.0[j][j] = c;
    m
}

/// `order`: which axis comes first, second and last, as Maya numbers the orders.
fn euler(r: [f64; 3], order: usize) -> Affine {
    let order = match order {
        1 => [1, 2, 0],
        2 => [2, 0, 1],
        3 => [0, 2, 1],
        4 => [1, 0, 2],
        5 => [2, 1, 0],
        _ => [0, 1, 2],
    };
    let of = |k: usize| turn(order[k], r[order[k]]);
    of(2).then_after(&of(1)).then_after(&of(0))
}

/// The parts of a transform.
pub(super) struct Own {
    t: [f64; 3],
    /// In radians.
    r: [f64; 3],
    s: [f64; 3],
    order: usize,
    /// Before the rotation, between it and the scale, after the scale.
    around: [Affine; 3],
    /// The keys of each of the nine numbers above.
    curves: [Option<Curve>; 9],
    angle: f64,
}

impl Own {
    pub fn of(f: &File, n: usize) -> Own {
        let node = &f.nodes[n];
        let angle = if f.radians { 1.0 } else { 1.0_f64.to_radians() };
        let three = |name: &str, or: f64| {
            let mut v = node.three(name).unwrap_or([or; 3]);
            for (v, axis) in v.iter_mut().zip(["x", "y", "z"]) {
                *v = node.num(&format!("{name}{axis}")).unwrap_or(*v);
            }
            v
        };
        let turned = |name: &str| three(name, 0.0).map(|v| v * angle);
        let (rp, sp) = (three("rp", 0.0), three("sp", 0.0));
        let sh = three("sh", 0.0);
        let mut shear = Affine::IDENTITY;
        (shear.0[0][1], shear.0[0][2], shear.0[1][2]) = (sh[0], sh[1], sh[2]);
        let chain = |all: &[Affine]| all.iter().fold(Affine::IDENTITY, |a, b| a.then_after(b));
        let mut before = vec![shift(three("rpt", 0.0), 1.0), shift(rp, 1.0)];
        if node.kind == "joint" {
            // A bone does not take part in the scale of the one it hangs on.
            let up = node.parents.first().map(|p| &f.nodes[*p]);
            let up = up.filter(|p| p.kind == "joint" && node.yes("ssc") != Some(false));
            if let Some(s) = up.and_then(|p| p.three("s"))
                && s.iter().all(|v| v.abs() > 1e-9)
            {
                let mut back = Affine::IDENTITY;
                (0..3).for_each(|k| back.0[k][k] = 1.0 / s[k]);
                before.push(back);
            }
            before.push(euler(turned("jo"), 0));
        }
        let mut curves = [const { None }; 9];
        for (i, c) in curves.iter_mut().enumerate() {
            let name = [["tx", "ty", "tz"], ["rx", "ry", "rz"], ["sx", "sy", "sz"]][i / 3][i % 3];
            *c = f.input(n, name).and_then(|(c, _)| Curve::of(f, c));
        }
        Own {
            t: three("t", 0.0),
            r: turned("r"),
            s: three("s", 1.0),
            order: node.num("ro").map_or(0, |v| v as usize),
            around: [
                chain(&before),
                chain(&[
                    euler(turned("ra"), 0),
                    shift(rp, -1.0),
                    shift(three("spt", 0.0), 1.0),
                    shift(sp, 1.0),
                    shear,
                ]),
                shift(sp, -1.0),
            ],
            curves,
            angle,
        }
    }

    /// Where it is without the time going on: at the first of its keys.
    pub fn rest(&self) -> Affine {
        self.at(f64::NEG_INFINITY)
    }

    fn moves(&self) -> bool {
        self.curves.iter().flatten().any(Curve::moves)
    }

    fn at(&self, time: f64) -> Affine {
        let v = |i: usize, own: f64, by: f64| match &self.curves[i] {
            Some(c) => c.at(time) * by,
            None => own,
        };
        let t = [0, 1, 2].map(|i| v(i, self.t[i], 1.0));
        let r = [0, 1, 2].map(|i| v(3 + i, self.r[i], self.angle));
        let s = [0, 1, 2].map(|i| v(6 + i, self.s[i], 1.0));
        let mut size = Affine::IDENTITY;
        (0..3).for_each(|k| size.0[k][k] = s[k]);
        shift(t, 1.0)
            .then_after(&self.around[0])
            .then_after(&euler(r, self.order))
            .then_after(&self.around[1])
            .then_after(&size)
            .then_after(&self.around[2])
    }
}

/// How a curve goes on from a key.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Step,
    Line,
    Smooth,
}

/// The values of a number over the time in seconds.
struct Curve {
    /// Time, value, slope.
    keys: Vec<(f64, f64, f64)>,
    ways: Vec<Way>,
}

impl Curve {
    fn of(f: &File, n: usize) -> Option<Curve> {
        let node = &f.nodes[n];
        // The others go by something else than the time.
        if !matches!(node.kind, "animCurveTL" | "animCurveTA" | "animCurveTU") {
            return None;
        }
        let mut keys: Vec<(f64, f64, f64)> = (node.list::<2>("ktv", 0.0).iter())
            .map(|k| (f64::from(k[0]) / f.rate, f64::from(k[1]), 0.0))
            .collect();
        if keys.is_empty() || keys.windows(2).any(|k| k[0].0 >= k[1].0) {
            return None;
        }
        let whole = node.num("tan");
        let kind = |i: usize| match node.at("kot", i).or(whole) {
            Some(5.0 | 17.0) => Way::Step,
            Some(2.0) => Way::Line,
            _ => Way::Smooth,
        };
        let ways = (0..keys.len()).map(kind).collect();
        // Smooth, and not beyond the keys.
        for i in 1..keys.len().saturating_sub(1) {
            let (a, b, c) = (keys[i - 1], keys[i], keys[i + 1]);
            let (into, on) = ((b.1 - a.1) / (b.0 - a.0), (c.1 - b.1) / (c.0 - b.0));
            if into * on > 0.0 {
                let most = 3.0 * into.abs().min(on.abs());
                keys[i].2 = ((c.1 - a.1) / (c.0 - a.0)).clamp(-most, most);
            }
        }
        Some(Curve { keys, ways })
    }

    fn moves(&self) -> bool {
        self.keys
            .iter()
            .any(|k| (k.1 - self.keys[0].1).abs() > 1e-9)
    }

    fn at(&self, t: f64) -> f64 {
        let n = self.keys.partition_point(|k| k.0 <= t);
        let (Some(a), Some(b)) = (n.checked_sub(1).map(|i| self.keys[i]), self.keys.get(n)) else {
            return self.keys[n.min(self.keys.len() - 1)].1;
        };
        let long = b.0 - a.0;
        let k = (t - a.0) / long;
        match self.ways[n - 1] {
            Way::Step => a.1,
            Way::Line => a.1 + (b.1 - a.1) * k,
            Way::Smooth => {
                let (k2, k3) = (k * k, k * k * k);
                (2.0 * k3 - 3.0 * k2 + 1.0) * a.1
                    + (k3 - 2.0 * k2 + k) * long * a.2
                    + (3.0 * k2 - 2.0 * k3) * b.1
                    + (k3 - k2) * long * b.2
            }
        }
    }
}

/// A target of a blend shape.
struct Channel {
    rest: f64,
    curve: Option<Curve>,
}

pub(super) struct Rig<'a, 'f> {
    f: &'a File<'f>,
    motion: Motion,
    joints: HashMap<usize, u32>,
    /// Meshes with shapes: the joint, and the channels in the order of their shapes.
    shaped: Vec<(u32, Vec<Channel>)>,
}

/// Which joints pull at each point.
type Pulls = Vec<Vec<(u32, f32)>>;

impl<'a, 'f> Rig<'a, 'f> {
    /// None for a scene in which nothing moves and nothing has a skin or a shape.
    pub fn of(f: &'a File<'f>) -> Option<Rig<'a, 'f>> {
        let some =
            |k: &&str| matches!(*k, "skinCluster" | "blendShape") || k.starts_with("animCurveT");
        f.nodes.iter().any(|n| some(&n.kind)).then(|| Rig {
            f,
            motion: Motion::default(),
            joints: HashMap::new(),
            shaped: Vec::new(),
        })
    }

    fn joint(&mut self, n: usize, deep: usize) -> Option<u32> {
        if let Some(j) = self.joints.get(&n) {
            return Some(*j);
        }
        if deep > DEEP {
            return None;
        }
        let node = &self.f.nodes[n];
        let up = node
            .parents
            .first()
            .filter(|_| node.yes("it") != Some(false));
        let up = match up {
            Some(p) => Some(self.joint(*p, deep + 1)?),
            None => None,
        };
        let rest = Own::of(self.f, n).rest();
        let j = self.motion.joint(up, Local::Whole(rest));
        self.joints.insert(n, j);
        Some(j)
    }

    /// Whether a transform or one it hangs on has keys.
    fn moves(&self, mut n: usize) -> bool {
        for _ in 0..DEEP {
            if Own::of(self.f, n).moves() {
                return true;
            }
            let Some(p) = self.f.nodes[n].parents.first() else {
                return false;
            };
            n = *p;
        }
        false
    }

    /// Hands over the vertices made from the `points` of a mesh under a transform.
    pub fn hold(
        &mut self,
        b: &mut Builder,
        first: u32,
        points: &[[f32; 3]],
        (mesh, parent, world): (usize, usize, &Affine),
    ) {
        let (skin, blend) = self.before(mesh);
        let skin = skin.and_then(|s| self.skin(s, points.len(), parent));
        let (shapes, channels) = match blend {
            Some(s) => self.shapes(s, points),
            None => (Vec::new(), Vec::new()),
        };
        let shaped = channels
            .iter()
            .any(|c| c.rest != 0.0 || c.curve.as_ref().is_some_and(Curve::moves));
        let still = skin.is_none() && !shaped && !self.moves(parent);
        let own = if still { None } else { self.joint(parent, 0) };
        let Some(mut own) = own.filter(|_| world.det() != 0.0) else {
            b.own = None;
            return;
        };
        if shaped {
            // Shapes and their channels go by the joint, which has to be the mesh's own.
            own = self.motion.joint(Some(own), Local::Whole(Affine::IDENTITY));
        }
        let hold = |from: &[u32]| match skin {
            Some((skin, pulls)) => {
                let of = |v: &u32| pulls.get(*v as usize).cloned().unwrap_or_default();
                Hold::skin(skin, from.iter().map(of))
            }
            None => Hold::Joint(own),
        };
        let rest = channels.iter().map(|c| c.rest as f32).collect();
        let shapes = if shaped { shapes } else { Vec::new() };
        let rest = if shaped { rest } else { Vec::new() };
        b.hold(first, points, own, (&shapes, rest), hold);
        if shaped {
            self.shaped.push((own, channels));
        }
    }

    /// The skin and the blend shape a mesh comes through.
    fn before(&self, mesh: usize) -> (Option<usize>, Option<usize>) {
        let (mut skin, mut blend) = (None, None);
        let mut n = mesh;
        for _ in 0..DEEP {
            match self.f.nodes[n].kind {
                "skinCluster" => skin = skin.or(Some(n)),
                "blendShape" => blend = blend.or(Some(n)),
                _ => {}
            }
            let ways = self.f.inputs(n).iter();
            let next = ways
                .filter(|(a, _, _)| matches!(a.split(['[', '.']).next(), Some("i" | "ip" | "ig")))
                .min_by(|a, b| a.0.cmp(&b.0));
            let Some(next) = next else { break };
            n = next.1;
        }
        (skin, blend)
    }

    fn skin(&mut self, s: usize, points: usize, parent: usize) -> Option<(u32, Pulls)> {
        let f = self.f;
        let node = &f.nodes[s];
        let whole = node
            .matrix("gm", 0)
            .map_or(Affine::IDENTITY, |m| affine(&m));
        let mut skin = Skin::default();
        // By the number a joint has in the file.
        let mut own: HashMap<usize, u32> = HashMap::new();
        for (attr, from, _) in f.inputs(s) {
            let n = attr.strip_prefix("ma[").and_then(|a| a.strip_suffix(']'));
            let Some(n) = n.and_then(|n| n.parse::<usize>().ok()) else {
                continue;
            };
            let Some(bind) = node.matrix("pm", n) else {
                continue;
            };
            let Some(j) = self.joint(*from, 0) else {
                continue;
            };
            own.insert(n, skin.joints.len() as u32);
            skin.joints.push(j);
            skin.inverse.push(affine(&bind).then_after(&whole));
        }
        if skin.joints.is_empty() {
            return None;
        }
        let mut pulls: Pulls = vec![Vec::new(); points];
        for name in node.named("wl[") {
            let Some((range, rest)) = name[3..].split_once(']') else {
                continue;
            };
            let from = range
                .split(':')
                .next()
                .and_then(|v| v.parse::<usize>().ok());
            let Some(from) = from else { continue };
            for (at, text) in node.runs(name) {
                let words = text
                    .split(u8::is_ascii_whitespace)
                    .filter(|w| !w.is_empty());
                let mut w = words.map(|w| std::str::from_utf8(w).ok()?.parse::<f64>().ok());
                let mut one = || w.next().flatten();
                if rest == ".w" {
                    // The weights of one point, one after the other.
                    let mut k = *at;
                    while let Some(v) = one() {
                        if let (Some(j), Some(p)) = (own.get(&k), pulls.get_mut(from)) {
                            p.push((*j, v as f32));
                        }
                        k += 1;
                    }
                    continue;
                }
                // How many, then each with its joint, point after point.
                let mut p = from;
                while let Some(n) = one() {
                    for _ in 0..n as usize {
                        let (Some(k), Some(v)) = (one(), one()) else {
                            break;
                        };
                        if let (Some(j), Some(p)) = (own.get(&(k as usize)), pulls.get_mut(p)) {
                            p.push((*j, v as f32));
                        }
                    }
                    p += 1;
                }
            }
        }
        // What no joint holds stays with the mesh.
        if pulls.iter().any(Vec::is_empty)
            && let Some(own) = self.joint(parent, 0)
        {
            let n = skin.joints.len() as u32;
            skin.joints.push(own);
            skin.inverse.push(Affine::IDENTITY);
            for v in pulls.iter_mut().filter(|v| v.is_empty()) {
                v.push((n, 1.0));
            }
        }
        self.motion.skins.push(skin);
        Some((self.motion.skins.len() as u32 - 1, pulls))
    }

    /// The targets of a blend shape, as far as they are for these points.
    fn shapes(&self, s: usize, points: &[[f32; 3]]) -> (Vec<Shape>, Vec<Channel>) {
        let f = self.f;
        let node = &f.nodes[s];
        let mut targets: Vec<usize> = (node.named("it[0].itg["))
            .chain((f.inputs(s).iter()).map(|i| &*i.0))
            .filter_map(|n| {
                n.strip_prefix("it[0].itg[")?
                    .split(']')
                    .next()?
                    .parse()
                    .ok()
            })
            .collect();
        targets.sort_unstable();
        targets.dedup();
        let (mut shapes, mut channels) = (Vec::new(), Vec::new());
        for t in targets {
            // The whole of it; the steps on the way there are left out.
            let own = format!("it[0].itg[{t}].iti[6000]");
            let mut by = vec![[0.0f32; 3]; points.len()];
            let moved = node.list::<4>(&format!("{own}.ipt"), 0.0);
            let live = f.input(s, &format!("{own}.igt"));
            let mut kept: Vec<&str> = node.words(&format!("{own}.ipt")).collect();
            if !kept.is_empty() && !moved.is_empty() {
                // The list starts with how many there are.
                kept.remove(0);
                let mut all = kept
                    .chunks_exact(4)
                    .map(|c| [0, 1, 2].map(|k| c[k].parse::<f32>().unwrap_or(0.0)));
                for w in node.words(&format!("{own}.ict")) {
                    let r = w.strip_prefix("vtx[").and_then(|w| w.strip_suffix(']'));
                    let Some(r) = r else { continue };
                    let (a, z) = r.split_once(':').unwrap_or((r, r));
                    let (Ok(a), Ok(z)) = (a.parse::<usize>(), z.parse::<usize>()) else {
                        continue;
                    };
                    for i in a..=z.min(points.len().saturating_sub(1)) {
                        if let (Some(v), Some(slot)) = (all.next(), by.get_mut(i)) {
                            *slot = v;
                        }
                    }
                }
            } else if let Some((from, _)) = live
                && let Some(net) = made(f, from, &mut 0, 0)
                && net.points.len() == points.len()
            {
                for ((v, to), at) in by.iter_mut().zip(&net.points).zip(points) {
                    *v = [0, 1, 2].map(|k| to[k] - at[k]);
                }
            } else {
                continue;
            }
            shapes.push(Shape::of(&by, None));
            channels.push(Channel {
                rest: node.at("w", t).unwrap_or(0.0),
                curve: f
                    .input(s, &format!("w[{t}]"))
                    .and_then(|(c, _)| Curve::of(f, c)),
            });
        }
        for c in &mut channels {
            if let Some(own) = &c.curve {
                c.rest = own.at(f64::NEG_INFINITY);
            }
        }
        (shapes, channels)
    }

    pub fn done(mut self, b: &mut Builder) {
        if b.motion.is_none() {
            // Nothing is held.
            return;
        }
        let owns: Vec<(u32, Own)> = (self.joints.iter())
            .map(|(n, j)| (*j, Own::of(self.f, *n)))
            .filter(|o| o.1.moves())
            .collect();
        let curves = owns.iter().flat_map(|o| o.1.curves.iter().flatten());
        let more = self.shaped.iter().flat_map(|s| &s.1);
        let curves = curves.chain(more.filter_map(|c| c.curve.as_ref()));
        let ends = curves.filter_map(|c| Some((c.keys.first()?.0, c.keys.last()?.0)));
        let when = ends.reduce(|(a, b), (c, d)| (a.min(c), b.max(d)));
        if let Some((start, end)) = when.filter(|w| w.1 > w.0) {
            let looks = (end - start) * RATE * owns.len() as f64;
            let rate = (RATE * MOST as f64 / looks.max(1.0)).min(RATE);
            let n = (((end - start) * rate).ceil() as usize + 1).min(MOST);
            let time = |k: usize| (start + k as f64 / rate).min(end);
            let mut tracks = Vec::new();
            for (joint, own) in &owns {
                let look = |k: usize| {
                    let m = own.at(time(k)).0;
                    std::array::from_fn(|i| m[i / 4][i % 4] as f32)
                };
                tracks.push(Track::Baked {
                    joint: *joint,
                    rate: rate as f32,
                    at: (0..n).map(look).collect(),
                });
            }
            for (joint, channels) in &self.shaped {
                let of = |k: usize| {
                    channels.iter().map(move |c| match &c.curve {
                        Some(own) => own.at(start + k as f64 / rate) as f32,
                        None => c.rest as f32,
                    })
                };
                tracks.push(Track::Shapes {
                    joint: *joint,
                    keys: Keys {
                        times: (0..n).map(|k| (k as f64 / rate) as f32).collect(),
                        values: (0..n).flat_map(of).collect(),
                        width: channels.len(),
                        how: How::Line,
                    },
                });
            }
            self.motion.clips.push(Clip::new("", tracks));
        }
        self.motion.pieces = b.motion.take().map(|m| m.pieces).unwrap_or_default();
        b.motion = Some(self.motion);
    }
}
