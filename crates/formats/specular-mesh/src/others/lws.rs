//! LightWave's scenes (`.lws`, text): the objects (`.lwo`) beside it that a scene names,
//! where each is, what it hangs on, and how it moves.

use std::collections::HashMap;

use super::{beside, num, nums};
use crate::bones::MOST;
use crate::builder::{Affine, Builder};
use crate::motion::{Clip, Hold, Local, Motion, Track};
use crate::text::{lines, string};
use crate::{Error, Limits, Mesh, Resolver, Result, Up, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    d.starts_with(b"LWSC\r") || d.starts_with(b"LWSC\n")
}

/// A key of an envelope: when, what, and how the way to it goes.
#[derive(Clone, Copy)]
struct Key {
    at: f64,
    value: f64,
    shape: u32,
    with: [f64; 6],
}

#[derive(Default, Clone)]
struct Envelope {
    keys: Vec<Key>,
    /// What comes before the first key and after the last.
    ends: [u32; 2],
}

#[derive(Default)]
struct Item {
    /// The number others call it by.
    id: u32,
    file: Option<String>,
    layer: u32,
    parent: Option<u32>,
    /// What it turns about, where the scene says so instead of the object.
    pivot: Option<[f64; 3]>,
    /// Where it is, how it is turned (heading, pitch, bank; radians), how large.
    channels: Vec<Envelope>,
    hidden: bool,
}

impl Envelope {
    fn at(&self, time: f64) -> Option<f64> {
        let (first, last) = (self.keys.first()?, self.keys.last()?);
        let long = last.at - first.at;
        let end = if time < first.at {
            0
        } else if time > last.at {
            1
        } else {
            return Some(self.within(time));
        };
        let near = if end == 0 { first } else { last };
        if long <= 0.0 {
            return Some(near.value);
        }
        let rounds = ((time - first.at) / long).floor();
        let rest = time - rounds * long;
        Some(match self.ends[end] {
            0 => 0.0,
            2 => self.within(rest),
            3 if rounds.rem_euclid(2.0) >= 1.0 => self.within(first.at + last.at - rest),
            3 => self.within(rest),
            4 => self.within(rest) + rounds * (last.value - first.value),
            5 => {
                let step = long * 1e-3;
                let (a, b) = match end {
                    0 => (first.at, first.at + step),
                    _ => (last.at - step, last.at),
                };
                let lean = (self.within(b) - self.within(a)) / step;
                near.value + lean * (time - near.at)
            }
            _ => near.value,
        })
    }

    /// How steep the way out of key `i` (or into it) is, over the time to the next.
    fn lean(&self, i: usize, out: bool) -> f64 {
        let own = &self.keys;
        let k = own[i];
        let (a, b) = match out {
            true => (i, i + 1),
            false => (i - 1, i),
        };
        let (from, to) = (own[a], own[b]);
        let long = to.at - from.at;
        let before = i.checked_sub(1).map(|i| own[i]);
        let after = own.get(i + 1).copied();
        match k.shape {
            // Tension, continuity, bias.
            0 => {
                let [t, c, b, ..] = k.with;
                let sign = if out { 1.0 } else { -1.0 };
                let p = (1.0 - t) * (1.0 + sign * c) * (1.0 + b);
                let q = (1.0 - t) * (1.0 - sign * c) * (1.0 - b);
                match (before, after) {
                    (Some(l), Some(r)) => {
                        let all = p * (k.value - l.value) + q * (r.value - k.value);
                        all * long / (r.at - l.at).max(1e-9)
                    }
                    _ => (1.0 - t) * (to.value - from.value),
                }
            }
            3 => match (before, after) {
                (Some(l), Some(_)) if out => (to.value - l.value) * long / (to.at - l.at).max(1e-9),
                (Some(_), Some(r)) => (r.value - from.value) * long / (r.at - from.at).max(1e-9),
                _ => to.value - from.value,
            },
            1 | 2 => match (out, before, after) {
                (true, Some(l), _) => k.with[1] * long / (to.at - l.at).max(1e-9),
                (true, None, _) => k.with[1],
                (false, _, Some(r)) => k.with[0] * long / (r.at - from.at).max(1e-9),
                (false, _, None) => k.with[0],
            },
            _ => 0.0,
        }
    }

