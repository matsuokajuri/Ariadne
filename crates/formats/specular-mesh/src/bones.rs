//! Skeletons that move, as models of games keep them: a place for every joint in every frame.
//! Also draws a skeleton that has no surface around it, as motion capture is shown.

use crate::builder::{Affine, Builder, cross, sub};
use crate::motion::{Clip, Hold, How, Keys, Local, Motion, Part, Track, turn_of};
use crate::soup::{self, Joint, hang};
use crate::{Error, Limits, Mesh, Result, Up, bad};

/// Places of joints read for all animations of a model together, at most: about 400 MB.
pub(crate) const MOST: usize = 10_000_000;

/// Where a joint is within the one it hangs on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub at: [f32; 3],
    /// x y z w
    pub turn: [f32; 4],
    pub size: [f32; 3],
}

impl Place {
    pub fn new(at: [f32; 3], turn: [f32; 4]) -> Place {
        Place {
            at,
            turn,
            size: [1.0; 3],
        }
    }

    /// Without what is skewed in it.
    pub fn of(a: &Affine) -> Place {
        match crate::motion::parts_of(a) {
            Local::Parts { t, r, s } => Place {
                at: t.map(|v| v as f32),
                turn: r.map(|v| v as f32),
                size: s.map(|v| v as f32),
            },
            Local::Whole(_) => Place::new([0.0; 3], [0.0, 0.0, 0.0, 1.0]),
        }
    }

    pub fn local(&self) -> Local {
        Local::Parts {
            t: self.at.map(f64::from),
            r: self.turn.map(f64::from),
            s: self.size.map(f64::from),
        }
    }
}

impl From<&Joint> for Place {
    fn from(j: &Joint) -> Place {
        let t = turn_of(&j.turn.map(|r| r.map(f64::from)));
        Place::new(j.at, t.map(|v| v as f32))
    }
}

/// Values at even times; one alone where they do not change.
pub(crate) fn steady<const N: usize>(rate: f32, all: impl Iterator<Item = [f32; N]>) -> Keys {
    let mut values: Vec<[f32; N]> = all.collect();
    if values.iter().all(|v| Some(v) == values.first()) {
        values.truncate(1);
    }
    Keys {
        times: (0..values.len()).map(|i| i as f32 / rate).collect(),
        values: values.into_flattened(),
        width: N,
        how: How::Line,
    }
}

/// An animation with a place for every joint (`frames[i][j]`) `rate` times a second; `round`:
/// it goes on from its last frame to its first.
pub(crate) fn even(name: String, rate: f32, frames: &[Vec<Place>], round: bool) -> Clip {
    let rate = if rate > 0.0 && rate.is_finite() {
        rate
    } else {
        30.0
    };
    let again = frames.first().filter(|_| round && frames.len() > 1);
    let count = frames.len() + usize::from(again.is_some());
    let joints = frames.iter().map(Vec::len).min().unwrap_or(0);
    let mut tracks = Vec::with_capacity(3 * joints);
    for j in 0..joints {
        let all = || frames.iter().chain(again).map(|f| f[j]);
        let mut add = |part, keys| {
            tracks.push(Track::Part {
                joint: j as u32,
                part,
                keys,
            });
        };
        add(Part::Move, steady(rate, all().map(|p| p.at)));
        add(Part::Turn, steady(rate, all().map(|p| p.turn)));
        add(Part::Size, steady(rate, all().map(|p| p.size)));
    }
    Clip::of(name, count.saturating_sub(1) as f32 / rate, tracks)
}

