//! What scenes with moving parts have in common: surfaces that hang on joints, points that
//! change from key to key, places worked out at certain times.

use std::collections::HashMap;

use rayon::prelude::*;

use crate::Result;
use crate::bones::Place;
use crate::builder::{Affine, Builder, apply3};
use crate::motion::{Frame, Hold, How, Keys, Local, MOST_FLIPPED, Part, Track, slerp};
use crate::poly::{Creases, Poly, along};
use crate::strokes::Still;

/// The joint that something hangs on, and where that is taken to be while the model is made.
pub(crate) type Held = Option<(u32, Affine)>;

/// The joint something at `xf` hangs on, and where it is within that.
pub(crate) fn above(held: Held, xf: &Affine) -> Option<(Option<u32>, Affine)> {
    match held {
        Some((j, at)) => Some((Some(j), at.inverse()?.then_after(xf))),
        None => Some((None, *xf)),
    }
}

/// A surface on a joint of its own.
pub(crate) struct Hung {
    pub joint: u32,
    /// Which points of the file each vertex was made from.
    from: Vec<u32>,
    /// These are points of the smooth surface instead.
    smooth: bool,
}

/// The surface a vertex list was made from, as far as others along it need it.
#[derive(Clone, Copy)]
pub(crate) struct Net<'a> {
    pub mesh: &'a Poly<'a>,
    /// Set when it was made smooth with these.
    pub creases: Option<&'a Creases>,
}

impl Hung {
    /// Values of the file's points for all vertices, smoothed along with a smooth surface.
    /// None when there are not enough.
    pub fn spread(&self, net: Net<'_>, all: &[[f32; 3]]) -> Option<Vec<[f32; 3]>> {
        if !self.smooth {
            let at = |i: &u32| all.get(*i as usize).copied();
            return self.from.iter().map(at).collect();
        }
        if all.len() < net.mesh.positions.len() {
            return None;
        }
        let own = |i: usize| [all[i][0], all[i][1], all[i][2], 0.0].map(f64::from);
        let made = along(net.mesh, net.creases?, own)?;
        let at = |i: &u32| {
            made.get(*i as usize)
                .map(|v| [0, 1, 2].map(|k| v[k] as f32))
        };
        self.from.iter().map(at).collect()
    }

    /// The same for what pulls at each point.
    pub fn pulls(&self, net: Net<'_>, all: &[Vec<(u32, f32)>]) -> Option<Vec<Vec<(u32, f32)>>> {
        if !self.smooth {
            let at = |i: &u32| all.get(*i as usize).cloned();
            return self.from.iter().map(at).collect();
        }
        if all.len() < net.mesh.positions.len() {
            return None;
        }
        let creases = net.creases?;
        let mut joints: Vec<u32> = all.iter().flatten().map(|l| l.0).collect();
        joints.sort_unstable();
        joints.dedup();
        // Four at a time.
        let made: Option<Vec<Vec<[f64; 4]>>> = (joints.par_chunks(4))
            .map(|own| {
                let much = |i: usize| {
                    let mut v = [0.0; 4];
                    for (j, w) in &all[i] {
                        if let Some(k) = own.iter().position(|o| o == j) {
                            v[k] += f64::from(*w);
                        }
                    }
                    v
                };
                along(net.mesh, creases, much)
            })
            .collect();
        let made = made?;
        let at = |i: &u32| {
            let each = joints.chunks(4).zip(&made).flat_map(|(own, made)| {
                let v = made.get(*i as usize).copied().unwrap_or_default();
                own.iter().copied().zip(v)
            });
            each.filter(|l| l.1 > 1e-3)
                .map(|(j, w)| (j, w as f32))
                .collect()
        };
        Some(self.from.iter().map(at).collect())
    }
}

impl Hung {
    /// How many points of its own each moment takes.
    pub fn size(&self) -> usize {
        self.from.len()
    }
}