    fn within(&self, time: f64) -> f64 {
        let n = self.keys.partition_point(|k| k.at <= time);
        if n == 0 || n >= self.keys.len() {
            let own = if n == 0 {
                self.keys.first()
            } else {
                self.keys.last()
            };
            return own.map_or(0.0, |k| k.value);
        }
        let (a, b) = (self.keys[n - 1], self.keys[n]);
        let s = (time - a.at) / (b.at - a.at).max(1e-9);
        // The later of two keys says how the way to it goes.
        match b.shape {
            3 => a.value + (b.value - a.value) * s,
            4 => a.value,
            5 => {
                let of = |from: f64, p: f64, q: f64, to: f64, s: f64| {
                    let r = 1.0 - s;
                    from * r * r * r + 3.0 * p * r * r * s + 3.0 * q * r * s * s + to * s * s * s
                };
                let long = b.at - a.at;
                let (p, q) = match a.shape {
                    5 => ([a.at + a.with[2], a.value + a.with[3]], b.with),
                    _ => {
                        let up = self.lean(n - 1, true) / 3.0;
                        ([a.at + long / 3.0, a.value + up], b.with)
                    }
                };
                let q = [b.at + q[0], b.value + q[1]];
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..32 {
                    let s = (low + high) / 2.0;
                    match of(a.at, p[0], q[0], b.at, s) < time {
                        true => low = s,
                        false => high = s,
                    }
                }
                of(a.value, p[1], q[1], b.value, low)
            }
            _ => {
                let (out, into) = (self.lean(n - 1, true), self.lean(n, false));
                let (s2, s3) = (s * s, s * s * s);
                (2.0 * s3 - 3.0 * s2 + 1.0) * a.value
                    + (s3 - 2.0 * s2 + s) * out
                    + (3.0 * s2 - 2.0 * s3) * b.value
                    + (s3 - s2) * into
            }
        }
    }
}

impl Item {
    /// Its place within what it hangs on at a time.
    fn local(&self, time: f64) -> Affine {
        let of = |i: usize, none: f64| {
            let own = self.channels.get(i).and_then(|c| c.at(time));
            own.unwrap_or(none)
        };
        let (h, p, b) = (of(3, 0.0), of(4, 0.0), of(5, 0.0));
        let turn = |axis: usize, angle: f64| {
            let (s, c) = angle.sin_cos();
            let mut m = Affine::IDENTITY;
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            m.0[u][u] = c;
            m.0[u][v] = -s;
            m.0[v][u] = s;
            m.0[v][v] = c;
            m
        };
        let mut place = Affine::IDENTITY;
        for k in 0..3 {
            place.0[k][3] = of(k, 0.0);
        }
        let mut size = Affine::IDENTITY;
        for k in 0..3 {
            size.0[k][k] = of(6 + k, 1.0);
        }
        let all = [turn(1, h), turn(0, p), turn(2, b), size];
        all.iter().fold(place, |m, a| m.then_after(a))
    }

    fn moves(&self) -> bool {
        self.channels.iter().any(|c| c.keys.len() > 1)
    }
}

/// The file's left-handed space and back: z is turned round.
const MIRROR: Affine = Affine([
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, -1.0, 0.0],
]);

/// An object that was read, and the point it turns about; or why not.
type Read = std::result::Result<(Mesh, [f32; 3]), String>;

struct Scene {
    items: Vec<Item>,
    first: f64,
    last: f64,
    rate: f64,
}