/// A skeleton alone: bones from every joint to those that hang on it. `ends`: more places
/// for bones to go to, each within a joint.
pub(crate) fn draw(
    limits: &Limits,
    up: Up,
    joints: &[(Option<usize>, Joint)],
    ends: &[(usize, [f32; 3])],
    clips: Vec<Clip>,
) -> Result<Mesh> {
    let mut b = Builder::new(limits);
    b.up = up;
    b.animated = !clips.is_empty();
    let to_child = (joints.iter().enumerate())
        .filter_map(|(i, (up, j))| up.filter(|p| *p < i).map(|p| (p, j.at)));
    let to_end = (ends.iter()).filter_map(|(j, at)| Some((*j, joints.get(*j)?.1.place(*at))));
    let bones: Vec<(usize, [f32; 3], [f32; 3])> = to_child
        .chain(to_end)
        .map(|(j, to)| (j, joints[j].1.at, to))
        .filter(|(_, a, b)| a != b)
        .collect();
    if bones.is_empty() {
        return Err(Error::Unsupported("a skeleton without bones".into()));
    }
    let long = |v: [f32; 3]| v.iter().map(|c| c * c).sum::<f32>().sqrt();
    let size = (bones.iter()).fold(0.0f32, |m, (_, a, b)| m.max(long(sub(*b, *a))));
    let thick = (size * 0.06).max(1e-6);
    let mut motion = Motion::rig(hang(joints));
    motion.clips = clips;
    b.motion = Some(motion);
    for (j, from, to) in bones {
        let way = sub(to, from);
        let way = way.map(|v| v / long(way));
        let other = match way[0].abs() < 0.9 {
            true => [1.0, 0.0, 0.0],
            false => [0.0, 1.0, 0.0],
        };
        let s = cross(way, other);
        let s = s.map(|v| v / long(s) * thick);
        let t = cross(way, s);
        // A four-sided prism that gets thinner.
        let mut at = Vec::with_capacity(8);
        for (c, k) in [(from, 1.0), (to, 0.4)] {
            for (s, k) in [(s, k), (t, k), (s, -k), (t, -k)] {
                at.push([0, 1, 2].map(|i| c[i] + s[i] * k));
            }
        }
        let mut faces = vec![[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7]];
        for k in 0..4 {
            let n = (k + 1) % 4;
            faces.extend([[k, n, 4 + n], [k, 4 + n, 4 + k]]);
        }
        let first = b.vertex_count();
        for p in &at {
            b.vertex(*p, None, None, None)?;
        }
        for f in faces {
            let [x, y, z] = f.map(|i: u32| first + i);
            b.triangle(x, y, z)?;
        }
        let hold = Hold::skin(0, at.iter().map(|_| vec![(j as u32, 1.0)]));
        b.follow(first, at, Vec::new(), 0, hold);
    }
    b.note(format!(
        "motion capture skeleton of {} joints",
        joints.len()
    ));
    b.finish()
}

/// Joints given by their places within each other, as places in the model.
pub(crate) fn stand(own: &[(Option<usize>, Joint)]) -> Vec<(Option<usize>, Joint)> {
    let mut out: Vec<(Option<usize>, Joint)> = Vec::with_capacity(own.len());
    for (up, j) in own {
        let up = up.filter(|p| *p < out.len());
        let whole = up.map_or(*j, |p| out[p].1.over(j));
        out.push((up, whole));
    }
    out
}

/// Turns about one axis after the other, each given in the space the one before leaves:
/// `axes` are 0 to 2 with an angle in radians.
pub(crate) fn turns(at: [f32; 3], axes: impl Iterator<Item = (usize, f32)>) -> Joint {
    let mut out = Joint::euler([0.0; 3], [0.0; 3]);
    for (axis, angle) in axes {
        let mut e = [0.0; 3];
        e[axis.min(2)] = angle;
        out = out.over(&soup::Joint::euler([0.0; 3], e));
    }
    out.at = at;
    out
}

