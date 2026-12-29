//! The model of an archive with everything in it that changes: transforms, what is seen,
//! points and faces. An archive has one clock, so all of it is one animation.

use super::*;
use crate::bones::MOST;
use crate::hung::{Held, Net, above, leaves, placed, plant, seen, swarm};
use crate::motion::{Clip, Local, Track};
use crate::strokes::Still;

struct Moves {
    /// Where each place is, and the joint it hangs on.
    stands: Vec<(Held, Affine)>,
    tracks: Vec<Track>,
    left: usize,
    /// Something that changes stays as it is at first.
    still: bool,
}

pub(super) fn build(r: &Reader, found: &Found, b: &mut Builder) -> Result<()> {
    let mut m = Moves {
        stands: Vec::with_capacity(found.places.len()),
        tracks: Vec::new(),
        left: MOST,
        still: false,
    };
    for p in &found.places {
        let stand = m.stand(r, p, b)?;
        m.stands.push(stand);
    }
    // Of a file in which nothing is seen there is something to see all the same.
    let sights: Vec<Vec<(f64, bool)>> = (0..found.places.len())
        .map(|p| sight(r, &found.places, p))
        .collect();
    let there = |p: usize| sights[p].iter().any(|s| s.1);
    let drawn = found.meshes.iter().map(|m| m.place);
    let all = !drawn
        .chain(found.strands.iter().map(|s| s.place))
        .any(there);
    for one in found.meshes.iter().filter(|o| all || there(o.place)) {
        let stand = m.come_and_go(one.place, &sights[one.place], all, b);
        m.mesh(r, one, stand, b)?;
    }
    for one in found.strands.iter().filter(|o| all || there(o.place)) {
        let stand = m.come_and_go(one.place, &sights[one.place], all, b);
        m.strands(r, one, stand, b)?;
    }
    b.animated = m.still || !m.tracks.is_empty();
    if m.still && !m.tracks.is_empty() {
        b.note(crate::PARTLY);
    }
    if let Some(motion) = b.motion.as_mut().filter(|_| !m.tracks.is_empty()) {
        motion.clips.push(Clip::new("", m.tracks));
    }
    Ok(())
}

/// Whether something at a place is seen, from each of these times on.
fn sight(r: &Reader, places: &[Place], at: usize) -> Vec<(f64, bool)> {
    let mut chain: Vec<(Vec<f64>, Vec<i64>)> = Vec::new();
    let mut next = Some(at);
    while let Some(p) = next.map(|p| &places[p]) {
        next = p.up;
        if let Some(own) = &p.seen {
            let times = r.keys(own);
            let value = |k: usize| {
                let v = r.ints(own, k).ok().and_then(|v| v.first().copied());
                v.map_or(-1, |v| i64::from(v as i8))
            };
            let values: Vec<i64> = (0..times.len().max(1)).map(value).collect();
            let settled = values.iter().all(|v| *v != -1);
            chain.push((times, values));
            if settled {
                break;
            }
        }
    }
    let mut times: Vec<f64> = chain.iter().flat_map(|c| &c.0).copied().collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    if times.is_empty() {
        times.push(0.0);
    }
    let now = |t: f64| {
        let own = chain.iter().map(|(times, values)| {
            let k = times.partition_point(|k| *k <= t);
            values[k.saturating_sub(1)]
        });
        own.into_iter().find(|v| *v != -1) != Some(0)
    };
    let mut out: Vec<(f64, bool)> = times.into_iter().map(|t| (t, now(t))).collect();
    out.dedup_by_key(|s| s.1);
    out
}