/// A joint for something with the transform `local` within what is at `parent` and hangs on
/// `held`; and where it stands. What has no size now may have one later: only then can
/// anything be placed on it.
pub(crate) fn plant(
    b: &mut Builder,
    held: Held,
    parent: &Affine,
    local: &Affine,
) -> Option<(u32, Affine)> {
    let (up, around) = above(held, parent)?;
    let m = b.motion.get_or_insert_default();
    let up = m.joint(up, Local::Whole(around));
    let own = m.joint(Some(up), Local::Whole(*local));
    let world = parent.then_after(local);
    if world.inverse().is_some() {
        return Some((own, world));
    }
    let p = Place::of(local);
    let size = p.size.map(|v| if v.abs() < 1e-9 { 1.0 } else { v });
    let whole = Place { size, ..p }.local().affine();
    Some((own, parent.then_after(&whole)))
}

/// Triangles all states of a surface with changing faces may have together.
const LEAVES: usize = 6_000_000;
/// And how many states.
const STATES: usize = 2000;

/// A surface whose faces change: made anew for each of `times`, each there for its own time.
/// `size` tells how many faces it has then, `make` makes it. The tracks, and whether it was
/// made for all of them.
pub(crate) fn leaves(
    b: &mut Builder,
    held: Held,
    world: &Affine,
    times: &[f64],
    size: impl Fn(usize) -> usize,
    mut make: impl FnMut(&mut Builder, usize, Held) -> Result<()>,
) -> Result<(Vec<Track>, bool)> {
    let room = LEAVES.min(b.limits.max_triangles.saturating_sub(b.triangle_count()) / 2);
    let sizes: Vec<usize> = (0..times.len()).map(size).collect();
    let step = (1..=times.len().max(1))
        .find(|s| {
            let own = sizes.iter().step_by(*s);
            own.len() <= STATES && own.sum::<usize>() <= room
        })
        .unwrap_or(times.len().max(1));
    let mut made: Vec<(u32, f64)> = Vec::new();
    for (i, t) in times.iter().enumerate().step_by(step) {
        let Some((up, there)) = above(held, world) else {
            break;
        };
        let m = b.motion.get_or_insert_default();
        let j = m.joint(up, Local::Whole(there));
        if i > 0 {
            m.hidden.push(j);
        }
        make(b, i, Some((j, *world)))?;
        made.push((j, *t));
    }
    let mut tracks = Vec::new();
    for (i, (j, t)) in made.iter().enumerate() {
        let mut all = vec![(*t, true)];
        if i > 0 {
            all.insert(0, (times[0], false));
        }
        if let Some(next) = made.get(i + 1) {
            all.push((next.1, false));
        }
        tracks.push(seen(*j, all.into_iter()));
    }
    Ok((tracks, step == 1))
}

/// Points that come and go: each has one place in a list for as long as it is there.
pub(crate) struct Swarm {
    /// The moment each is first seen at, and which of the points then it is.
    pub first: Vec<(usize, usize)>,
    pub moments: Vec<Still>,
    /// Each can be followed from one moment to the next.
    pub steady: bool,
}

/// From the points at every moment, and their numbers when the file has any.
pub(crate) fn swarm(points: &[Vec<[f32; 3]>], ids: &[Vec<i64>]) -> Swarm {
    let numbered = ids.len() == points.len()
        && ids.iter().zip(points).all(|(i, p)| i.len() == p.len())
        && ids.iter().any(|i| !i.is_empty());
    let mut slots: HashMap<i64, usize> = HashMap::new();
    let mut first = Vec::new();
    let mut last: Vec<[f32; 3]> = Vec::new();
    let mut moments = Vec::with_capacity(points.len());
    for (k, now) in points.iter().enumerate() {
        let mut gone = vec![true; first.len()];
        for (i, p) in now.iter().enumerate() {
            if !p.iter().all(|v| v.is_finite()) {
                continue;
            }
            let id = if numbered { ids[k][i] } else { i as i64 };
            let s = *slots.entry(id).or_insert(first.len());
            if s == first.len() {
                first.push((k, i));
                last.push(*p);
                gone.push(false);
            }
            (last[s], gone[s]) = (*p, false);
        }
        moments.push(Still {
            at: last.clone(),
            gone,
        });
    }
    // Before a point is there it waits where it will be.
    for (k, m) in moments.iter_mut().enumerate() {
        for (from, i) in first.iter().skip(m.at.len()) {
            debug_assert!(*from > k);
            m.at.push(points[*from][*i]);
            m.gone.push(true);
        }
    }
    let steady = numbered || points.windows(2).all(|w| w[0].len() == w[1].len());
    Swarm {
        first,
        moments,
        steady,
    }
}