/// BioVision motion capture: the skeleton at rest, then what every channel of every joint is
/// in each frame.
pub(crate) fn read_bvh(d: &[u8], limits: &Limits) -> Result<Mesh> {
    let text = String::from_utf8_lossy(d);
    let (hierarchy, moves) = text.split_once("MOTION").unwrap_or((&text, ""));
    let num = |w: Option<&str>| {
        let v = w.and_then(|w| w.parse::<f32>().ok());
        v.filter(|v| v.is_finite()).unwrap_or(0.0)
    };
    struct Open {
        joint: usize,
        end: bool,
    }
    let mut own: Vec<(Option<usize>, [f32; 3])> = Vec::new();
    // For every joint the axis (0 to 2 a move, 3 to 5 a turn) of its channels.
    let mut channels: Vec<Vec<usize>> = Vec::new();
    let mut ends = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut end = false;
    let mut words = hierarchy.split_ascii_whitespace();
    while let Some(w) = words.next() {
        match w {
            "ROOT" | "JOINT" => {
                own.push((open.last().map(|o| o.joint), [0.0; 3]));
                channels.push(Vec::new());
                end = false;
                if own.len() > 100_000 {
                    return bad("BVH joints");
                }
            }
            "End" => end = true,
            "{" => open.push(Open {
                joint: match end {
                    true => open.last().map_or(0, |o| o.joint),
                    false => own.len().saturating_sub(1),
                },
                end,
            }),
            "}" => {
                open.pop();
            }
            "OFFSET" => {
                let at = [(); 3].map(|()| num(words.next()));
                match open.last() {
                    Some(o) if o.end => ends.push((o.joint, at)),
                    Some(o) if o.joint < own.len() => own[o.joint].1 = at,
                    _ => {}
                }
            }
            "CHANNELS" => {
                let n = num(words.next()) as usize;
                let list = words.by_ref().take(n.min(6)).map(|w| {
                    let axis = match w.as_bytes().first() {
                        Some(b'X' | b'x') => 0,
                        Some(b'Y' | b'y') => 1,
                        _ => 2,
                    };
                    let turn = w
                        .get(1..)
                        .is_some_and(|w| w.eq_ignore_ascii_case("rotation"));
                    axis + if turn { 3 } else { 0 }
                });
                let list: Vec<usize> = list.collect();
                if let Some(o) = open.last().filter(|o| !o.end)
                    && let Some(c) = channels.get_mut(o.joint)
                {
                    *c = list;
                }
            }
            _ => {}
        }
    }
    let after = |word: &str| {
        let from = moves.find(word)? + word.len();
        moves[from..].split_ascii_whitespace().next()
    };
    let step = num(after("Frame Time:"));
    let wide: usize = channels.iter().map(Vec::len).sum();
    let start = moves.find("Frame Time:").map_or(moves.len(), |i| {
        moves[i..].find('\n').map_or(moves.len(), |n| i + n)
    });
    let mut frames: Vec<Vec<Place>> = Vec::new();
    let mut values = moves[start..].split_ascii_whitespace();
    let most = MOST / own.len().max(1);
    while wide > 0 && frames.len() < most {
        let row: Vec<f32> = values.by_ref().take(wide).map(|w| num(Some(w))).collect();
        if row.len() < wide {
            break;
        }
        let mut row = row.into_iter();
        let place = |((_, rest), c): (&(Option<usize>, [f32; 3]), &Vec<usize>)| {
            let mut at = *rest;
            let mut turn = Vec::new();
            for (axis, v) in c.iter().zip(row.by_ref()) {
                match *axis {
                    0..=2 => at[*axis] = v,
                    _ => turn.push((axis - 3, v.to_radians())),
                }
            }
            Place::from(&turns(at, turn.into_iter()))
        };
        frames.push(own.iter().zip(&channels).map(place).collect());
    }
    let rate = if step > 0.0 { 1.0 / step } else { 30.0 };
    let clips = match frames.len() {
        0 | 1 => Vec::new(),
        _ => vec![even(String::new(), rate, &frames, false)],
    };
    let rest: Vec<(Option<usize>, Joint)> = (own.iter())
        .map(|(up, at)| (*up, Joint::euler(*at, [0.0; 3])))
        .collect();
    draw(limits, Up::Y, &stand(&rest), &ends, clips)
}

#[cfg(test)]
mod tests;
