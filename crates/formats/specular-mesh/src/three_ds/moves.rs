//! The keyframer of a 3D Studio file: positions and scales on Kochanek–Bartels splines,
//! turns that each go on from the one before, and objects that are hidden for a while.

use super::{Node, f32_at, u16_at, u32_at};
use crate::bones::MOST;
use crate::motion::{Clip, How, Keys, Local, Part, Track, turn_of};

/// Frames in a second.
const RATE: f32 = 30.0;

/// A value at a frame, with how its curve bends there: tension, continuity and bias.
#[derive(Clone, Debug)]
pub(super) struct Key {
    pub frame: f32,
    bend: [f32; 3],
    pub value: Vec<f32>,
}

/// The keys of a track of `n` numbers each; whether it starts again after its last.
#[derive(Clone, Debug, Default)]
pub(super) struct Curve {
    pub keys: Vec<Key>,
    again: bool,
}

pub(super) fn curve(d: &[u8], n: usize) -> Curve {
    // Flags, eight unused bytes, how many; each key: its frame, which of five numbers it
    // has (tension, continuity, bias, ease to and from), these, the value.
    let count = u32_at(d, 10).unwrap_or(0) as usize;
    let mut at = 14;
    let mut out = Curve {
        keys: Vec::new(),
        again: matches!(u16_at(d, 0).unwrap_or(0) & 3, 2 | 3),
    };
    for _ in 0..count.min(d.len() / 6) {
        let (Some(frame), Some(flags)) = (u32_at(d, at), u16_at(d, at + 4)) else {
            break;
        };
        at += 6;
        let mut bend = [0.0; 5];
        for (i, b) in bend.iter_mut().enumerate() {
            if flags & (1 << i) != 0 {
                *b = f32_at(d, at).unwrap_or(0.0);
                at += 4;
            }
        }
        let value: Option<Vec<f32>> = (0..n).map(|k| f32_at(d, at + 4 * k)).collect();
        at += 4 * n;
        let Some(value) = value.filter(|v| v.iter().all(|v| v.is_finite())) else {
            break;
        };
        // Frames before the first are written as negative numbers.
        let frame = frame as i32 as f32;
        if out.keys.last().is_none_or(|k| k.frame < frame) {
            out.keys.push(Key {
                frame,
                bend: [bend[0], bend[1], bend[2]],
                value,
            });
        }
    }
    out
}

/// The turn of a key alone; the file counts angles the other way.
fn turn(v: &[f32], much: f64) -> [f64; 4] {
    let axis = [v[1], v[2], v[3]].map(f64::from);
    let m = crate::collada::axis_angle(axis, -f64::from(v[0]).to_degrees() * much);
    turn_of(&[0, 1, 2].map(|r| [m[r][0], m[r][1], m[r][2]]))
}

