//! What is done to a mesh before it is shown: Blender keeps these steps ("modifiers") beside
//! the mesh as it was made. Those that shape a model most are done here, the others counted.

use std::collections::HashMap;

use super::file::View;
use super::scene::Scene;
use super::shape::{Edge, Shape};
use crate::builder::Affine;

/// Points a mesh may come to by being repeated.
const MOST: usize = 20_000_000;

/// What is left for the end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Rest {
    /// The mesh is the cage of a smooth surface.
    pub smooth: bool,
    /// Points only one face has stay corners.
    pub square: bool,
    /// Steps that were not done.
    pub left: usize,
}

const VIEW: i64 = 1;
const RENDER: i64 = 2;

/// Does the steps of `ob` to its mesh.
pub(super) fn all(scene: &Scene<'_, '_>, ob: &View<'_, '_>, s: &mut Shape) -> Rest {
    let mut rest = Rest::default();
    // Moved by the bones it hangs from, without a step that says so.
    if ob.int("partype") == 4
        && let Some(bones) = ob.to("parent")
        && !ob.list("modifiers").iter().any(|m| kind(m) == 8)
    {
        bend(scene, ob, &bones, s);
    }
    for m in ob.list("modifiers") {
        let base = m.own("modifier").unwrap_or(m);
        let mode = base.int("mode");
        if mode & (VIEW | RENDER) == 0 {
            continue;
        }
        match kind(&m) {
            1 => {
                let levels = m.int("levels").max(m.int("renderLevels"));
                if levels > 0 && m.int("subdivType") == 0 {
                    rest.smooth = true;
                    rest.square = m.int("boundary_smooth") == 1;
                }
            }
            5 => rest.left += usize::from(!mirror(scene, ob, &m, s)),
            8 => {
                if let Some(bones) = m.to("object") {
                    bend(scene, ob, &bones, s);
                }
            }
            12 => rest.left += usize::from(!repeat(scene, ob, &m, s)),
            13 => {
                let flags = m.int("flags");
                if flags & 2 != 0 {
                    s.angle = Some(m.num("split_angle") as f32);
                }
                if flags & 4 == 0 {
                    s.edges.iter_mut().for_each(|e| e.sharp = false);
                }
            }
            33 => thicken(&m, s),
            57 => match smoothing(&m) {
                Some(angle) => s.angle = Some(angle),
                None => rest.left += 1,
            },
            // Of the way it moves, of its triangles or its weights: nothing to see.
            0
            | 4
            | 6
            | 10
            | 15
            | 19
            | 22
            | 23
            | 26
            | 30
            | 32
            | 36..=38
            | 40
            | 44
            | 45
            | 49
            | 50
            | 54
            | 55 => {}
            _ => rest.left += 1,
        }
    }
    rest
}

fn kind(m: &View<'_, '_>) -> i64 {
    m.own("modifier").unwrap_or(*m).int("type")
}

/// Blender's own node group for smoothing by angle, which took the place of a setting.
fn smoothing(m: &View<'_, '_>) -> Option<f32> {
    let name = m.to("node_group")?.title();
    let known = ["Smooth by Angle", "Auto Smooth"];
    known.iter().any(|k| name.starts_with(k)).then_some(())?;
    let own = m.own("settings").and_then(|s| s.to("properties"));
    let own = own.map(|p| p.own("data").map(|d| d.list("group")).unwrap_or_default());
    // The angle is the only number among its inputs; as bits in a whole number.
    let angle = own.unwrap_or_default().into_iter().find_map(|p| {
        let bits = p.own("data")?.int("val") as i32;
        (p.int("type") == 2).then(|| f32::from_bits(bits as u32))
    });
    let good = |a: &f32| (0.0..=3.2).contains(a);
    Some(angle.filter(good).unwrap_or(30f32.to_radians()))
}

