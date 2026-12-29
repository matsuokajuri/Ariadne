//! What moves in a COLLADA document: nodes whose transforms are animated, skins and morphs
//! (`library_controllers`), and the animations with their clips. A node's transform is a list
//! of steps, any of which may have curves, so it is worked out at even times and kept whole.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::{Doc, IDENT, M4, MAX_NODE_VISITS, floats, inputs, mul, step};
use crate::Result;
use crate::bones::{MOST, Place};
use crate::builder::{Affine, Builder};
use crate::motion::{Clip, Hold, How, Keys, Local, Motion, Shape, Skin, Track, slerp};
use crate::poly::{Poly, emit};
use crate::xml::Node;

/// Looks at the curves in a second.
const RATE: f64 = 30.0;

pub(super) struct Rig<'a> {
    motion: Motion,
    /// The joint of a node where it stands first.
    joints: HashMap<*const Node, u32>,
    channels: Vec<Channel<'a>>,
    clips: Vec<Span>,
    /// Pieces with shapes: their joint, weights at rest and the names these go by.
    shaped: Vec<(u32, Vec<f32>, Vec<String>)>,
}

struct Channel<'a> {
    /// The animations it is in, innermost first.
    within: Vec<&'a str>,
    to: Target<'a>,
    curve: Rc<Curve>,
}

enum Target<'a> {
    /// One of a node's steps, or one number of it.
    Step(&'a Node, usize, Option<usize>),
    /// Weights of shapes by the name of their list, or one of them.
    Weight(String, Option<usize>),
}

struct Span {
    name: String,
    /// All when there are none.
    of: Vec<String>,
    time: Option<(f64, f64)>,
}

/// How a geometry is held: by a node alone, or by a skin; and its shapes.
#[derive(Default)]
pub(super) struct Held {
    pub joint: u32,
    /// A skin with the joints that pull at every position.
    #[allow(clippy::type_complexity)]
    skin: Option<(u32, Vec<Vec<(u32, f32)>>)>,
    shapes: Vec<Shape>,
    weights: Vec<f32>,
}

impl<'a> Doc<'a> {
    /// Finds out whether anything moves, and gives every node its joint.
    pub(super) fn plant(&mut self, root: &'a Node, scene: &'a Node, top: &M4) {
        let mut channels = Vec::new();
        if let Some(l) = root.child("library_animations") {
            for a in l.all("animation") {
                self.channels(a, &mut Vec::new(), &mut channels);
            }
        }
        if channels.is_empty() && root.child("library_controllers").is_none() {
            return;
        }
        let mut clips = Vec::new();
        let own = root.child("library_animation_clips");
        for c in own.iter().flat_map(|l| l.all("animation_clip")) {
            let num = |n: &str| c.attr(n).and_then(|v| v.trim().parse::<f64>().ok());
            let urls = c.all("instance_animation").filter_map(|i| i.attr("url"));
            clips.push(Span {
                name: c.attr("name").or(c.attr("id")).unwrap_or("").to_owned(),
                of: urls.map(|u| u.trim_start_matches('#').to_owned()).collect(),
                time: num("end").map(|e| (num("start").unwrap_or(0.0), e)),
            });
        }
        let mut rig = Rig {
            motion: Motion::default(),
            joints: HashMap::new(),
            channels,
            clips,
            shaped: Vec::new(),
        };
        rig.motion.joint(None, Local::Whole(affine(top)));
        for n in scene.all("node") {
            self.stand(&mut rig, n, 0, 0);
        }
        self.rig = Some(rig);
    }

    /// Visits the nodes in the same order as [`Doc::node`]: the joint's number is that of
    /// the visit.
    fn stand(&self, rig: &mut Rig<'a>, n: &'a Node, parent: u32, depth: usize) {
        if depth > 128 || rig.motion.joints.len() > MAX_NODE_VISITS {
            return;
        }
        let rest = Local::Whole(affine(&super::node_transform(n)));
        let own = rig.motion.joint(Some(parent), rest);
        rig.joints.entry(std::ptr::from_ref(n)).or_insert(own);
        for c in &n.children {
            match c.name.as_str() {
                "instance_node" => {
                    if let Some(t) = c.attr("url").and_then(|u| self.by_url(u)) {
                        self.stand(rig, t, own, depth + 1);
                    }
                }
                "node" => self.stand(rig, c, own, depth + 1),
                _ => {}
            }
        }
    }

