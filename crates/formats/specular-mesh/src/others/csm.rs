//! The points of motion capture (`.csm`, text, of Character Studio): where each marker on an
//! actor is in every frame, and in which it was not seen.

use super::num;
use crate::builder::Builder;
use crate::motion::{Clip, Hold, How, Keys, Local, Motion, Part, Track};
use crate::text::lines;
use crate::{Error, Limits, Material, Mesh, Result, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    let d = d.trim_ascii_start();
    let head = &d[..d.len().min(4096)];
    d.starts_with(b"$") && memchr::memmem::find(&head.to_ascii_lowercase(), b"$order").is_some()
}

/// Corners and faces of a small ball.
const CORNERS: [[f32; 3]; 6] = [
    [1.0, 0.0, 0.0],
    [-1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 0.0, -1.0],
];
const FACES: [[usize; 3]; 8] = [
    [0, 2, 4],
    [2, 1, 4],
    [1, 3, 4],
    [3, 0, 4],
    [2, 0, 5],
    [1, 2, 5],
    [3, 1, 5],
    [0, 3, 5],
];

pub(crate) fn read(d: &[u8], limits: &Limits) -> Result<Mesh> {
    let mut rate = 120.0;
    let mut names = 0usize;
    let mut section = String::new();
    // For every marker its places, none where it was not seen.
    let mut frames: Vec<Vec<Option<[f32; 3]>>> = Vec::new();
    let mut title = None;
    for l in lines(d) {
        let l = String::from_utf8_lossy(l);
        let l = l.trim();
        if let Some(own) = l.strip_prefix('$') {
            let (key, value) = own.split_once(char::is_whitespace).unwrap_or((own, ""));
            section = key.to_ascii_lowercase();
            match &*section {
                "rate" => rate = num(value.trim()),
                "actor" => title = Some(value.trim().replace('_', " ")),
                _ => {}
            }
            continue;
        }
        if l.is_empty() {
            continue;
        }
        match &*section {
            "order" => names += l.split_ascii_whitespace().count(),
            "points" => {
                let words: Vec<&str> = l.split_ascii_whitespace().skip(1).collect();
                let of = |w: &[&str; 3]| {
                    let own = w.map(|w| w.parse::<f32>().ok().filter(|v| v.is_finite()));
                    Some([own[0]?, own[1]?, own[2]?])
                };
                let mut own: Vec<_> = words.as_chunks::<3>().0.iter().map(of).collect();
                own.resize(names, None);
                frames.push(own);
                if names > 10_000 || frames.len() * names > crate::bones::MOST {
                    return Err(Error::TooLarge("too many points of motion capture".into()));
                }
            }
            _ => {}
        }
    }
    if names == 0 || frames.is_empty() {
        return bad("no points of motion capture");
    }
    let rate = if rate > 0.0 { rate as f32 } else { 120.0 };
    // How large the actor is, from the first frame that shows most of them.
    let first = frames
        .iter()
        .find(|f| 2 * f.iter().flatten().count() >= names)
        .unwrap_or(&frames[0]);
    let mut size = 0.0f32;
    for k in 0..3 {
        let own = || first.iter().flatten().map(|p| p[k]);
        let (low, high) = (
            own().fold(f32::MAX, f32::min),
            own().fold(f32::MIN, f32::max),
        );
        size = size.max(high - low);
    }
    let size = if size > 0.0 { size * 0.008 } else { 1.0 };

    let mut b = Builder::new(limits);
    b.title = title.filter(|t| !t.is_empty());
    let look = b.add_material(Material {
        base_color: [0.1, 0.3, 0.75, 1.0],
        ..Material::default()
    });
    b.material(Some(look));
    let mut motion = Motion::default();
    let mut tracks = Vec::new();
    for i in 0..names {
        let mut seen = Keys {
            times: Vec::new(),
            values: Vec::new(),
            width: 1,
            how: How::Step,
        };
        let mut at = Keys {
            times: Vec::new(),
            values: Vec::new(),
            width: 3,
            how: How::Line,
        };
        for (n, f) in frames.iter().enumerate() {
            let time = n as f32 / rate;
            let own = if f[i].is_some() { 1.0 } else { 0.0 };
            if seen.values.last() != Some(&own) {
                seen.times.push(time);
                seen.values.push(own);
            }
            if let Some(p) = f[i] {
                at.times.push(time);
                at.values.extend(p);
            }
        }
        let Some(rest) = at.values.first_chunk::<3>().copied() else {
            continue;
        };
        let joint = motion.joint(
            None,
            Local::Parts {
                t: rest.map(f64::from),
                r: [0.0, 0.0, 0.0, 1.0],
                s: [1.0; 3],
            },
        );
        if seen.values != [1.0] {
            tracks.push(Track::Seen { joint, keys: seen });
        }
        tracks.push(Track::Part {
            joint,
            part: Part::Move,
            keys: at,
        });
        let start = b.vertex_count();
        let own = CORNERS.map(|c| c.map(|v| v * size));
        for (p, n) in own.iter().zip(CORNERS) {
            b.vertex([0, 1, 2].map(|k| rest[k] + p[k]), Some(n), None, None)?;
        }
        for f in FACES {
            let [x, y, z] = f.map(|i| start + i as u32);
            b.triangle(x, y, z)?;
        }
        b.follow(
            start,
            own.to_vec(),
            CORNERS.to_vec(),
            joint,
            Hold::Joint(joint),
        );
    }
    if frames.len() > 1 {
        b.animated = true;
        motion.clips.push(Clip::new("", tracks));
        if let Some(held) = b.motion.take() {
            motion.pieces = held.pieces;
            b.motion = Some(motion);
        }
    } else {
        b.motion = None;
    }
    b.note(format!("motion capture of {names} points"));
    b.finish()
}
