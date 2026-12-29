//! What moves in a DirectX model: frames with keys of an `AnimationSet`, and the skins of its
//! meshes (`SkinWeights`), whose joints are frames.

use std::collections::HashMap;

use super::{Node, Numbers, Reader};
use crate::Result;
use crate::bones::{MOST, Place};
use crate::builder::Affine;
use crate::motion::{Clip, Hold, How, Keys, Local, Motion, Part, Skin, Track};
use crate::poly::{Poly, emit};
use crate::scenes::affine_rows;

/// Times are counted in these unless the file says otherwise.
const TICKS: f64 = 4800.0;

/// Joints for the frames, as long as anything moves or is held by them.
#[derive(Default)]
pub(super) struct Rig<'a> {
    motion: Motion,
    joints: HashMap<*const Node, u32>,
    named: HashMap<&'a str, u32>,
}

/// A frame's own transform.
pub(super) fn own(n: &Node) -> Option<Affine> {
    let k = n.all("FrameTransformMatrix").next()?;
    let a = k.data.first_chunk::<16>()?;
    Some(affine_rows(&a.map(|v| v as f32)))
}

fn holds(n: &Node) -> bool {
    matches!(n.kind.as_str(), "AnimationSet" | "SkinWeights") || n.kids.iter().any(holds)
}

