//! What moves in a scene: a TimeSensor's fraction goes to interpolators along ROUTEs, and
//! their values to transforms, points and switches. All sensors that go round by themselves
//! make one animation together, and each of the others one that can be chosen.

use std::collections::{HashMap, HashSet};

use super::scene::Scene;
use super::{Walk, rotation, scaling, translate};
use crate::Result;
use crate::bones::MOST;
use crate::builder::{Affine, Builder};
use crate::hung::{Net, above};
use crate::motion::{Clip, How, Keys, Local, Part, Track, turn_of};
use crate::poly::Poly;
use crate::strokes::Still;

/// The longest that several sensors are followed for until they start together again.
const LONG: f64 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Move,
    Turn,
    Size,
    Points,
    Choice,
}

struct Link {
    sensor: u32,
    /// The interpolator or sequencer.
    values: u32,
    to: u32,
    field: Field,
}

pub(super) struct Moves {
    links: Vec<Link>,
    moved: HashSet<u32>,
    shaped: HashSet<u32>,
    switches: HashSet<u32>,
    /// For every time a transform is walked, the joints of its place, turn and size.
    joints: HashMap<u32, Vec<[u32; 3]>>,
    /// For every surface through animated points, its joint and first frame; those of the
    /// interpolator whose values they are.
    frames: HashMap<u32, Vec<(u32, u32, u32)>>,
    /// For every time a switch is walked, the joints of its choices.
    choices: HashMap<u32, Vec<Vec<u32>>>,
}

/// What an event of this name sets: `set_x`, `x_changed` and `x` are one field.
fn plain(name: &str) -> &str {
    let name = name.strip_prefix("set_").unwrap_or(name);
    name.strip_suffix("_changed").unwrap_or(name)
}

impl Moves {
    pub(super) fn of(sc: &Scene) -> Option<Moves> {
        let mut m = Moves {
            links: Vec::new(),
            moved: HashSet::new(),
            shaped: HashSet::new(),
            switches: HashSet::new(),
            joints: HashMap::new(),
            frames: HashMap::new(),
            choices: HashMap::new(),
        };
        let mut from: HashMap<u32, Vec<&super::scene::Route>> = HashMap::new();
        for r in &sc.routes {
            from.entry(r.from).or_default().push(r);
        }
        let from = |n: u32| from.get(&n).into_iter().flatten();
        let mut seen = HashSet::new();
        for start in &sc.routes {
            let sensor = start.from;
            if sc.kind(sensor) != "TimeSensor" || plain(&start.out) != "fraction" {
                continue;
            }
            // Some ease the fraction first; that is left out.
            let mut ends = vec![start.to];
            if sc.kind(start.to) == "EaseInEaseOut" {
                ends = from(start.to).map(|r| r.to).collect();
            }
            for values in ends {
                for r in from(values).filter(|r| plain(&r.out) == "value") {
                    let (to, kind) = (r.to, sc.kind(values));
                    let field = match (kind, plain(&r.into)) {
                        ("PositionInterpolator" | "SplinePositionInterpolator", "translation") => {
                            Field::Move
                        }
                        ("PositionInterpolator" | "SplinePositionInterpolator", "scale") => {
                            Field::Size
                        }
                        (
                            "OrientationInterpolator" | "SquadOrientationInterpolator",
                            "rotation",
                        ) => Field::Turn,
                        ("CoordinateInterpolator", "point") => Field::Points,
                        ("IntegerSequencer", "whichChoice") => Field::Choice,
                        _ => continue,
                    };
                    if !seen.insert((sensor, values, to, field as u8)) {
                        continue;
                    }
                    let list = match field {
                        Field::Points => &mut m.shaped,
                        Field::Choice => &mut m.switches,
                        _ => &mut m.moved,
                    };
                    list.insert(to);
                    m.links.push(Link {
                        sensor,
                        values,
                        to,
                        field,
                    });
                }
            }
        }
        (!m.links.is_empty()).then_some(m)
    }

    pub(super) fn switched(&self, n: u32) -> bool {
        self.switches.contains(&n)
    }