/// `a` after `b`.
fn after(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

impl Curve {
    fn first(&self) -> Option<&[f32]> {
        self.keys.first().map(|k| &k.value[..])
    }

    /// Which way a curve through these keys leaves and arrives at key `i`, for each frame.
    fn bends(&self, i: usize) -> (Vec<f32>, Vec<f32>) {
        let k = &self.keys;
        let [t, c, b] = k[i].bend;
        let near = |a: usize, b: usize| {
            let v = k[b].value.iter().zip(&k[a].value);
            v.map(|(b, a)| b - a).collect::<Vec<f32>>()
        };
        let (before, behind) = match i {
            _ if k.len() < 2 => return (vec![0.0; k[i].value.len()], vec![0.0; k[i].value.len()]),
            0 => (near(0, 1), near(0, 1)),
            i if i + 1 == k.len() => (near(i - 1, i), near(i - 1, i)),
            _ => (near(i - 1, i), near(i, i + 1)),
        };
        let gap = |a: usize, b: usize| k[b].frame - k[a].frame;
        let wide = match i {
            0 => gap(0, 1),
            i if i + 1 == k.len() => gap(i - 1, i),
            _ => (gap(i - 1, i) + gap(i, i + 1)) / 2.0,
        };
        let mix = |x: f32, y: f32| {
            let both = before.iter().zip(&behind);
            let one = both.map(|(p, q)| (1.0 - t) / 2.0 * (x * p + y * q) / wide);
            one.collect::<Vec<f32>>()
        };
        let into = mix((1.0 - c) * (1.0 + b), (1.0 + c) * (1.0 - b));
        let out = mix((1.0 + c) * (1.0 + b), (1.0 - c) * (1.0 - b));
        (into, out)
    }

    /// The same keys again and again up to the frame `end`: each with its number.
    fn round(&self, end: f32, left: &mut usize) -> Vec<(f32, usize)> {
        let mut out: Vec<(f32, usize)> = (self.keys.iter().enumerate())
            .map(|(i, k)| (k.frame, i))
            .collect();
        let (Some(a), Some(b)) = (self.keys.first(), self.keys.last()) else {
            return out;
        };
        let long = b.frame - a.frame;
        let mut shift = long;
        while self.again && long > 0.0 && b.frame + shift - long < end && out.len() < *left {
            // Its last key and the first of the next round are one.
            let next = self.keys.iter().enumerate().skip(1);
            out.extend(next.map(|(i, k)| (k.frame + shift, i)));
            shift += long;
        }
        *left = left.saturating_sub(out.len());
        out
    }

    fn smooth(&self, end: f32, left: &mut usize) -> Keys {
        let width = self.first().map_or(3, <[f32]>::len);
        let all = self.round(end, left);
        let bends: Vec<_> = (0..self.keys.len()).map(|i| self.bends(i)).collect();
        let values = all.iter().flat_map(|(_, i)| {
            let (into, out) = &bends[*i];
            let per = |v: &[f32]| v.iter().map(|v| v * RATE).collect::<Vec<f32>>();
            [per(into), self.keys[*i].value.clone(), per(out)].concat()
        });
        Keys {
            values: values.collect(),
            times: all.iter().map(|(t, _)| t / RATE).collect(),
            width,
            how: How::Cubic,
        }
    }

    /// Every turn goes on from the one before; those of more than a right angle in parts.
    fn turns(&self, end: f32, left: &mut usize) -> Keys {
        let mut keys = Keys {
            times: Vec::new(),
            values: Vec::new(),
            width: 4,
            how: How::Line,
        };
        let mut now = [0.0, 0.0, 0.0, 1.0];
        let mut last = None;
        for (frame, i) in self.round(end, left) {
            let v = &self.keys[i].value;
            // Once round it starts where it did.
            if i == 0 || last.is_none() {
                now = turn(v, 1.0);
                keys.times.push(frame / RATE);
                keys.values.extend(now.map(|v| v as f32));
                last = Some(frame);
                continue;
            }
            if i == 1 {
                now = turn(&self.keys[0].value, 1.0);
            }
            let from = last.unwrap_or(frame);
            let n = (f64::from(v[0]).abs() / std::f64::consts::FRAC_PI_2 - 1e-3).ceil();
            let n = (n.clamp(1.0, 4096.0)) as u32;
            for k in 1..=n {
                let much = f64::from(k) / f64::from(n);
                let at = from + (frame - from) * much as f32;
                keys.times.push(at / RATE);
                keys.values
                    .extend(after(turn(v, much), now).map(|v| v as f32));
            }
            now = after(turn(v, 1.0), now);
            last = Some(frame);
        }
        keys
    }
}

/// How a node stands within its parent at its first keys.
pub(super) fn rest(n: &Node) -> Local {
    let three = |c: &Curve, or: f64| match c.first() {
        Some(&[x, y, z]) => [x, y, z].map(f64::from),
        _ => [or; 3],
    };
    Local::Parts {
        t: three(&n.pos, 0.0),
        r: n.rot.first().map_or([0.0, 0.0, 0.0, 1.0], |v| turn(v, 1.0)),
        s: three(&n.scale, 1.0),
    }
}

/// All nodes together, from the frame `from` to `to`; `joints` are theirs, `shown` the
/// joints of what they show.
pub(super) fn clip(
    nodes: &[Node],
    joints: &[u32],
    shown: &[(usize, u32)],
    span: Option<(f32, f32)>,
) -> Option<Clip> {
    let ends = nodes
        .iter()
        .flat_map(|n| [&n.pos, &n.rot, &n.scale, &n.hide]);
    let ends = ends.filter_map(|c| Some((c.keys.first()?.frame, c.keys.last()?.frame)));
    let own = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    let (from, to) = span.filter(|(a, b)| b > a).or(own)?;
    let mut left = MOST;
    let mut tracks = Vec::new();
    for (n, joint) in nodes.iter().zip(joints) {
        let parts = [
            (Part::Move, &n.pos),
            (Part::Turn, &n.rot),
            (Part::Size, &n.scale),
        ];
        for (part, c) in parts {
            if c.keys.len() < 2 {
                continue;
            }
            let keys = match part {
                Part::Turn => c.turns(to, &mut left),
                _ => c.smooth(to, &mut left),
            };
            tracks.push(Track::Part {
                joint: *joint,
                part,
                keys,
            });
        }
    }
    // Every key hides what is shown and shows what is hidden.
    for (n, joint) in shown {
        let c = &nodes[*n].hide;
        if c.keys.is_empty() {
            continue;
        }
        let mut times = vec![from.min(c.keys[0].frame - 1.0) / RATE];
        let mut values = vec![1.0];
        for (i, k) in c.keys.iter().enumerate() {
            times.push(k.frame / RATE);
            values.push((i % 2) as f32);
        }
        tracks.push(Track::Seen {
            joint: *joint,
            keys: Keys {
                times,
                values,
                width: 1,
                how: How::Step,
            },
        });
    }
    if tracks.is_empty() || to <= from {
        return None;
    }
    let mut clip = Clip::new("", tracks);
    (clip.start, clip.end) = (from / RATE, to / RATE);
    Some(clip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(frame: f32, value: &[f32]) -> Key {
        Key {
            frame,
            bend: [0.0; 3],
            value: value.to_vec(),
        }
    }

    #[test]
    fn whole_turns_are_not_lost() {
        let c = Curve {
            keys: vec![
                key(0.0, &[0.0, 0.0, 0.0, 1.0]),
                key(30.0, &[std::f32::consts::TAU, 0.0, 0.0, 1.0]),
            ],
            again: true,
        };
        let k = c.turns(60.0, &mut 1000);
        assert_eq!(k.times, [0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0]);
        // Half way round, about z: the file counts the other way.
        let half = &k.values[8..12];
        assert!((half[2].abs() - 1.0).abs() < 1e-6, "{half:?}");
        assert!(k.values[6] < 0.0);
    }

    #[test]
    fn splines_go_through_evenly() {
        let line: Vec<Key> = (0..4)
            .map(|i| key(i as f32 * 10.0, &[i as f32; 3]))
            .collect();
        let c = Curve {
            keys: line,
            again: false,
        };
        for i in 0..4 {
            let (a, b) = c.bends(i);
            assert!((a[0] - 0.1).abs() < 1e-6 && (b[0] - 0.1).abs() < 1e-6);
        }
    }
}