impl Builder {
    /// The vertices from `first` on as something at `xf` sees them, and their normals (none
    /// where one is missing).
    #[allow(clippy::type_complexity)]
    pub fn within(&self, xf: &Affine, first: u32) -> Option<(Vec<[f32; 3]>, Vec<[f32; 3]>)> {
        if first == self.vertex_count() {
            return None;
        }
        let back = xf.inverse()?;
        let place = |p| back.exact(p).map(|v| v as f32);
        let positions: Vec<[f32; 3]> = self.since(first).map(place).collect();
        let own = self.normals.get(first as usize..).unwrap_or_default();
        let all = own.len() == positions.len() && own.iter().all(|n| *n != [0.0; 3]);
        let turn = back.normals();
        let normals = match all {
            true => own.iter().map(|n| apply3(&turn, *n)).collect(),
            false => Vec::new(),
        };
        Some((positions, normals))
    }

    /// Holds what [`crate::poly::emit`] or [`crate::poly::emit_smooth`] has just made at `xf`
    /// while [`Builder::own`] was set, on a joint of its own. None when nothing was made or it
    /// has no size.
    pub fn hang(&mut self, held: Held, xf: &Affine, first: u32) -> Option<Hung> {
        let own = self.own.take()?;
        let n = (self.vertex_count() - first) as usize;
        if n == 0 {
            return None;
        }
        let (up, around) = above(held, xf)?;
        let (positions, normals) = self.within(xf, first)?;
        let normals = match own.normals.len() == n {
            true => own.normals,
            false => normals,
        };
        let m = self.motion.get_or_insert_default();
        let joint = m.joint(up, Local::Whole(around));
        self.follow(first, positions, normals, joint, Hold::Joint(joint));
        Some(Hung {
            joint,
            from: if own.from.len() == n {
                own.from
            } else {
                Vec::new()
            },
            smooth: own.smooth,
        })
    }

    /// Has the points of the surface `of` go through these lists, one for each of `count`
    /// moments; the number of the first frame. None when they do not fit it or are too many.
    pub fn flip(
        &mut self,
        of: &Hung,
        net: Net<'_>,
        count: usize,
        points: impl Fn(usize) -> Option<Vec<[f32; 3]>> + Sync,
    ) -> Option<u32> {
        let m = self.motion.get_or_insert_default();
        let held: usize = m.frames.iter().map(|f| f.positions.len()).sum();
        let more = count.checked_mul(of.from.len())?;
        if of.from.is_empty() || held + more > MOST_FLIPPED {
            return None;
        }
        let one = |i: usize| {
            Some(Frame {
                positions: of.spread(net, &points(i)?)?,
                normals: Vec::new(),
            })
        };
        let made: Option<Vec<Frame>> = (0..count).into_par_iter().map(one).collect();
        let first = m.frames.len() as u32;
        m.frames.extend(made?);
        Some(first)
    }

    /// Which of `count` moments of so many vertices there is room for: evenly spread, the
    /// first and the last among them.
    pub fn room(&self, count: usize, vertices: usize) -> Vec<usize> {
        let frames = self.motion.iter().flat_map(|m| &m.frames);
        let held: usize = frames.map(|f| f.positions.len()).sum();
        let most = MOST_FLIPPED.saturating_sub(held) / vertices.max(1);
        match count.min(most) {
            n if n == count => (0..count).collect(),
            0 | 1 => Vec::new(),
            n => (0..n).map(|i| i * (count - 1) / (n - 1)).collect(),
        }
    }

    /// Hangs the lines and points from number `from` on, which were made at `xf`, on a joint
    /// of their own.
    pub fn string(&mut self, held: Held, xf: &Affine, from: usize) -> Option<u32> {
        if from >= self.strokes.count() {
            return None;
        }
        let (up, around) = above(held, xf)?;
        let m = self.motion.get_or_insert_default();
        let joint = m.joint(up, Local::Whole(around));
        self.strokes.tie(from, joint, 0, Vec::new());
        Some(joint)
    }