fn scene(d: &[u8]) -> Result<Scene> {
    let mut rows = lines(d).map(|l| string(l).trim().to_owned());
    if rows.next().as_deref() != Some("LWSC") {
        return bad("not a LightWave scene");
    }
    let version = rows.next().map_or(0.0, |l| num(&l)) as u32;
    let mut out = Scene {
        items: Vec::new(),
        first: 0.0,
        last: 0.0,
        rate: 30.0,
    };
    // Bones, lights and cameras have motions too.
    let mut own = false;
    let mut numbered = 0;
    while let Some(l) = rows.next() {
        let (key, rest) = l.split_once(char::is_whitespace).unwrap_or((&l, ""));
        let rest = rest.trim();
        let words: Vec<&str> = rest.split_ascii_whitespace().collect();
        match key {
            "FirstFrame" => out.first = num(rest),
            "LastFrame" => out.last = num(rest),
            "FramesPerSecond" => out.rate = num(rest),
            "LoadObject" | "LoadObjectLayer" | "AddNullObject" => {
                let mut item = Item {
                    id: 0x1000_0000 + numbered,
                    layer: 1,
                    ..Item::default()
                };
                numbered += 1;
                let mut left = rest;
                let mut word = || {
                    let (own, after) = left.split_once(char::is_whitespace).unwrap_or((left, ""));
                    left = after.trim_start();
                    own.to_owned()
                };
                if key == "LoadObjectLayer" {
                    item.layer = num(&word()) as u32;
                }
                if version >= 4 {
                    item.id = u32::from_str_radix(&word(), 16).unwrap_or(item.id);
                }
                if key != "AddNullObject" {
                    item.file = Some(left.to_owned());
                }
                own = true;
                out.items.push(item);
            }
            "AddBone" | "AddLight" | "AddCamera" | "LightName" | "CameraName" | "BoneName"
            | "AmbientColor" | "ShowCamera" | "ShowLight" | "LightMotion" | "CameraMotion"
            | "BoneMotion" => own = false,
            "ObjectMotion" if own => {
                let Some(item) = out.items.last_mut() else {
                    continue;
                };
                // The older way: how many channels, how many keys, then two lines for each.
                if version < 3 {
                    let wide = rows.next().map_or(0.0, |l| num(&l)) as usize;
                    let count = rows.next().map_or(0.0, |l| num(&l)) as usize;
                    let mut channels = vec![Envelope::default(); wide.min(9)];
                    for c in &mut channels {
                        c.ends = [1, 1];
                    }
                    for _ in 0..count {
                        let (Some(values), Some(how)) = (rows.next(), rows.next()) else {
                            break;
                        };
                        let values: Vec<&str> = values.split_ascii_whitespace().collect();
                        let how: Vec<&str> = how.split_ascii_whitespace().collect();
                        let [frame, line, t, c, b] = nums::<5, _>(&how);
                        for (i, (e, v)) in channels.iter_mut().zip(&values).enumerate() {
                            let v = num(v);
                            e.keys.push(Key {
                                at: frame / out.rate.max(1e-3),
                                value: if (3..6).contains(&i) {
                                    v.to_radians()
                                } else {
                                    v
                                },
                                shape: if line != 0.0 { 3 } else { 0 },
                                with: [t, c, b, 0.0, 0.0, 0.0],
                            });
                        }
                    }
                    item.channels = channels;
                }
            }
            "Channel" if own => {
                let n = num(rest) as usize;
                let mut e = Envelope {
                    keys: Vec::new(),
                    ends: [1, 1],
                };
                for l in rows.by_ref() {
                    let (key, rest) = l.split_once(char::is_whitespace).unwrap_or((&l, ""));
                    let words: Vec<&str> = rest.split_ascii_whitespace().collect();
                    match key {
                        "}" => break,
                        "Key" => {
                            let [value, at, shape, with @ ..] = nums::<9, _>(&words);
                            if e.keys.last().is_none_or(|k| k.at < at) {
                                e.keys.push(Key {
                                    at,
                                    value,
                                    shape: shape as u32,
                                    with,
                                });
                            }
                        }
                        "Behaviors" => e.ends = nums::<2, _>(&words).map(|v| v as u32),
                        _ => {}
                    }
                }
                if let Some(item) = out.items.last_mut()
                    && n < 9
                {
                    item.channels
                        .resize(item.channels.len().max(n + 1), Envelope::default());
                    item.channels[n] = e;
                }
            }
            "ParentItem" | "ParentObject" if own => {
                let up = match key {
                    "ParentItem" => u32::from_str_radix(rest, 16).ok(),
                    _ => (num(rest) as u32).checked_sub(1).map(|n| 0x1000_0000 + n),
                };
                if let Some(item) = out.items.last_mut() {
                    item.parent = up;
                }
            }
            "PivotPosition" | "PivotPoint" if own => {
                if let Some(item) = out.items.last_mut() {
                    item.pivot = Some(nums(&words));
                }
            }
            // Dissolved altogether.
            "ObjectDissolve" if own => {
                if let Some(item) = out.items.last_mut() {
                    item.hidden = words.first().is_some_and(|w| num(w) >= 1.0);
                }
            }
            _ => {}
        }
        if out.items.len() > 100_000 {
            return Err(Error::TooLarge("too many objects".into()));
        }
    }
    Ok(out)
}