impl Shape {
    /// Adds the mesh once more: the points of `like` moved, each number of a point put
    /// through `to` (where some are shared), faces turned round when `turned`.
    fn add(&mut self, like: &Shape, at: &[[f32; 3]], to: &[u32], turned: bool) {
        // Points that are kept get numbers of their own.
        let mut new = vec![0; to.len()];
        for (i, t) in to.iter().enumerate() {
            new[i] = *t;
            if *t == u32::MAX {
                new[i] = self.at.len() as u32;
                self.at.push(at[i]);
                if let Some(w) = like.weights.get(i) {
                    self.weights.push(w.clone());
                }
            }
        }
        for r in like.runs() {
            let own: Vec<usize> = match turned {
                true => std::iter::once(r.start)
                    .chain((r.start + 1..r.end).rev())
                    .collect(),
                false => r.collect(),
            };
            for c in own {
                self.corners.push(new[like.corners[c] as usize]);
                self.uvs.extend(like.uvs.get(c));
                self.colours.extend(like.colours.get(c));
            }
        }
        self.counts.extend(&like.counts);
        self.slots.extend(&like.slots);
        self.round.extend(&like.round);
        self.edges.extend(like.edges.iter().map(|e| Edge {
            ends: e.ends.map(|v| new[v as usize]),
            ..*e
        }));
    }
}

fn moved(at: &[[f32; 3]], by: &Affine) -> Vec<[f32; 3]> {
    at.iter().map(|p| by.point(*p)).collect()
}

fn shift(by: [f64; 3]) -> Affine {
    let mut a = Affine::IDENTITY;
    for (row, by) in a.0.iter_mut().zip(by) {
        row[3] = by;
    }
    a
}

fn mirror(scene: &Scene<'_, '_>, ob: &View<'_, '_>, m: &View<'_, '_>, s: &mut Shape) -> bool {
    let flag = m.int("flag");
    let mut axes = [flag & 8 != 0, flag & 16 != 0, flag & 32 != 0];
    if axes == [false; 3] {
        axes[(m.int("axis").clamp(0, 2)) as usize] = true;
    }
    // Across another object: its place seen from this one.
    let own = scene.world(ob);
    let other = m.to("mirror_ob").map(|o| scene.world(&o));
    let frame = match (own.inverse(), other) {
        (Some(back), Some(other)) => back.then_after(&other),
        _ => Affine::IDENTITY,
    };
    let Some(back) = frame.inverse() else {
        return false;
    };
    let near = if flag & 128 == 0 {
        m.num("tolerance") as f32
    } else {
        -1.0
    };
    for (k, _) in axes.iter().enumerate().filter(|a| *a.1) {
        if s.at.len() * 2 > MOST {
            return false;
        }
        let mut turn = Affine::IDENTITY;
        turn.0[k][k] = -1.0;
        let by = frame.then_after(&turn).then_after(&back);
        let at = moved(&s.at, &by);
        let mut to = vec![u32::MAX; at.len()];
        for (i, (a, b)) in at.iter().zip(&mut s.at).enumerate() {
            let far = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
            if far <= near {
                // On the mirror: one point for both sides.
                *b = [0, 1, 2].map(|k| (a[k] + b[k]) / 2.0);
                to[i] = i as u32;
            }
        }
        let like = s.clone();
        let corners = s.corners.len();
        s.add(&like, &at, &to, true);
        // Texture coordinates may be mirrored too, and moved.
        let by = |n: &str, i: usize| m.nums(n).get(i).copied().unwrap_or(0.0) as f32;
        for uv in s.uvs.iter_mut().skip(corners) {
            for (i, bit) in [2, 4].into_iter().enumerate() {
                if flag & bit != 0 {
                    // The second is held upside down here.
                    let off = by("uv_offset", i);
                    uv[i] = 1.0 - uv[i] + if i == 0 { off } else { -off };
                }
                let off = by("uv_offset_copy", i);
                uv[i] += if i == 0 { off } else { -off };
            }
        }
        // Groups are named after their side.
        let swap = scene.sides(ob);
        for w in s.weights.iter_mut().skip(like.at.len()).flatten() {
            w.0 = swap.get(&w.0).copied().unwrap_or(w.0);
        }
    }
    // Cutting off what is past the mirror is not done.
    flag & (256 | 512 | 1024) == 0
}