    fn channels(&mut self, a: &'a Node, within: &mut Vec<&'a str>, out: &mut Vec<Channel<'a>>) {
        if within.len() > 64 {
            return;
        }
        within.push(a.attr("id").unwrap_or(""));
        for c in a.all("channel") {
            let curve = c.attr("source").and_then(|u| self.curve(u));
            let to = c.attr("target").and_then(|t| self.target(t));
            if let (Some(curve), Some(to)) = (curve, to) {
                out.push(Channel {
                    within: within.clone(),
                    to,
                    curve: Rc::new(curve),
                });
            }
        }
        for c in a.all("animation") {
            self.channels(c, within, out);
        }
        within.pop();
    }

    fn target(&self, t: &str) -> Option<Target<'a>> {
        // `id/sid/sid.X`, `id/sid(3)`, `id(3)`.
        let cut = t.rfind('/').map_or(0, |i| i + 1);
        let end = t[cut..].find(['.', '(']).map_or(t.len(), |i| cut + i);
        let (path, member) = t.split_at(end);
        let member = match member.strip_prefix('.') {
            Some("X" | "R" | "U") => Some(0),
            Some("Y" | "G" | "V") => Some(1),
            Some("Z" | "B") => Some(2),
            Some("W" | "A" | "ANGLE") => Some(3),
            _ => {
                let n = member
                    .split(['(', ')'])
                    .filter_map(|n| n.trim().parse().ok());
                match n.collect::<Vec<usize>>()[..] {
                    [i] => Some(i),
                    // Of a matrix the column, then the row.
                    [c, r] => Some(r.checked_mul(4)?.checked_add(c)?),
                    _ => None,
                }
            }
        };
        let mut parts = path.split('/').filter(|p| *p != ".");
        let id = parts.next()?;
        let mut at = *self.ids.get(id)?;
        if at.name != "node" {
            // A list of weights by its own name, or by the controller's and its own.
            let name = path.rsplit('/').next().unwrap_or(id);
            return Some(Target::Weight(name.to_owned(), member));
        }
        let parts: Vec<&str> = parts.collect();
        let (last, way) = parts.split_last()?;
        for p in way {
            at = at.children.iter().find(|c| c.attr("sid") == Some(p))?;
        }
        let i = at
            .children
            .iter()
            .position(|c| c.attr("sid") == Some(last))?;
        Some(Target::Step(at, i, member))
    }

    fn curve(&mut self, sampler: &str) -> Option<Curve> {
        let s = self.by_url(sampler)?;
        let ins = inputs(s);
        let mut get = |what: &str| {
            let url = ins.iter().find(|i| i.0 == what).map(|i| i.1.clone());
            url.and_then(|u| self.source(&u))
        };
        let (times, values) = (get("INPUT")?, get("OUTPUT")?);
        let (into, out) = (get("IN_TANGENT"), get("OUT_TANGENT"));
        let wide = values.1;
        let kinds: Vec<How2> = (ins.iter().find(|i| i.0 == "INTERPOLATION"))
            .and_then(|i| self.by_url(&i.1))
            .and_then(|n| n.child("Name_array"))
            .map(|n| {
                let words = n.text_trim().split_ascii_whitespace();
                words
                    .map(|w| match w {
                        "STEP" => How2::Step,
                        "BEZIER" => How2::Bezier,
                        "HERMITE" => How2::Hermite,
                        _ => How2::Line,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let n = times.0.len().min(values.0.len() / wide);
        let sound = times.0[..n].is_sorted() && times.0[..n].iter().all(|t| t.is_finite());
        if n == 0 || !sound {
            return None;
        }
        let tangents = |t: Option<Rc<(Vec<f32>, usize)>>| {
            t.filter(|t| t.0.len() / t.1 >= n && (t.1 == wide || t.1 == 2 * wide))
        };
        Some(Curve {
            times: times.0[..n].to_vec(),
            values,
            kinds,
            into: tangents(into),
            out: tangents(out),
        })
    }

    /// Reads a controller and those it is put on: the geometry at the bottom, and what holds
    /// it. None when it is not all there.
    pub(super) fn controlled(&mut self, c: &'a Node, joint: u32) -> Option<(&'a Node, Held)> {
        let mut held = Held {
            joint,
            ..Held::default()
        };
        let mut url = c.attr("url")?.to_owned();
        for _ in 0..8 {
            let n = self.by_url(&url)?;
            if n.name == "geometry" {
                return Some((n, held));
            }
            if let Some(s) = n.child("skin") {
                held.skin = self.skin(c, s, joint);
                held.skin.as_ref()?;
                url = s.attr("source")?.to_owned();
            } else {
                let m = n.child("morph")?;
                url = m.attr("source")?.to_owned();
                self.morph(m, &url, &mut held);
            }
        }
        None
    }

    #[allow(clippy::type_complexity)]
    fn skin(&mut self, c: &Node, s: &Node, own: u32) -> Option<(u32, Vec<Vec<(u32, f32)>>)> {
        let ins = inputs(s.child("joints")?);
        let find = |what: &str| ins.iter().find(|i| i.0 == what).map(|i| i.1.clone());
        let names = self.by_url(&find("JOINT")?)?;
        let by_id = names.child("IDREF_array");
        let list = by_id.or(names.child("Name_array"))?.text_trim();
        let back = self.source(&find("INV_BIND_MATRIX")?)?;
        let shape = s.child("bind_shape_matrix").map(|m| floats(m.text_trim()));
        let shape = shape.and_then(|v| matrix(&v)).unwrap_or(IDENT);
        // Where the skeleton starts, when it is said.
        let roots: Vec<&Node> = c
            .all("skeleton")
            .filter_map(|s| self.by_url(s.text_trim()))
            .collect();
        let rig = self.rig.as_mut()?;
        let by_sid = |sid: &str| {
            let below = roots.iter().find_map(|r| {
                let mut all = vec![*r];
                r.descendants("node", &mut all);
                let hit = all.into_iter().find(|n| n.attr("sid") == Some(sid));
                hit.map(std::ptr::from_ref)
            });
            let any = || {
                let mut hit = self.ids.values().filter(|n| n.name == "node");
                hit.find(|n| n.attr("sid") == Some(sid) || n.attr("name") == Some(sid))
                    .map(|n| std::ptr::from_ref(*n))
            };
            below.or_else(any)
        };
        let mut skin = Skin::default();
        for (i, name) in list.split_ascii_whitespace().enumerate() {
            let of_id = || self.ids.get(name).map(|n| std::ptr::from_ref(*n));
            let node = match by_id.is_some() {
                true => of_id(),
                false => by_sid(name).or_else(of_id),
            };
            let joint = node.and_then(|n| rig.joints.get(&n).copied())?;
            let m = matrix(back.0.get(16 * i..)?)?;
            skin.joints.push(joint);
            skin.inverse.push(affine(&mul(&m, &shape)));
        }
        // What nothing pulls at stays with the node.
        let rest = skin.joints.len() as u32;
        skin.joints.push(own);
        skin.inverse.push(affine(&shape));
        let w = s.child("vertex_weights")?;
        let ins = inputs(w);
        let at = |what: &str| ins.iter().find(|i| i.0 == what).map(|i| i.2);
        let (j_at, w_at) = (at("JOINT")?, at("WEIGHT")?);
        let stride = ins.iter().map(|i| i.2 + 1).max()?;
        let url = ins.iter().find(|i| i.0 == "WEIGHT").map(|i| i.1.clone())?;
        let weights = self.source(&url)?;
        let counts: Vec<usize> = super::nums(w.child("vcount")?.text_trim());
        let v: Vec<i64> = super::nums(w.child("v")?.text_trim());
        let mut rows = v.chunks_exact(stride);
        let mut links = Vec::with_capacity(counts.len());
        for n in counts {
            let one = |row: &[i64]| {
                let much = usize::try_from(row[w_at]).ok()?;
                let much = *weights.0.get(much * weights.1)?;
                // No joint: the shape as it was bound.
                let j = u32::try_from(row[j_at]).unwrap_or(rest);
                (much > 0.0 && j <= rest).then_some((j, much))
            };
            let own: Vec<_> = rows.by_ref().take(n).filter_map(one).collect();
            links.push(match own.is_empty() {
                true => vec![(rest, 1.0)],
                false => own,
            });
        }
        let rig = self.rig.as_mut()?;
        rig.motion.skins.push(skin);
        Some((rig.motion.skins.len() as u32 - 1, links))
    }

    fn positions(&mut self, geometry: &Node) -> Option<Rc<(Vec<f32>, usize)>> {
        let mesh = geometry.child("mesh").or(geometry.child("convex_mesh"))?;
        let ins = inputs(mesh.child("vertices")?);
        let url = ins.iter().find(|i| i.0 == "POSITION")?.1.clone();
        self.source(&url)
    }

    fn morph(&mut self, m: &Node, base: &str, held: &mut Held) {
        let Some(ins) = m.child("targets").map(inputs) else {
            return;
        };
        let find = |what: &str| ins.iter().find(|i| i.0 == what).map(|i| i.1.clone());
        let list = find("MORPH_TARGET").and_then(|u| self.by_url(&u));
        let list = list.and_then(|n| n.child("IDREF_array").or(n.child("Name_array")));
        let base = self.by_url(base).filter(|n| n.name == "geometry");
        let (Some(list), Some(base)) = (list, base.and_then(|b| self.positions(b))) else {
            return;
        };
        let weights = find("MORPH_WEIGHT");
        let much = weights.as_ref().and_then(|u| self.source(u));
        let relative = m.attr("method") == Some("RELATIVE");
        for (i, id) in list.text_trim().split_ascii_whitespace().enumerate() {
            let there = self.ids.get(id).copied().and_then(|g| self.positions(g));
            let Some(there) = there.filter(|t| t.0.len() == base.0.len() && t.1 >= 3) else {
                // Its number still counts.
                held.shapes.push(Shape::default());
                held.weights.push(0.0);
                continue;
            };
            let off = there.0.chunks(there.1).zip(base.0.chunks(base.1));
            let off = off
                .filter(|(a, b)| a.len() >= 3 && b.len() >= 3)
                .map(|(a, b)| [0, 1, 2].map(|k| if relative { a[k] } else { a[k] - b[k] }));
            held.shapes.push(Shape::of(&off.collect::<Vec<_>>(), None));
            let much = much.as_ref().and_then(|m| m.0.get(i * m.1)).copied();
            held.weights.push(much.unwrap_or(0.0));
        }
        // An animation may name the source or the list of numbers in it.
        let source = weights.and_then(|u| self.by_url(&u));
        let list = source.and_then(|s| s.child("float_array"));
        let names = [source, list].into_iter().flatten();
        let names = names.filter_map(|n| n.attr("id").or(n.attr("sid")));
        let names = names.map(str::to_owned).collect();
        if let Some(rig) = &mut self.rig {
            // A joint of its own, so that others under the node have theirs.
            held.joint = rig
                .motion
                .joint(Some(held.joint), Local::Whole(Affine::IDENTITY));
            rig.shaped.push((held.joint, held.weights.clone(), names));
        }
    }

    /// Hands a surface on, held as `held` says.
    pub(super) fn put(
        &mut self,
        b: &mut Builder,
        p: &Poly<'_>,
        xf: &Affine,
        positions: &[[f32; 3]],
        held: Option<&Held>,
    ) -> Result<()> {
        let Some(held) = held else {
            return emit(b, p, xf);
        };
        let first = b.vertex_count();
        b.own = Some(Default::default());
        emit(b, p, xf)?;
        let shapes = (&held.shapes[..], held.weights.clone());
        b.hold(first, positions, held.joint, shapes, |from| {
            match &held.skin {
                Some((skin, links)) => {
                    let of = |v: &u32| links.get(*v as usize).cloned().unwrap_or_default();
                    Hold::skin(*skin, from.iter().map(of))
                }
                None => Hold::Joint(held.joint),
            }
        });
        Ok(())
    }

    /// Whether a node's place is animated.
    pub(super) fn moved(&self, n: &Node) -> bool {
        self.rig
            .iter()
            .flat_map(|r| &r.channels)
            .any(|c| match c.to {
                Target::Step(at, ..) => std::ptr::eq(at, n),
                Target::Weight(..) => false,
            })
    }

    pub(super) fn held(joint: u32) -> Held {
        Held {
            joint,
            ..Held::default()
        }
    }
}

pub(super) fn affine(m: &M4) -> Affine {
    Affine([m[0], m[1], m[2]])
}

fn matrix(v: &[f32]) -> Option<M4> {
    let v = v.first_chunk::<16>()?;
    let row = |r: usize| [0, 1, 2, 3].map(|c| f64::from(v[r * 4 + c]));
    Some([row(0), row(1), row(2), row(3)])
}

#[derive(Clone, Copy, PartialEq)]
enum How2 {
    Step,
    Line,
    Bezier,
    Hermite,
}

struct Curve {
    times: Vec<f32>,
    /// As many numbers for each time as the second says.
    values: Rc<(Vec<f32>, usize)>,
    kinds: Vec<How2>,
    into: Option<Rc<(Vec<f32>, usize)>>,
    out: Option<Rc<(Vec<f32>, usize)>>,
}

impl Curve {
    fn changes(&self) -> bool {
        let (v, w) = (&self.values.0, self.values.1);
        (w..self.times.len() * w).any(|i| (v[i] - v[i - w]).abs() > 1e-6)
    }

    fn at(&self, t: f64) -> Vec<f64> {
        let wide = self.values.1;
        let row = |i: usize| &self.values.0[i * wide..(i + 1) * wide];
        let plain = |i: usize| row(i).iter().map(|v| f64::from(*v)).collect::<Vec<f64>>();
        let i = self.times.partition_point(|k| f64::from(*k) <= t);
        if i == 0 {
            return plain(0);
        }
        if i == self.times.len() {
            return plain(i - 1);
        }
        let (a, b) = (i - 1, i);
        let (ta, tb) = (f64::from(self.times[a]), f64::from(self.times[b]));
        let k = if tb > ta { (t - ta) / (tb - ta) } else { 0.0 };
        let how = self.kinds.get(a).copied().unwrap_or(How2::Line);
        let tangents = self.out.as_ref().zip(self.into.as_ref());
        match (how, tangents) {
            (How2::Step, _) => plain(a),
            (How2::Bezier | How2::Hermite, Some((out, into))) => {
                let part = |c: usize| {
                    let (p, q) = (f64::from(row(a)[c]), f64::from(row(b)[c]));
                    // A time and a value for each number, or a value alone.
                    let get = |t: &(Vec<f32>, usize), i: usize, even: f64| {
                        let at = i * t.1;
                        let v = |n: usize| f64::from(t.0[at + n]);
                        match t.1 == 2 * wide {
                            true => (v(2 * c), v(2 * c + 1)),
                            false => (even, v(c)),
                        }
                    };
                    let third = (tb - ta) / 3.0;
                    let (mut x1, mut y1) = get(out, a, ta + third);
                    let (mut x2, mut y2) = get(into, b, tb - third);
                    if how == How2::Hermite {
                        let long = out.1 == 2 * wide;
                        (x1, y1) = (if long { ta + x1 / 3.0 } else { x1 }, p + y1 / 3.0);
                        (x2, y2) = (if long { tb - x2 / 3.0 } else { x2 }, q - y2 / 3.0);
                    }
                    bezier(
                        t,
                        [ta, x1.clamp(ta, tb), x2.clamp(ta, tb), tb],
                        [p, y1, y2, q],
                    )
                };
                (0..wide).map(part).collect()
            }
            _ if wide == 16 => between(&plain(a), &plain(b), k),
            _ => {
                let both = plain(a).into_iter().zip(plain(b));
                both.map(|(a, b)| a + (b - a) * k).collect()
            }
        }
    }
}

/// A Bézier curve's value where its time is `t`.
fn bezier(t: f64, x: [f64; 4], y: [f64; 4]) -> f64 {
    let at = |c: [f64; 4], s: f64| {
        let r = 1.0 - s;
        r * r * r * c[0] + 3.0 * r * r * s * c[1] + 3.0 * r * s * s * c[2] + s * s * s * c[3]
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..30 {
        let s = (low + high) / 2.0;
        if at(x, s) < t {
            low = s;
        } else {
            high = s;
        }
    }
    at(y, (low + high) / 2.0)
}

/// From one matrix to another: moved, turned and sized evenly where they are made of that.
fn between(a: &[f64], b: &[f64], k: f64) -> Vec<f64> {
    let whole = |v: &[f64]| {
        let row = |r: usize| [0, 1, 2, 3].map(|c| v[r * 4 + c]);
        Affine([row(0), row(1), row(2)])
    };
    let (x, y) = (Place::of(&whole(a)), Place::of(&whole(b)));
    let plain = |p: &Place, v: &[f64]| {
        let back = p.local().affine();
        let size = v[..12].iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let off = back.0.iter().flatten().zip(v).map(|(a, b)| (a - b).abs());
        off.fold(0.0, f64::max) <= 1e-3 * size
    };
    if !plain(&x, a) || !plain(&y, b) {
        return a.iter().zip(b).map(|(a, b)| a + (b - a) * k).collect();
    }
    let f = k as f32;
    let mix = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f);
    let m = Place {
        at: mix(x.at, y.at),
        turn: slerp(x.turn, y.turn, f),
        size: mix(x.size, y.size),
    };
    let mut out = m.local().affine().0.as_flattened().to_vec();
    out.extend([0.0, 0.0, 0.0, 1.0]);
    out
}

impl Rig<'_> {
    /// Puts it all into the builder.
    pub(super) fn done(mut self, b: &mut Builder) {
        b.animated |= self.channels.iter().any(|c| c.curve.changes());
        let held = b.motion.take();
        if held.is_none() && !b.strokes.tied() {
            return;
        }
        self.motion.pieces = held.map(|m| m.pieces).unwrap_or_default();
        if self.clips.is_empty() {
            self.clips.push(Span {
                name: String::new(),
                of: Vec::new(),
                time: None,
            });
        }
        let mut left = MOST / 2;
        for s in std::mem::take(&mut self.clips) {
            if let Some(c) = self.clip(&s, &mut left) {
                self.motion.clips.push(c);
            }
        }
        b.motion = Some(self.motion);
    }

    fn clip(&self, s: &Span, left: &mut usize) -> Option<Clip> {
        let inside =
            |c: &&Channel| s.of.is_empty() || c.within.iter().any(|w| s.of.iter().any(|o| o == w));
        let own: Vec<&Channel> = self.channels.iter().filter(inside).collect();
        let ends = own
            .iter()
            .map(|c| (c.curve.times[0], *c.curve.times.last().unwrap_or(&0.0)));
        let (first, last) = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        let (start, end) = s.time.unwrap_or((first.into(), last.into()));
        let long = end - start;
        if long.is_nan() || long <= 0.0 || !own.iter().any(|c| c.curve.changes()) {
            return None;
        }
        // The nodes that move, each with the steps of its transform.
        let mut nodes: Vec<&Node> = Vec::new();
        let mut seen = HashSet::new();
        for c in &own {
            if let Target::Step(n, ..) = c.to
                && self.joints.contains_key(&std::ptr::from_ref(n))
                && seen.insert(std::ptr::from_ref(n))
            {
                nodes.push(n);
            }
        }
        let looks = long * RATE * nodes.len().max(1) as f64;
        let rate = (RATE * *left as f64 / looks.max(1.0)).min(RATE);
        let count = (long * rate).ceil() as usize + 1;
        *left = left.saturating_sub(count * nodes.len());
        let time = |k: usize| (start + k as f64 / rate).min(end);
        let mut tracks = Vec::new();
        for n in nodes {
            let on = |c: &&&Channel| matches!(c.to, Target::Step(m, ..) if std::ptr::eq(m, n));
            let curves: Vec<_> = own.iter().filter(on).collect();
            let mut steps: Vec<(&str, Vec<f64>)> = n
                .children
                .iter()
                .map(|c| {
                    let v = floats(c.text_trim()).into_iter().map(f64::from);
                    (c.name.as_str(), v.collect())
                })
                .collect();
            let mut at = Vec::with_capacity(count);
            for k in 0..count {
                for c in &curves {
                    let Target::Step(_, i, part) = c.to else {
                        continue;
                    };
                    let v = c.curve.at(time(k));
                    match part {
                        Some(p) => {
                            if let (Some(to), Some(v)) = (steps[i].1.get_mut(p), v.first()) {
                                *to = *v;
                            }
                        }
                        None => steps[i].1 = v,
                    }
                }
                let all = steps.iter().filter_map(|(n, v)| step(n, v));
                let m = all.fold(IDENT, |a, b| mul(&a, &b));
                at.push(std::array::from_fn(|i| m[i / 4][i % 4] as f32));
            }
            tracks.push(Track::Baked {
                joint: self.joints[&std::ptr::from_ref(n)],
                rate: rate as f32,
                at,
            });
        }
        for (joint, rest, names) in &self.shaped {
            let to = |c: &&Channel| match &c.to {
                Target::Weight(n, part) if names.contains(n) => Some((*part, c.curve.clone())),
                _ => None,
            };
            let curves: Vec<_> = own.iter().filter_map(to).collect();
            if curves.is_empty() {
                continue;
            }
            let mut values = Vec::with_capacity(count * rest.len());
            for k in 0..count {
                let mut w = rest.clone();
                for (part, c) in &curves {
                    let first = part.unwrap_or(0);
                    for (to, v) in w.iter_mut().skip(first).zip(c.at(time(k))) {
                        *to = v as f32;
                    }
                }
                values.extend(w);
            }
            tracks.push(Track::Shapes {
                joint: *joint,
                keys: Keys {
                    times: (0..count).map(|k| (k as f64 / rate) as f32).collect(),
                    values,
                    width: rest.len(),
                    how: How::Line,
                },
            });
        }
        Some(Clip::of(&*s.name, long as f32, tracks))
    }
}

#[cfg(test)]
mod tests;