    pub(super) fn done(self, sc: &Scene, b: &mut Builder) {
        let mut sensors: Vec<u32> = Vec::new();
        for l in &self.links {
            if !sensors.contains(&l.sensor) {
                sensors.push(l.sensor);
            }
        }
        let cycle = |s: u32| {
            let c = sc.num(s, "cycleInterval", 1.0);
            if c > 0.0 { c } else { 1.0 }
        };
        let (round, alone): (Vec<u32>, Vec<u32>) = sensors
            .into_iter()
            .partition(|s| sc.boolean(*s, "loop", false));
        let mut clips = Vec::new();
        let mut left = MOST;
        if !round.is_empty() {
            let long = together(round.iter().map(|s| cycle(*s)));
            let all = round
                .iter()
                .flat_map(|s| self.tracks(sc, *s, cycle(*s), long, &mut left));
            let name = match round[..] {
                [s] => sc.nodes[s as usize].name.clone(),
                _ => None,
            };
            clips.push(Clip::of(
                name.unwrap_or_default(),
                long as f32,
                all.collect(),
            ));
        }
        for s in alone {
            let long = cycle(s);
            let name = sc.nodes[s as usize].name.clone().unwrap_or_default();
            clips.push(Clip::of(
                name,
                long as f32,
                self.tracks(sc, s, long, long, &mut left),
            ));
        }
        clips.retain(|c| !c.tracks.is_empty());
        b.animated |= !clips.is_empty();
        if let Some(m) = &mut b.motion {
            m.clips = clips;
        }
    }

    /// What a sensor moves that goes round every `cycle` seconds, for `long` seconds.
    fn tracks(
        &self,
        sc: &Scene,
        sensor: u32,
        cycle: f64,
        long: f64,
        left: &mut usize,
    ) -> Vec<Track> {
        let mut out = Vec::new();
        for l in self.links.iter().filter(|l| l.sensor == sensor) {
            let key = sc.nums(l.values, "key");
            let values = sc.nums(l.values, "keyValue");
            let width = match l.field {
                Field::Turn => 4,
                Field::Choice => 1,
                Field::Points => values.len().checked_div(key.len()).unwrap_or(0).max(1),
                _ => 3,
            };
            let count = key.len().min(values.len() / width);
            // Keys that go back are none.
            let sound = |i: &usize| {
                let k = key[*i];
                k.is_finite() && (*i == 0 || k >= key[*i - 1])
            };
            let own: Vec<usize> = (0..count).filter(sound).collect();
            let times = (long / cycle).ceil().max(1.0) as usize;
            if own.is_empty() || own.len().saturating_mul(times) > *left {
                continue;
            }
            *left -= own.len() * times;
            let rounds = |i: usize| (0..times).flat_map(move |r| (0..i).map(move |k| (r, k)));
            let when: Vec<f32> = (rounds(own.len()))
                .map(|(r, k)| ((r as f64 + key[own[k]].clamp(0.0, 1.0)) * cycle) as f32)
                .collect();
            let row = |i: usize| &values[i * width..(i + 1) * width];
            let keys = |width: usize, how, of: &dyn Fn(usize) -> Vec<f32>| {
                let each: Vec<Vec<f32>> = own.iter().map(|i| of(*i)).collect();
                Keys {
                    times: when.clone(),
                    values: rounds(own.len())
                        .flat_map(|(_, k)| each[k].clone())
                        .collect(),
                    width,
                    how,
                }
            };
            let floats = |i: usize| row(i).iter().map(|v| *v as f32).collect::<Vec<f32>>();
            match l.field {
                Field::Move | Field::Size => {
                    let bent = sc.kind(l.values) == "SplinePositionInterpolator";
                    let speeds = sc.nums(l.values, "keyVelocity");
                    let spline = |i: usize| {
                        let speed = |k: usize| match speeds.get(i * 3 + k) {
                            Some(v) if speeds.len() >= count * 3 => *v / cycle,
                            _ => {
                                // Towards the one after from the one before.
                                let (a, b) = (i.saturating_sub(1), (i + 1).min(count - 1));
                                let long = (key[b] - key[a]) * cycle;
                                if i == 0 || i + 1 == count || long <= 0.0 {
                                    return 0.0;
                                }
                                (row(b)[k] - row(a)[k]) / long
                            }
                        };
                        let speed = [speed(0) as f32, speed(1) as f32, speed(2) as f32];
                        [&speed[..], &floats(i), &speed].concat()
                    };
                    let keys = match bent {
                        true => keys(3, How::Cubic, &spline),
                        false => keys(3, How::Line, &floats),
                    };
                    let (part, n) = match l.field {
                        Field::Move => (Part::Move, 0),
                        _ => (Part::Size, 2),
                    };
                    for j in self.joints.get(&l.to).into_iter().flatten() {
                        out.push(Track::Part {
                            joint: j[n],
                            part,
                            keys: keys.clone(),
                        });
                    }
                }
                Field::Turn => {
                    let turn = |i: usize| {
                        let r = row(i);
                        turned([r[0], r[1], r[2], r[3]]).map(|v| v as f32).to_vec()
                    };
                    let keys = keys(4, How::Line, &turn);
                    for j in self.joints.get(&l.to).into_iter().flatten() {
                        out.push(Track::Part {
                            joint: j[1],
                            part: Part::Turn,
                            keys: keys.clone(),
                        });
                    }
                }
                Field::Points => {
                    let own_frames = self.frames.get(&l.to).into_iter().flatten();
                    for (joint, first, _) in own_frames.filter(|f| f.2 == l.values) {
                        out.push(Track::Frames {
                            joint: *joint,
                            times: when.clone(),
                            frames: rounds(own.len())
                                .map(|(_, k)| first + own[k] as u32)
                                .collect(),
                            blend: true,
                        });
                    }
                }
                Field::Choice => {
                    for joints in self.choices.get(&l.to).into_iter().flatten() {
                        for (n, joint) in joints.iter().enumerate() {
                            let on = |i: usize| vec![f32::from(row(i)[0] == n as f64)];
                            out.push(Track::Seen {
                                joint: *joint,
                                keys: keys(1, How::Step, &on),
                            });
                        }
                    }
                }
            }
        }
        out
    }
}