fn repeat(scene: &Scene<'_, '_>, ob: &View<'_, '_>, m: &View<'_, '_>, s: &mut Shape) -> bool {
    let kinds = m.int("offset_type");
    let mut by = [0.0; 3];
    if kinds & 1 != 0 {
        by = m.three("offset").unwrap_or_default();
    }
    if kinds & 2 != 0 {
        let by_size = m.three("scale").unwrap_or_default();
        for k in 0..3 {
            let all = || s.at.iter().map(|p| f64::from(p[k]));
            let long = all().fold(f64::MIN, f64::max) - all().fold(f64::MAX, f64::min);
            by[k] += by_size[k] * long.max(0.0);
        }
    }
    let mut step = shift(by);
    if kinds & 4 != 0
        && let Some(other) = m.to("offset_ob")
        && let Some(back) = scene.world(ob).inverse()
    {
        step = step.then_after(&back.then_after(&scene.world(&other)));
    }
    let far = (by.iter().map(|c| c * c).sum::<f64>()).sqrt();
    let count = match m.int("fit_type") {
        1 if far > 1e-6 => (m.num("length") / far + 1e-6) as i64 + 1,
        1 => 1,
        // As long as a curve: not measured.
        2 => return false,
        _ => m.int("count"),
    };
    let count = count.max(1) as usize;
    if s.at.len().saturating_mul(count) > MOST {
        return false;
    }
    let like = s.clone();
    let mut place = Affine::IDENTITY;
    for _ in 1..count {
        place = place.then_after(&step);
        let at = moved(&like.at, &place);
        let turned = place.det() < 0.0;
        s.add(&like, &at, &vec![u32::MAX; at.len()], turned);
    }
    // Other objects at both ends.
    !m.set("start_cap") && !m.set("end_cap")
}

/// Gives a surface a back and, around its holes, a rim.
fn thicken(m: &View<'_, '_>, s: &mut Shape) {
    let (thick, side) = (m.num("offset") as f32, m.num("offset_fac") as f32);
    let flag = m.int("flag");
    if thick == 0.0 || s.at.len() * 2 > MOST {
        return;
    }
    let inner = -((1.0 - side) * 0.5) * thick;
    let outer = thick + inner;
    // Which way each point goes: along the faces around it, further where they meet at an
    // angle when the wall is to be even.
    let facing = s.facing();
    let mut way = vec![[0f32; 3]; s.at.len()];
    let mut near: Vec<Vec<u32>> = vec![Vec::new(); s.at.len()];
    let unit = |n: [f32; 3]| {
        let l = n.iter().map(|c| c * c).sum::<f32>().sqrt();
        n.map(|c| if l > 0.0 { c / l } else { 0.0 })
    };
    for (face, r) in s.runs().enumerate() {
        let n = unit(facing[face]);
        for c in r.clone() {
            let v = s.corners[c] as usize;
            let next = |d: usize| s.at[s.corners[r.start + (c - r.start + d) % r.len()] as usize];
            let to = |p: [f32; 3]| unit([0, 1, 2].map(|k| p[k] - s.at[v][k]));
            let (a, b) = (to(next(1)), to(next(r.len() - 1)));
            let turn = (0..3).map(|k| a[k] * b[k]).sum::<f32>();
            let wide = turn.clamp(-1.0, 1.0).acos();
            way[v] = [0, 1, 2].map(|k| way[v][k] + n[k] * wide);
            near[v].push(face as u32);
        }
    }
    let even = flag & 2 != 0;
    for (v, w) in way.iter_mut().enumerate() {
        *w = unit(*w);
        if even && !near[v].is_empty() {
            let along = near[v].iter().map(|f| {
                let n = unit(facing[*f as usize]);
                (0..3).map(|k| n[k] * w[k]).sum::<f32>()
            });
            let mean = along.sum::<f32>() / near[v].len() as f32;
            *w = w.map(|c| c / mean.max(0.2));
        }
    }
    let put = |by: f32| -> Vec<[f32; 3]> {
        let each = s.at.iter().zip(&way);
        each.map(|(p, w)| [0, 1, 2].map(|k| p[k] + w[k] * by))
            .collect()
    };
    let (outer, inner) = (put(outer), put(inner));
    let like = s.clone();
    let first = s.at.len() as u32;
    // Turned round where the wall grows the other way.
    let turned = (thick < 0.0) != (flag & 32 != 0);
    s.at = outer;
    s.add(&like, &inner, &vec![u32::MAX; inner.len()], true);
    let more = m.int("mat_ofs").max(0) as u16;
    let faces = like.counts.len();
    s.slots[faces..].iter_mut().for_each(|slot| *slot += more);
    if flag & 1 != 0 {
        rim(&like, first, m.int("mat_ofs_rim").max(0) as u16, s);
    }
    if turned {
        let runs: Vec<_> = s.runs().collect();
        for r in runs {
            s.corners[r.clone()].reverse();
            if !s.uvs.is_empty() {
                s.uvs[r.clone()].reverse();
            }
            if !s.colours.is_empty() {
                s.colours[r].reverse();
            }
        }
    }
}