pub(crate) fn read(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let scene = scene(d)?;
    let rate = if scene.rate > 0.0 { scene.rate } else { 30.0 };
    let from = scene.first / rate;
    let steps = ((scene.last - scene.first).max(0.0) as usize).min(20_000);
    // Those that others hang on first.
    let named: HashMap<u32, usize> = (scene.items.iter().enumerate())
        .map(|(i, n)| (n.id, i))
        .collect();
    let mut joints: Vec<Option<u32>> = vec![None; scene.items.len()];
    let mut order = Vec::new();
    for i in 0..scene.items.len() {
        let mut chain = Vec::new();
        let mut at = Some(i);
        while let Some(k) = at.filter(|k| joints[*k].is_none() && !chain.contains(k)) {
            chain.push(k);
            at = scene.items[k].parent.and_then(|p| named.get(&p).copied());
        }
        for k in chain.into_iter().rev() {
            joints[k] = Some(order.len() as u32);
            order.push(k);
        }
    }
    let mut b = Builder::new(limits);
    b.up = Up::Y;
    let mut rig = Motion::default();
    let mut tracks = Vec::new();
    let mut whole: Vec<Affine> = Vec::new();
    let mut left = MOST;
    let mut read: HashMap<(String, u32), Read> = HashMap::new();
    let mut lost: Vec<String> = Vec::new();
    // Joints stand in the space that is shown, right-handed.
    let turned = |a: Affine| MIRROR.then_after(&a).then_after(&MIRROR);
    for &i in &order {
        let item = &scene.items[i];
        let up = item
            .parent
            .and_then(|p| named.get(&p))
            .and_then(|p| joints[*p]);
        let up = up.filter(|p| (*p as usize) < whole.len());
        let local = turned(item.local(from));
        let at = up.map_or(local, |p| whole[p as usize].then_after(&local));
        whole.push(at);
        let joint = rig.joint(up, Local::Whole(local));
        if item.moves() && steps > 0 && steps < left {
            left -= steps;
            let frame = |n: usize| {
                let own = turned(item.local(from + n as f64 / rate));
                let mut out = [0.0; 12];
                for (o, v) in out.iter_mut().zip(own.0.iter().flatten()) {
                    *o = *v as f32;
                }
                out
            };
            tracks.push(Track::Baked {
                joint,
                rate: rate as f32,
                at: (0..=steps).map(frame).collect(),
            });
        }
        let Some(file) = item.file.as_ref().filter(|_| !item.hidden) else {
            continue;
        };
        let own = read.entry((file.clone(), item.layer)).or_insert_with(|| {
            let bytes = find(file, resolver, limits)?;
            let one = Some(item.layer).filter(|l| *l > 0);
            crate::lwo::read_layer(&bytes, resolver, limits, one).map_err(|e| e.to_string())
        });
        match own {
            Ok((m, about)) => {
                let about = item.pivot.unwrap_or(about.map(f64::from));
                add(&mut b, m, about, &at, joint)?;
            }
            Err(_) if !lost.contains(file) => lost.push(file.clone()),
            Err(_) => {}
        }
    }
    if b.is_empty() && !lost.is_empty() {
        return Err(Error::Unsupported(format!(
            "{} is missing, which the scene shows",
            beside(&lost[0])
        )));
    }
    for f in &lost {
        b.note(format!("{} is missing", beside(f)));
    }
    if !tracks.is_empty() {
        b.animated = true;
        rig.clips.push(Clip::new("", tracks));
        if let Some(held) = b.motion.take() {
            rig.pieces = held.pieces;
            b.motion = Some(rig);
        }
    } else {
        b.motion = None;
    }
    b.finish()
}

/// An object's file: as the scene names it, by its name alone, or in the folders such a
/// project keeps them in.
fn find(
    file: &str,
    resolver: &dyn Resolver,
    limits: &Limits,
) -> std::result::Result<Vec<u8>, String> {
    let file = file.replace('\\', "/");
    let name = beside(file.rsplit('/').next().unwrap_or(&file)).to_owned();
    let mut why = String::new();
    for f in [
        beside(&file).to_owned(),
        name.clone(),
        format!("Objects/{name}"),
        format!("objects/{name}"),
    ] {
        match resolver.read(&f, limits.max_side_file) {
            Ok(b) => return Ok(b),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// Puts a whole model at a place, by the point it turns about.
fn add(b: &mut Builder, m: &Mesh, about: [f64; 3], at: &Affine, joint: u32) -> Result<()> {
    // It is in the space that is shown already.
    let by = [about[0], about[1], -about[2]].map(|v| v as f32);
    let own: Vec<[f32; 3]> = (m.positions.iter())
        .map(|p| crate::builder::sub(*p, by))
        .collect();
    let images = b.images.len() as u32;
    b.images.extend(m.images.iter().cloned());
    let looks = b.materials.len() as u32;
    b.materials.extend(m.materials.iter().cloned().map(|mut m| {
        m.texture = m.texture.map(|t| t + images);
        m
    }));
    let first = b.vertex_count();
    let turn = at.normals();
    for (i, p) in own.iter().enumerate() {
        let p = b.near.place(at.exact(p.map(f64::from)));
        let n = m.normals.get(i).map(|n| crate::builder::apply3(&turn, *n));
        let c = m.colors.as_ref().and_then(|c| c.get(i).copied());
        let uv = m.uvs.as_ref().and_then(|c| c.get(i).copied());
        b.vertex(p, n, c, uv)?;
    }
    let mirrored = at.det() < 0.0;
    for part in &m.parts {
        b.material(part.material.map(|m| m + looks));
        let all = m.indices.as_chunks::<3>().0;
        for t in all
            .iter()
            .skip(part.first as usize)
            .take(part.count as usize)
        {
            let [x, y, z] = t.map(|i| first + i);
            match mirrored {
                true => b.triangle(x, z, y)?,
                false => b.triangle(x, y, z)?,
            }
        }
    }
    b.follow(first, own, m.normals.clone(), joint, Hold::Joint(joint));
    Ok(())
}