/// How long it takes until all that go round at once start together again, or the longest of
/// them when that would be too long.
fn together(cycles: impl Iterator<Item = f64>) -> f64 {
    let all: Vec<f64> = cycles.collect();
    let most = all.iter().copied().fold(0.0, f64::max);
    let fits = |long: &f64| {
        all.iter().all(|c| {
            let n = long / c;
            (n - n.round()).abs() * c < 1e-3 * most
        })
    };
    let tries = (1..=64)
        .map(|n| f64::from(n) * most)
        .take_while(|l| *l <= LONG);
    tries.into_iter().find(fits).unwrap_or(most)
}

/// A turn about an axis as a quaternion.
fn turned(r: [f64; 4]) -> [f64; 4] {
    let m = rotation(r).0;
    turn_of(&m.map(|r| [r[0], r[1], r[2]]))
}

impl Walk<'_> {
    /// Gives an animated transform its joints; where it is taken to be meanwhile, for only
    /// what has a size can be placed. None when it is not animated.
    pub(super) fn enter(&mut self, n: u32, xf: &Affine) -> Option<Affine> {
        let moves = self.moves.as_mut()?;
        if !moves.moved.contains(&n) {
            return None;
        }
        let sc = &self.scene;
        let t = sc.vec(n, "translation", [0.0; 3]);
        let c = sc.vec(n, "center", [0.0; 3]);
        let r = sc.vec(n, "rotation", [0.0, 0.0, 1.0, 0.0]);
        let s = sc.vec(n, "scale", [1.0; 3]);
        let so = sc.vec(n, "scaleOrientation", [0.0, 0.0, 1.0, 0.0]);
        let (up, around) = above(self.held, xf)?;
        let m = self.b.motion.get_or_insert_default();
        let still = [0.0, 0.0, 0.0, 1.0];
        let parts = |t, r, s| Local::Parts { t, r, s };
        let e = m.joint(up, Local::Whole(around));
        let place = m.joint(Some(e), parts(t, still, [1.0; 3]));
        let turn = m.joint(Some(place), parts(c, turned(r), [1.0; 3]));
        let size = m.joint(Some(turn), parts([0.0; 3], turned(so), s));
        let back = rotation([so[0], so[1], so[2], -so[3]]).then_after(&translate(c.map(|v| -v)));
        let own = m.joint(Some(size), Local::Whole(back));
        moves.joints.entry(n).or_default().push([place, turn, size]);
        let whole = |v: f64| if v.abs() < 1e-9 { 1.0 } else { v };
        let x = xf
            .then_after(&translate(t))
            .then_after(&translate(c))
            .then_after(&rotation(r))
            .then_after(&rotation(so))
            .then_after(&scaling(s.map(whole)))
            .then_after(&back);
        self.held = Some((own, x));
        Some(x)
    }

    /// The points of a `Coordinate` at each key of what moves them.
    fn keyed(sc: &Scene, values: u32) -> Vec<Vec<[f32; 3]>> {
        let count = sc.nums(values, "key").len();
        let all = sc.nums(values, "keyValue");
        let wide = all.len().checked_div(count).unwrap_or(0) / 3;
        if wide == 0 {
            return Vec::new();
        }
        let own = |c: &[f64]| {
            c.as_chunks::<3>()
                .0
                .iter()
                .map(|p| p.map(|v| v as f32))
                .collect()
        };
        all.chunks_exact(wide * 3).take(count).map(own).collect()
    }

    /// The same as [`Walk::hold`] for lines and points.
    pub(super) fn string(&mut self, g: u32, xf: &Affine, from: usize) {
        self.b.own = None;
        let Some(moves) = &mut self.moves else {
            return;
        };
        let points = self
            .scene
            .node(g, "coord")
            .filter(|c| moves.shaped.contains(c));
        let runs = points.and_then(|_| {
            let n = super::geom::coords(&self.scene, g).len();
            super::geom::runs(&self.scene, g, n)
        });
        let (Some(c), Some(runs)) = (points, runs) else {
            if self.held.is_some() {
                self.b.string(self.held, xf, from);
            }
            return;
        };
        let links = moves
            .links
            .iter()
            .filter(|l| l.to == c && l.field == Field::Points);
        let (mut all, mut starts) = (Vec::new(), Vec::new());
        for l in links {
            starts.push((l.values, all.len() as u32));
            for at in Self::keyed(&self.scene, l.values) {
                let one = |run: &Vec<u32>| Still {
                    at: run
                        .iter()
                        .filter_map(|i| at.get(*i as usize).copied())
                        .collect(),
                    gone: Vec::new(),
                };
                all.push(runs.iter().map(one).collect());
            }
        }
        if let Some((joint, first)) = self.b.reel(self.held, xf, from, all) {
            let frames = moves.frames.entry(c).or_default();
            frames.extend(starts.iter().map(|(v, at)| (joint, first + at, *v)));
        }
    }

    /// Holds the surface just made from the geometry `g`, when something moves it.
    pub(super) fn hold(&mut self, g: u32, xf: &Affine, first: u32) {
        let Some(moves) = &mut self.moves else {
            return;
        };
        let points = self
            .scene
            .node(g, "coord")
            .filter(|c| moves.shaped.contains(c));
        if self.held.is_none() && points.is_none() {
            self.b.own = None;
            return;
        }
        let (Some(hung), Some(c)) = (self.b.hang(self.held, xf, first), points) else {
            return;
        };
        // Its points at every key.
        let net = Net {
            mesh: &Poly::new(&[], &[], &[]),
            creases: None,
        };
        for l in moves
            .links
            .iter()
            .filter(|l| l.to == c && l.field == Field::Points)
        {
            let all = Self::keyed(&self.scene, l.values);
            if let Some(from) = self.b.flip(&hung, net, all.len(), |k| Some(all[k].clone())) {
                moves
                    .frames
                    .entry(c)
                    .or_default()
                    .push((hung.joint, from, l.values));
            }
        }
    }

    /// All choices of a switch that goes from one to another by itself.
    pub(super) fn choices(
        &mut self,
        n: u32,
        kids: &[u32],
        now: i64,
        xf: &Affine,
        depth: usize,
    ) -> Result<()> {
        let around = self.held;
        let mut joints = Vec::new();
        for (i, k) in kids.iter().enumerate() {
            if let Some((up, there)) = above(around, xf) {
                let m = self.b.motion.get_or_insert_default();
                let j = m.joint(up, Local::Whole(there));
                if i as i64 != now {
                    m.hidden.push(j);
                }
                joints.push(j);
                self.held = Some((j, *xf));
                self.walk(*k, xf, depth + 1)?;
                self.held = around;
            }
        }
        if let Some(m) = &mut self.moves {
            m.choices.entry(n).or_default().push(joints);
        }
        Ok(())
    }
}