/// The one face at an edge, and its two corners there; nothing when there are more.
type Alone = Option<(usize, usize, usize)>;

/// Faces between both sides along edges that only one face had.
fn rim(like: &Shape, first: u32, more: u16, s: &mut Shape) {
    let mut met: HashMap<(u32, u32), Alone> = HashMap::new();
    for (face, r) in like.runs().enumerate() {
        for c in r.clone() {
            let d = if c + 1 == r.end { r.start } else { c + 1 };
            let (a, b) = (like.corners[c], like.corners[d]);
            met.entry((a.min(b), a.max(b)))
                .and_modify(|m| *m = None)
                .or_insert(Some((face, c, d)));
        }
    }
    let mut open: Vec<_> = met.into_values().flatten().collect();
    open.sort_unstable();
    for (face, c, d) in open {
        let (a, b) = (like.corners[c], like.corners[d]);
        s.corners.extend([b, a, a + first, b + first]);
        s.counts.push(4);
        s.slots.push(like.slots[face] + more);
        s.round.push(like.round[face]);
        for i in [d, c, c, d] {
            s.uvs.extend(like.uvs.get(i));
            s.colours.extend(like.colours.get(i));
        }
        // The wall and its rim meet at an edge.
        for ends in [[a, b], [a + first, b + first]] {
            s.edges.push(Edge {
                ends,
                sharp: true,
                crease: 0.0,
            });
        }
    }
}

/// Moves the points with the bones their groups are named after.
fn bend(scene: &Scene<'_, '_>, ob: &View<'_, '_>, bones: &View<'_, '_>, s: &mut Shape) {
    if s.weights.is_empty() {
        return;
    }
    let (Some(skeleton), names) = (scene.skeleton(bones), scene.groups(ob)) else {
        return;
    };
    let (own, theirs) = (scene.world(ob), scene.world(bones));
    let (Some(back), Some(their_back)) = (own.inverse(), theirs.inverse()) else {
        return;
    };
    // From this object's space to the bones' and back again.
    let (into, out) = (their_back.then_after(&own), back.then_after(&theirs));
    let by: Vec<Option<Affine>> = names
        .iter()
        .map(|n| {
            let own = skeleton.get(n)?;
            Some(out.then_after(own).then_after(&into))
        })
        .collect();
    for (p, w) in s.at.iter_mut().zip(&s.weights) {
        let mut sum = [0.0; 3];
        let mut all = 0.0;
        let from = p.map(f64::from);
        for (group, w) in w {
            let Some(Some(by)) = by.get(usize::from(*group)) else {
                continue;
            };
            let to = by.exact(from);
            sum = [0, 1, 2].map(|k| sum[k] + to[k] * f64::from(*w));
            all += f64::from(*w);
        }
        if all > 0.0 {
            *p = sum.map(|c| (c / all) as f32);
        }
    }
}