    /// The same for some whose points change: all of them for each moment. The joint, and the
    /// number of the first frame.
    pub fn reel(
        &mut self,
        held: Held,
        xf: &Affine,
        from: usize,
        moments: Vec<Vec<Still>>,
    ) -> Option<(u32, u32)> {
        if from >= self.strokes.count() {
            return None;
        }
        let (up, around) = above(held, xf)?;
        let m = self.motion.get_or_insert_default();
        let joint = m.joint(up, Local::Whole(around));
        let first = m.frames.len() as u32;
        m.frames
            .resize(m.frames.len() + moments.len(), Frame::default());
        self.strokes.tie(from, joint, first, moments);
        Some((joint, first))
    }

    /// Has joints pull at the surface `of`.
    pub fn pull(&mut self, of: &Hung, skin: u32, net: Net<'_>, all: &[Vec<(u32, f32)>]) {
        let Some(links) = of.pulls(net, all) else {
            return;
        };
        let pieces = self.motion.iter_mut().flat_map(|m| &mut m.pieces);
        for p in pieces.filter(|p| p.joint == of.joint) {
            if p.positions.len() == links.len() {
                p.hold = Hold::skin(skin, links.iter().cloned());
            }
        }
    }
}

/// Tracks of a joint whose place is known at certain `times` (rising): more are asked for
/// where it turns far from one to the next. `most` is how many more there may be.
pub(crate) fn placed(
    joint: u32,
    times: &[f64],
    most: &mut usize,
    at: impl Fn(f64) -> Affine,
) -> Vec<Track> {
    let mut all: Vec<(f64, Place)> = Vec::with_capacity(times.len());
    for t in times {
        let now = Place::of(&at(*t));
        if let Some((from, last)) = all.last().copied() {
            // Half way they are where the short way round leads, or not.
            let half = Place::of(&at((from + t) / 2.0));
            let short = slerp(last.turn, now.turn, 0.5);
            let dot: f32 = short.iter().zip(&half.turn).map(|(a, b)| a * b).sum();
            let straight = (0..3).all(|k| {
                let mid = (last.at[k] + now.at[k]) / 2.0;
                let long = (0..3)
                    .map(|k| (now.at[k] - last.at[k]).abs())
                    .fold(0.0, f32::max);
                (half.at[k] - mid).abs() <= 1e-3 * long.max(1e-6)
            });
            if dot.abs() < 0.9999 || !straight {
                let more = 16.min(*most);
                *most -= more;
                for i in 1..more {
                    let t = from + (t - from) * i as f64 / more as f64;
                    all.push((t, Place::of(&at(t))));
                }
            }
        }
        all.push((*t, now));
    }
    let whole = |part, width, of: &dyn Fn(&Place) -> Vec<f32>| {
        let mut values: Vec<f32> = Vec::with_capacity(all.len() * width);
        all.iter().for_each(|(_, p)| values.extend(of(p)));
        let still = values.chunks_exact(width).all(|v| v == &values[..width]);
        let n = if still { 1 } else { all.len() };
        values.truncate(n * width);
        Track::Part {
            joint,
            part,
            keys: Keys {
                times: all.iter().take(n).map(|(t, _)| *t as f32).collect(),
                values,
                width,
                how: How::Line,
            },
        }
    };
    if all.is_empty() {
        return Vec::new();
    }
    vec![
        whole(Part::Move, 3, &|p| p.at.to_vec()),
        whole(Part::Turn, 4, &|p| p.turn.to_vec()),
        whole(Part::Size, 3, &|p| p.size.to_vec()),
    ]
}

/// A track that says when what hangs on a joint is there.
pub(crate) fn seen(joint: u32, all: impl Iterator<Item = (f64, bool)>) -> Track {
    let (times, values): (Vec<f32>, Vec<f32>) = all
        .map(|(t, on)| (t as f32, f32::from(u8::from(on))))
        .unzip();
    Track::Seen {
        joint,
        keys: Keys {
            times,
            values,
            width: 1,
            how: How::Step,
        },
    }
}