impl Moves {
    fn stand(&mut self, r: &Reader, p: &Place, b: &mut Builder) -> Result<(Held, Affine)> {
        let Some(up) = p.up else {
            return Ok((None, p.world));
        };
        let (held, parent) = self.stands[up];
        let Some(turn) = &p.turn else {
            return Ok((held, parent));
        };
        let local = turn.affine(&turn.values)?;
        let (held, parent) = match turn.inherits {
            true => (held, parent),
            false => (None, Affine::IDENTITY),
        };
        let keys = turn.moves.as_ref().map(|p| (p, r.keys(p)));
        let Some((p, times)) = keys.filter(|k| k.1.len() > 1) else {
            return Ok((held, parent.then_after(&local)));
        };
        if times.len() > self.left {
            self.still = true;
            return Ok((held, parent.then_after(&local)));
        }
        let all = (0..times.len())
            .map(|k| r.f64s(p, k))
            .collect::<Result<Vec<_>>>()?;
        let Some((joint, world)) = plant(b, held, &parent, &local) else {
            return Ok((held, parent.then_after(&local)));
        };
        let mut left = self.left - times.len();
        let at = |t: f64| {
            let i = times.partition_point(|k| *k <= t).saturating_sub(1);
            let (a, b) = (&all[i], all.get(i + 1).unwrap_or(&all[i]));
            let long = times.get(i + 1).map_or(0.0, |n| n - times[i]);
            let k = if long > 0.0 {
                ((t - times[i]) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let now: Vec<f64> = a.iter().zip(b).map(|(a, b)| a + (b - a) * k).collect();
            turn.affine(&now).unwrap_or(Affine::IDENTITY)
        };
        self.tracks.extend(placed(joint, &times, &mut left, at));
        self.left = left;
        Ok((Some((joint, world)), world))
    }

    /// Where something is that is seen at times only.
    fn come_and_go(
        &mut self,
        place: usize,
        sight: &[(f64, bool)],
        all: bool,
        b: &mut Builder,
    ) -> (Held, Affine) {
        let (held, world) = self.stands[place];
        if all || sight.len() < 2 {
            return (held, world);
        }
        let Some((up, around)) = above(held, &world) else {
            return (held, world);
        };
        let m = b.motion.get_or_insert_default();
        let joint = m.joint(up, Local::Whole(around));
        if !sight[0].1 {
            m.hidden.push(joint);
        }
        self.tracks.push(seen(joint, sight.iter().copied()));
        (Some((joint, world)), world)
    }

    fn mesh(
        &mut self,
        r: &Reader,
        m: &RawMesh,
        (held, world): (Held, Affine),
        b: &mut Builder,
    ) -> Result<()> {
        let of = &m.shape;
        let times = r.keys(&of.points);
        if of.corners.moves || of.counts.moves {
            return self.unfold(r, m, (held, world), b);
        }
        let first = b.vertex_count();
        let lively = held.is_some() || times.len() > 1;
        b.own = lively.then(Default::default);
        put(b, m, &world)?;
        if !lively {
            return Ok(());
        }
        let Some(hung) = b.hang(held, &world, first) else {
            self.still |= first != b.vertex_count();
            return Ok(());
        };
        if times.len() < 2 {
            return Ok(());
        }
        let mesh = poly(m);
        let net = Net {
            mesh: &mesh,
            creases: m.smooth.as_ref(),
        };
        let picks = b.room(times.len(), hung.size());
        let points = |k: usize| r.threes(&of.points, picks[k]).ok();
        match b
            .flip(&hung, net, picks.len(), points)
            .filter(|_| !picks.is_empty())
        {
            Some(from) => self.tracks.push(Track::Frames {
                joint: hung.joint,
                times: picks.iter().map(|k| times[*k] as f32).collect(),
                frames: (from..from + picks.len() as u32).collect(),
                blend: true,
            }),
            None => self.still = true,
        }
        Ok(())
    }

    /// A mesh whose faces change.
    fn unfold(
        &mut self,
        r: &Reader,
        m: &RawMesh,
        (held, world): (Held, Affine),
        b: &mut Builder,
    ) -> Result<()> {
        let of = &m.shape;
        let parts = [&of.points, &of.corners, &of.counts].map(|p| (p, r.keys(p)));
        let mut times: Vec<f64> = parts.iter().flat_map(|p| &p.1).copied().collect();
        times.sort_by(f64::total_cmp);
        times.dedup();
        let nth = |k: usize, t: f64| parts[k].1.partition_point(|k| *k <= t).saturating_sub(1);
        let size = |i: usize| {
            let own = r.raw(&of.corners, nth(1, times[i]));
            own.map_or(0, |d| d.len() / of.corners.pod.map_or(4, Pod::size))
        };
        let make = |b: &mut Builder, i: usize, held: Held| -> Result<()> {
            let t = times[i];
            let now = RawMesh {
                positions: r.threes(&of.points, nth(0, t))?,
                indices: r.u32s(&of.corners, nth(1, t))?,
                counts: r.u32s(&of.counts, nth(2, t))?,
                normals: if i == 0 {
                    m.normals.clone()
                } else {
                    Vec::new()
                },
                colors: if i == 0 { m.colors.clone() } else { Vec::new() },
                ..m.clone()
            };
            let first = b.vertex_count();
            b.own = Some(Default::default());
            put(b, &now, &world)?;
            b.hang(held, &world, first);
            b.own = None;
            Ok(())
        };
        let (tracks, _) = leaves(b, held, &world, &times, size, make)?;
        self.still |= tracks.len() < 2;
        self.tracks.extend(tracks);
        Ok(())
    }

    fn strands(
        &mut self,
        r: &Reader,
        s: &RawStrand,
        (held, world): (Held, Affine),
        b: &mut Builder,
    ) -> Result<()> {
        let rest = lines(r, &s.props, s.joined, 0)?;
        let size = world.det().abs().cbrt();
        let add = |line: &[[f64; 4]], b: &mut Builder| {
            let place = |p: &[f64; 4]| b.near.place(world.exact([p[0], p[1], p[2]]));
            let at = line.iter().map(place).collect();
            let radii = match line.iter().any(|p| p[3] > 0.0) {
                true => line.iter().map(|p| (p[3] * size).max(0.0) as f32).collect(),
                false => Vec::new(),
            };
            b.strokes.add(Strand {
                joined: s.joined,
                at,
                colors: Vec::new(),
                radii,
                base: PLAIN,
            });
        };
        let every = |line: &[[f64; 4]]| -> Vec<[f32; 3]> {
            line.iter()
                .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
                .collect()
        };
        let from = b.strokes.count();
        let points = s.props.iter().find(|p| p.name == "P");
        let times = points.map_or(Vec::new(), |p| r.keys(p));
        let mut made = None;
        let most: usize = rest.iter().map(Vec::len).sum();
        let picks = match times.len() {
            0 | 1 => Vec::new(),
            n => b.room(n, most * 8),
        };
        if !picks.is_empty() && !s.joined {
            let each = (picks.iter())
                .map(|k| Ok(lines(r, &s.props, false, *k)?.pop().unwrap_or_default()))
                .collect::<Result<Vec<_>>>()?;
            let ids = s.props.iter().find(|p| p.name == ".pointIds");
            let ids: Vec<Vec<i64>> = (picks.iter())
                .map(|k| {
                    let own = |p: &Property| r.ints(p, if p.moves { *k } else { 0 }).ok();
                    ids.and_then(own).unwrap_or_default()
                })
                .collect();
            let points: Vec<Vec<[f32; 3]>> = each.iter().map(|l| every(l)).collect();
            let swarm = swarm(&points, &ids);
            let first = |(k, i): &(usize, usize)| each[*k][*i];
            add(&swarm.first.iter().map(first).collect::<Vec<_>>(), b);
            let moments = swarm.moments.into_iter().map(|m| vec![m]).collect();
            made = b
                .reel(held, &world, from, moments)
                .map(|m| (m, swarm.steady));
        } else if !picks.is_empty() {
            let fine = |l: &&Vec<[f64; 4]>| l.len() > 1;
            rest.iter().filter(fine).for_each(|l| add(l, b));
            let moments = (picks.iter())
                .map(|k| {
                    let still = |l: &Vec<[f64; 4]>| Still {
                        at: every(l),
                        gone: Vec::new(),
                    };
                    let now = lines(r, &s.props, true, *k)?;
                    Ok(now.iter().filter(fine).map(still).collect())
                })
                .collect::<Result<Vec<_>>>()?;
            made = b.reel(held, &world, from, moments).map(|m| (m, true));
        }
        if let Some(((joint, first), blend)) = made {
            self.tracks.push(Track::Frames {
                joint,
                times: picks.iter().map(|k| times[*k] as f32).collect(),
                frames: (first..first + picks.len() as u32).collect(),
                blend,
            });
            return Ok(());
        }
        if b.strokes.count() == from {
            rest.iter().for_each(|l| add(l, b));
        }
        self.still |= times.len() > 1;
        if held.is_some() {
            b.string(held, &world, from);
        }
        Ok(())
    }
}