impl<'a> Rig<'a> {
    /// None when nothing can move.
    pub(super) fn plant(nodes: &'a [Node], top: &Affine) -> Option<Rig<'a>> {
        if !nodes.iter().any(holds) {
            return None;
        }
        let mut rig = Rig::default();
        rig.motion.joint(None, Local::Whole(*top));
        rig.frames(nodes, 0);
        Some(rig)
    }

    fn frames(&mut self, nodes: &'a [Node], up: u32) {
        for n in nodes.iter().filter(|n| n.kind == "Frame") {
            let rest = own(n).unwrap_or(Affine::IDENTITY);
            let j = self.motion.joint(Some(up), Local::Whole(rest));
            self.joints.insert(n, j);
            if !n.name.is_empty() {
                self.named.entry(&n.name).or_insert(j);
            }
            self.frames(&n.kids, j);
        }
    }

    /// The joint of a frame; that of the whole model for none.
    pub(super) fn joint(&self, frame: Option<&Node>) -> u32 {
        let own = frame.and_then(|n| self.joints.get(&std::ptr::from_ref(n)));
        own.copied().unwrap_or(0)
    }

    /// The skin of a mesh, and which joints of it pull at each vertex.
    #[allow(clippy::type_complexity)]
    fn skin(
        &mut self,
        mesh: &Node,
        joint: u32,
        count: usize,
    ) -> Option<(u32, Vec<Vec<(u32, f32)>>)> {
        let mut skin = Skin::default();
        let mut links = vec![Vec::new(); count];
        for w in mesh.all("SkinWeights") {
            let joint = w
                .text
                .first()
                .and_then(|n| self.named.get(n.as_str()).copied());
            // Its name may also stand without quotes, as a reference would.
            let Some(joint) = joint else { continue };
            let mut d = Numbers(&w.data);
            let n = d.count()?;
            let (at, rest) = d.0.split_at_checked(n)?;
            let (much, rest) = rest.split_at_checked(n)?;
            let own = skin.joints.len() as u32;
            for (v, w) in at.iter().zip(much) {
                if let Some(l) = links.get_mut(*v as usize) {
                    l.push((own, *w as f32));
                }
            }
            skin.joints.push(joint);
            let back = rest.first_chunk::<16>()?;
            skin.inverse.push(affine_rows(&back.map(|v| v as f32)));
        }
        if skin.joints.is_empty() {
            return None;
        }
        // What no joint pulls at stays with the mesh's own frame.
        let own = skin.joints.len() as u32;
        skin.joints.push(joint);
        skin.inverse.push(Affine::IDENTITY);
        for l in links.iter_mut().filter(|l| l.iter().all(|l| l.1 <= 0.0)) {
            *l = vec![(own, 1.0)];
        }
        self.motion.skins.push(skin);
        Some((self.motion.skins.len() as u32 - 1, links))
    }

    pub(super) fn done(mut self, nodes: &'a [Node], b: &mut crate::builder::Builder) {
        let ticks = nodes.iter().find(|n| n.kind == "AnimTicksPerSecond");
        let ticks = ticks
            .and_then(|n| n.data.first().copied())
            .filter(|t| *t > 0.0);
        let mut left = MOST;
        for set in nodes.iter().filter(|n| n.kind == "AnimationSet") {
            let mut tracks = Vec::new();
            for a in set.all("Animation") {
                // Its frame is named, or stands in it.
                let named = |k: &Node| match k.kind.as_str() {
                    "" => self.named.get(k.name.as_str()).copied(),
                    "Frame" => self.named.get(k.name.as_str()).copied(),
                    _ => None,
                };
                let Some(joint) = a.kids.iter().find_map(named) else {
                    continue;
                };
                for k in a.all("AnimationKey") {
                    keys(k, joint, &mut left, &mut tracks);
                }
            }
            let mut clip = Clip::new(set.name.clone(), tracks);
            // Without a word on it, and too fast to see: they count frames.
            let per = ticks.unwrap_or(match f64::from(clip.end) < TICKS / 10.0 {
                true => 30.0,
                false => TICKS,
            });
            for t in &mut clip.tracks {
                if let Track::Part { keys, .. } = t {
                    let to = |t: &mut f32| *t = (f64::from(*t) / per) as f32;
                    keys.times.iter_mut().for_each(to);
                }
            }
            let clip = Clip::new(clip.name, clip.tracks);
            if clip.length() > 0.0 {
                self.motion.clips.push(clip);
            }
        }
        b.animated |= !self.motion.clips.is_empty();
        if let Some(held) = b.motion.take() {
            self.motion.pieces = held.pieces;
            b.motion = Some(self.motion);
        }
    }
}

/// Keys of one kind: a time, how many numbers follow, and these.
fn keys(n: &Node, joint: u32, left: &mut usize, out: &mut Vec<Track>) {
    let mut d = Numbers(&n.data);
    let (Some(kind), Some(count)) = (d.count(), d.count()) else {
        return;
    };
    let mut times = Vec::new();
    let mut rows: Vec<Vec<f32>> = Vec::new();
    for _ in 0..count.min(*left) {
        let Some((time, rest)) = d.0.split_first() else {
            break;
        };
        d.0 = rest;
        let own = d.count().and_then(|k| d.0.split_at_checked(k));
        let Some((own, rest)) = own else { break };
        d.0 = rest;
        let time = *time as f32;
        if times.last().is_none_or(|t| *t < time) {
            times.push(time);
            rows.push(own.iter().map(|v| *v as f32).collect());
        }
    }
    *left -= rows.len();
    let mut put = |part, width: usize, of: &dyn Fn(&[f32]) -> Vec<f32>| {
        out.push(Track::Part {
            joint,
            part,
            keys: Keys {
                times: times.clone(),
                values: rows.iter().flat_map(|r| of(r)).collect(),
                width,
                how: How::Line,
            },
        });
    };
    let all = |n: usize| rows.iter().all(|r| r.len() >= n);
    match kind {
        // w x y z, the other way round.
        0 if all(4) => put(Part::Turn, 4, &|r| vec![-r[1], -r[2], -r[3], r[0]]),
        1 if all(3) => put(Part::Size, 3, &|r| r[..3].to_vec()),
        2 if all(3) => put(Part::Move, 3, &|r| r[..3].to_vec()),
        3 | 4 if all(16) => {
            let of = |r: &[f32]| r.first_chunk().map(|m| Place::of(&affine_rows(m)));
            let of = |r: &[f32]| of(r).unwrap_or(Place::new([0.0; 3], [0.0, 0.0, 0.0, 1.0]));
            put(Part::Move, 3, &|r| of(r).at.to_vec());
            put(Part::Turn, 4, &|r| of(r).turn.to_vec());
            put(Part::Size, 3, &|r| of(r).size.to_vec());
        }
        _ => {}
    }
}

impl<'a> Reader<'a> {
    /// Hands a mesh on, held by its frame or its skin.
    pub(super) fn put(
        &mut self,
        mesh: &'a Node,
        frame: Option<&'a Node>,
        p: &Poly<'_>,
        m: &Affine,
        positions: &[[f32; 3]],
    ) -> Result<()> {
        let Some(rig) = &mut self.rig else {
            return emit(&mut self.b, p, m);
        };
        let joint = rig.joint(frame);
        let skin = rig.skin(mesh, joint, positions.len());
        let first = self.b.vertex_count();
        self.b.own = Some(Default::default());
        emit(&mut self.b, p, m)?;
        let none = (&[][..], Vec::new());
        self.b
            .hold(first, positions, joint, none, |from| match &skin {
                Some((skin, links)) => {
                    let of = |v: &u32| links.get(*v as usize).cloned().unwrap_or_default();
                    Hold::skin(*skin, from.iter().map(of))
                }
                None => Hold::Joint(joint),
            });
        Ok(())
    }
}
