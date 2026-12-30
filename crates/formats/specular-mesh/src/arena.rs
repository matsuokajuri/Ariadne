//! More models of games: Doom 3's (`.md5mesh`), Inter-Quake (`.iqm`), Unreal's (`.psk`,
//! `.pskx`), Blitz3D's (`.b3d`) and Warcraft III's (`.mdx`), with their skeletons and
//! animations. Those of Doom 3 and Unreal are in files of their own (`.md5anim`, `.psa`)
//! beside the model.

use crate::bones::{self, MOST, Place, even};
use crate::builder::Builder;
use crate::motion::{self, Clip, Hold, How, Keys, Local, Motion, Part, Track};
use crate::soup::{Bin, Joint, Skins, Soup, hang, wearing};
use crate::{Alpha, ImageData, Limits, Material, Mesh, Resolver, Result, Up, bad};

pub(crate) fn is_md5(d: &[u8]) -> bool {
    d.trim_ascii_start().starts_with(b"MD5Version")
}

pub(crate) fn is_iqm(d: &[u8]) -> bool {
    d.starts_with(b"INTERQUAKEMODEL\0") && Bin(d).u32(16) == 2
}

pub(crate) fn is_psk(d: &[u8]) -> bool {
    d.starts_with(b"ACTRHEAD") || d.starts_with(b"ANIMHEAD")
}

pub(crate) fn is_b3d(d: &[u8]) -> bool {
    d.starts_with(b"BB3D")
}

pub(crate) fn is_mdx(d: &[u8]) -> bool {
    d.starts_with(b"MDLX")
}

fn done(mut b: Builder, up: Up, moves: bool) -> Result<Mesh> {
    b.up = up;
    b.animated = moves;
    b.finish()
}

/// Names of files beside the model that hold animations, at most.
const MOST_FILES: usize = 200;

/// Words, with quoted ones in one piece and brackets left out.
fn words(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '(' | ')'));
        if rest.is_empty() || rest.starts_with("//") {
            return out;
        }
        let (word, tail) = match rest.strip_prefix('"') {
            Some(r) => r.split_once('"').unwrap_or((r, "")),
            None => {
                let end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
                rest.split_at(end)
            }
        };
        out.push(word);
        rest = tail;
    }
}

pub(crate) fn read_md5(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let text = String::from_utf8_lossy(d);
    if text
        .lines()
        .any(|l| l.trim_start().starts_with("hierarchy"))
    {
        let Some(a) = Md5Anim::read(&text, MOST) else {
            return bad("MD5 animation");
        };
        let clip = even(String::new(), a.rate, &a.frames, false);
        let own = |j: &(Option<usize>, Joint)| *j;
        let rest: Vec<_> = a.joints.iter().map(own).collect();
        return bones::draw(limits, Up::Z, &bones::stand(&rest), &[], vec![clip]);
    }
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let mut joints: Vec<(Option<usize>, Joint)> = Vec::new();
    let mut lines = text.lines().map(words).filter(|w| !w.is_empty());
    let number = |w: &str| w.parse::<f32>().ok().filter(|v| v.is_finite());
    while let Some(l) = lines.next() {
        match l[0] {
            "joints" => {
                for l in lines.by_ref().take_while(|l| l[0] != "}") {
                    let v: Vec<f32> = l.iter().skip(2).filter_map(|w| number(w)).collect();
                    let &[x, y, z, a, b, c, ..] = v.as_slice() else {
                        return bad("MD5 joints");
                    };
                    let up = l.get(1).and_then(|w| w.parse().ok());
                    joints.push((up, Joint::quat([x, y, z], md5_turn([a, b, c]))));
                }
                b.motion = Some(Motion::rig(hang(&joints)));
            }
            "mesh" => {
                let mut shader = String::new();
                let mut vertices = Vec::new();
                let mut weights = Vec::new();
                let mut s = Soup::default();
                for l in lines.by_ref().take_while(|l| l[0] != "}") {
                    let n = |i: usize| l.get(i).and_then(|w| number(w)).unwrap_or(0.0);
                    match l[0] {
                        "shader" => shader = l.get(1).copied().unwrap_or_default().to_owned(),
                        "vert" => {
                            s.uv.push([n(2), n(3)]);
                            vertices.push((n(4) as usize, n(5) as usize));
                        }
                        "tri" => s.faces.push(([n(2), n(3), n(4)].map(|v| v as u32), None)),
                        "weight" => weights.push((n(2) as usize, n(3), [n(4), n(5), n(6)])),
                        _ => {}
                    }
                }
                for (from, count) in vertices {
                    let mut p = [0.0; 3];
                    let mut pull = Vec::new();
                    for (n, much, at) in weights.iter().skip(from).take(count) {
                        let Some((_, j)) = joints.get(*n) else {
                            continue;
                        };
                        let q = j.place(*at);
                        p = [0, 1, 2].map(|k| p[k] + q[k] * much);
                        pull.push((*n as u32, *much));
                    }
                    s.at.push(p);
                    s.pull.push(pull);
                }
                // The shader is a name in the game's scripts; the picture is often called the
                // same, or that and `_d`.
                let mut named = |n: &str, b: &mut Builder| match shader.is_empty() {
                    true => None,
                    false => skins.named(n, b),
                };
                let plain = named(&shader, &mut b);
                let there = |t: &Option<u32>, b: &Builder| {
                    t.is_some_and(|t| matches!(b.images[t as usize], ImageData::Bytes { .. }))
                };
                let t = match there(&plain, &b) {
                    true => plain,
                    false => {
                        let d = named(&format!("{shader}_d"), &mut b);
                        if there(&d, &b) { d } else { plain }
                    }
                };
                let m = wearing(shader, t, &b);
                let m = b.add_material(m);
                for f in &mut s.faces {
                    f.1 = Some(m);
                }
                s.pour(&mut b)?;
            }
            _ => {}
        }
    }
    let mut left = MOST;
    for name in resolver.beside("md5anim").iter().take(MOST_FILES) {
        let anim = resolver.read(name, limits.max_side_file).ok();
        let anim = anim.and_then(|d| Md5Anim::read(&String::from_utf8_lossy(&d), left));
        let same = anim.filter(|a| a.joints.len() == joints.len() && a.frames.len() > 1);
        if let (Some(a), Some(m)) = (same, &mut b.motion) {
            left -= a.frames.len() * joints.len();
            let name = name.rsplit_once('.').map_or(&**name, |n| n.0);
            m.clips
                .push(even(name.to_owned(), a.rate, &a.frames, false));
        }
    }
    done(b, Up::Z, false)
}

/// The turn's fourth part is left out of the files.
fn md5_turn([a, b, c]: [f32; 3]) -> [f32; 4] {
    [a, b, c, -(1.0 - a * a - b * b - c * c).max(0.0).sqrt()]
}

/// Doom 3's `.md5anim`: a pose, and which of its numbers change with every frame.
struct Md5Anim {
    rate: f32,
    joints: Vec<(Option<usize>, Joint)>,
    frames: Vec<Vec<Place>>,
}

impl Md5Anim {
    /// None as well when it has more than `most` places of joints.
    fn read(text: &str, most: usize) -> Option<Md5Anim> {
        let mut lines = text.lines().map(words).filter(|w| !w.is_empty());
        if lines.next()?.first() != Some(&"MD5Version") {
            return None;
        }
        let number = |w: &str| w.parse::<f32>().ok().filter(|v| v.is_finite());
        let mut rate = 24.0;
        let mut up = Vec::new();
        // Which of the six numbers change, and where they start.
        let mut change: Vec<(u32, usize)> = Vec::new();
        let mut base: Vec<[f32; 6]> = Vec::new();
        let mut frames = Vec::new();
        while let Some(l) = lines.next() {
            let block = lines.by_ref().take_while(|l| l[0] != "}");
            match l[0] {
                "frameRate" => {
                    rate = number(l.get(1)?)?;
                    continue;
                }
                "hierarchy" => {
                    for l in block {
                        up.push(l.get(1)?.parse::<usize>().ok());
                        change.push((l.get(2)?.parse().ok()?, l.get(3)?.parse().ok()?));
                    }
                }
                "baseframe" => {
                    for l in block {
                        let v: Vec<f32> = l.iter().filter_map(|w| number(w)).collect();
                        base.push(*v.first_chunk()?);
                    }
                }
                "frame" => {
                    let v: Vec<f32> = block.flatten().filter_map(number).collect();
                    if (frames.len() + 1) * change.len() > most || base.len() != change.len() {
                        return None;
                    }
                    let place = |((flags, from), base): (&(u32, usize), &[f32; 6])| {
                        let mut own = *base;
                        let mut next = *from;
                        for (k, o) in own.iter_mut().enumerate() {
                            if flags >> k & 1 != 0 {
                                *o = v.get(next).copied().unwrap_or(*o);
                                next += 1;
                            }
                        }
                        let [x, y, z, a, b, c] = own;
                        Place::new([x, y, z], md5_turn([a, b, c]))
                    };
                    frames.push(change.iter().zip(&base).map(place).collect());
                }
                "bounds" => block.for_each(drop),
                _ => {}
            }
        }
        let first: &Vec<Place> = frames.first()?;
        let joints = (up.iter().zip(first)).map(|(up, p)| (*up, Joint::quat(p.at, p.turn)));
        Some(Md5Anim {
            rate,
            joints: joints.collect(),
            frames,
        })
    }
}

pub(crate) fn read_iqm(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let r = Bin(d);
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let n = r.len(48);
    let mut s = Soup::default();
    let (mut whose, mut much): (Vec<[u32; 4]>, Vec<[f32; 4]>) = Default::default();
    for a in r.table(r.len(52), r.len(44).min(64), 20)? {
        let (kind, format, size, at) = (r.u32(a), r.u32(a + 8), r.len(a + 12), r.len(a + 16));
        let wide = match format {
            0 | 1 => 1,
            2 | 3 | 6 => 2,
            4 | 5 | 7 => 4,
            _ => 8,
        };
        let fields = |k: usize| r.table(at, n, wide * size.max(k));
        match (kind, format) {
            (0, 7) if size >= 3 => s.at = fields(3)?.map(|v| r.v3(v)).collect(),
            (1, 7) if size >= 2 => s.uv = fields(2)?.map(|v| r.v2(v)).collect(),
            (2, 7) if size >= 3 => s.normals = fields(3)?.map(|v| r.v3(v)).collect(),
            (6, 1) if size >= 4 => {
                s.colors = fields(4)?
                    .map(|v| [0, 1, 2, 3].map(|k| r.u8(v + k)))
                    .collect();
            }
            (4, 1) if size >= 4 => {
                let four = |v| [0, 1, 2, 3].map(|k| u32::from(r.u8(v + k)));
                whose = fields(4)?.map(four).collect();
            }
            (4, 4 | 5) if size >= 4 => {
                let four = |v| [0, 4, 8, 12].map(|k| r.u32(v + k));
                whose = fields(4)?.map(four).collect();
            }
            (5, 1) if size >= 4 => {
                let four = |v| [0, 1, 2, 3].map(|k| f32::from(r.u8(v + k)));
                much = fields(4)?.map(four).collect();
            }
            (5, 7) if size >= 4 => {
                let four = |v| [0, 4, 8, 12].map(|k| r.f32(v + k));
                much = fields(4)?.map(four).collect();
            }
            _ => {}
        }
    }
    let joints: Vec<motion::Joint> = r
        .table(r.len(72), r.len(68).min(1 << 16), 48)?
        .enumerate()
        .map(|(i, j)| {
            let four = |v| [0, 4, 8, 12].map(|k| r.f32(v + k));
            let place = Place {
                at: r.v3(j + 8),
                turn: four(j + 20),
                size: r.v3(j + 36),
            };
            motion::Joint {
                parent: u32::try_from(r.i32(j + 4))
                    .ok()
                    .filter(|p| (*p as usize) < i),
                rest: place.local(),
            }
        })
        .collect();
    if whose.len() == n && much.len() == n && !joints.is_empty() {
        let bones = joints.len() as u32;
        let four = |(w, m): (&[u32; 4], &[f32; 4])| {
            let all = w.iter().copied().zip(m.iter().copied());
            all.filter(|(j, _)| *j < bones).collect()
        };
        s.pull = whose.iter().zip(&much).map(four).collect();
        let count = joints.len();
        let mut m = Motion::rig(joints);
        m.clips = iqm_clips(r, count)?;
        b.motion = Some(m);
    }
    let faces: Vec<[u32; 3]> = r
        .table(r.len(60), r.len(56), 12)?
        .map(|f| [0, 4, 8].map(|k| r.u32(f + k)))
        .collect();
    let text = |i: usize| r.text(r.len(32) + i, 260);
    for m in r.table(r.len(40), r.len(36), 24)? {
        let name = text(r.len(m + 4));
        let t = skins.named(&name, &mut b);
        let look = wearing(name, t, &b);
        let look = b.add_material(look);
        let mine = faces.iter().skip(r.len(m + 16)).take(r.len(m + 20));
        s.faces.extend(mine.map(|f| (*f, Some(look))));
    }
    s.pour(&mut b)?;
    done(b, Up::Z, r.u32(84) > 0)
}

fn iqm_clips(r: Bin<'_>, joints: usize) -> Result<Vec<Clip>> {
    let poses: Vec<usize> = r.table(r.len(80), r.len(76), 88)?.collect();
    let (frames, wide) = (r.len(92), r.len(96));
    let rows: Vec<usize> = r.table(r.len(100), frames, 2 * wide)?.collect();
    if poses.len() != joints || frames * joints > MOST {
        return Ok(Vec::new());
    }
    let frame = |row: usize| -> Vec<Place> {
        let mut next = row;
        let mut place = |p: &usize| {
            let mask = r.u32(p + 4);
            let v: [f32; 10] = std::array::from_fn(|k| {
                let base = r.f32(p + 8 + 4 * k);
                if mask >> k & 1 == 0 {
                    return base;
                }
                next += 2;
                base + f32::from(r.u16(next - 2)) * r.f32(p + 48 + 4 * k)
            });
            Place {
                at: [v[0], v[1], v[2]],
                turn: [v[3], v[4], v[5], v[6]],
                size: [v[7], v[8], v[9]],
            }
        };
        poses.iter().map(&mut place).collect()
    };
    let mut out = Vec::new();
    for a in r.table(r.len(88), r.len(84).min(4096), 20)? {
        let (first, count) = (r.len(a + 4), r.len(a + 8));
        let own: Vec<_> = rows
            .iter()
            .skip(first)
            .take(count)
            .map(|f| frame(*f))
            .collect();
        let name = r.text(r.len(32) + r.len(a), 260);
        out.push(even(name, r.f32(a + 12), &own, r.u32(a + 16) & 1 != 0));
    }
    Ok(out)
}

pub(crate) fn read_psk(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    if d.starts_with(b"ANIMHEAD") {
        return Psa::read(d).draw(limits);
    }
    let r = Bin(d);
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let mut points: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut wedges = Vec::new();
    let mut colors = Vec::new();
    let mut faces = Vec::new();
    let mut bones: Vec<PskBone> = Vec::new();
    let mut pull: Vec<Vec<(u32, f32)>> = Vec::new();
    let mut at = 0;
    while at + 32 <= d.len() {
        let (size, n) = (r.len(at + 24), r.len(at + 28));
        let from = at + 32;
        let all = r.table(from, n, size)?;
        match r.raw(at, 8) {
            b"PNTS0000" => points = all.map(|p| r.v3(p)).collect(),
            b"VTXNORMS" => normals = all.map(|p| r.v3(p)).collect(),
            b"VTXW0000" => {
                // Point numbers are wide where there are many.
                let wide = n > 65536;
                wedges = all
                    .map(|w| {
                        let p = if wide {
                            r.len(w)
                        } else {
                            usize::from(r.u16(w))
                        };
                        (p, r.v2(w + 4))
                    })
                    .collect();
            }
            b"VERTEXCO" => colors = all.map(|c| [0, 1, 2, 3].map(|k| r.u8(c + k))).collect(),
            b"FACE0000" => {
                faces = all
                    .map(|f| {
                        let v = [0, 2, 4].map(|k| u32::from(r.u16(f + k)));
                        (v, Some(u32::from(r.u8(f + 6))))
                    })
                    .collect();
            }
            b"FACE3200" => {
                faces = all
                    .map(|f| {
                        let v = [0, 4, 8].map(|k| r.u32(f + k));
                        (v, Some(u32::from(r.u8(f + 12))))
                    })
                    .collect();
            }
            b"REFSKELT" | b"REFSKEL0" => bones = PskBone::read(r, all),
            b"RAWWEIGH" | b"RAWW0000" => {
                pull.resize(points.len(), Vec::new());
                for w in all {
                    if let Some(p) = pull.get_mut(r.len(w + 4)) {
                        p.push((r.u32(w + 8), r.f32(w)));
                    }
                }
            }
            b"MATT0000" => {
                for m in all.take(4096) {
                    let name = r.text(m, 64);
                    let t = skins.named(&name, &mut b);
                    let look = wearing(name, t, &b);
                    b.add_material(look);
                }
            }
            _ => {}
        }
        at = from + n * size;
    }
    let looks = b.materials.len() as u32;
    let mut s = Soup::default();
    for (p, uv) in &wedges {
        s.at.push(points.get(*p).copied().unwrap_or_default());
        s.uv.push(*uv);
        if !normals.is_empty() {
            s.normals
                .push(normals.get(*p).copied().unwrap_or([0.0, 0.0, 1.0]));
        }
    }
    if colors.len() == s.at.len() {
        s.colors = colors;
    }
    s.faces = faces
        .into_iter()
        .map(|(f, m)| (f, m.filter(|m| *m < looks)))
        .collect();
    let count = bones.len() as u32;
    pull.iter_mut().for_each(|p| p.retain(|l| l.0 < count));
    if pull.iter().any(|p| !p.is_empty()) {
        let way = PskBone::way(&bones, &points, &pull);
        let own = |b: &PskBone| (b.up, b.joint(way));
        let rest: Vec<_> = bones.iter().map(own).collect();
        let mut m = Motion::rig(hang(&bones::stand(&rest)));
        m.clips = psa_clips(resolver, limits, &bones, way);
        b.motion = Some(m);
        let of = |(p, _): &(usize, _)| pull.get(*p).cloned().unwrap_or_default();
        s.pull = wedges.iter().map(of).collect();
    }
    s.pour(&mut b)?;
    done(b, Up::Z, false)
}

struct PskBone {
    name: String,
    up: Option<usize>,
    at: [f32; 3],
    turn: [f32; 4],
}

impl PskBone {
    fn read(r: Bin<'_>, all: impl Iterator<Item = usize>) -> Vec<PskBone> {
        let one = |(i, b): (usize, usize)| PskBone {
            name: r.text(b, 64).to_ascii_lowercase(),
            // The first is its own parent.
            up: usize::try_from(r.i32(b + 72)).ok().filter(|p| *p < i),
            turn: [0, 4, 8, 12].map(|k| r.f32(b + 76 + k)),
            at: r.v3(b + 92),
        };
        all.enumerate().map(one).collect()
    }

    /// The turns of all bones but the first are written the other way round; some programs
    /// write the first like the others, or all of them plainly.
    fn turned(turn: [f32; 4], first: bool, way: usize) -> [f32; 4] {
        let [x, y, z, w] = turn;
        match (way >> usize::from(first)) & 1 {
            0 => [x, y, z, w],
            _ => [-x, -y, -z, w],
        }
    }

    fn joint(&self, way: usize) -> Joint {
        Joint::quat(self.at, PskBone::turned(self.turn, self.up.is_none(), way))
    }

    /// Which way round the turns are: the one that puts the bones among the points they
    /// pull at.
    fn way(bones: &[PskBone], points: &[[f32; 3]], pull: &[Vec<(u32, f32)>]) -> usize {
        let mut sum = vec![([0.0f32; 3], 0.0f32); bones.len()];
        for (p, l) in points.iter().zip(pull) {
            for (j, w) in l {
                let (s, n) = &mut sum[*j as usize];
                *s = [0, 1, 2].map(|k| s[k] + p[k] * w);
                *n += w;
            }
        }
        let far = |way: usize| -> f32 {
            let own: Vec<_> = bones.iter().map(|b| (b.up, b.joint(way))).collect();
            let stand = bones::stand(&own);
            let off = stand.iter().zip(&sum).filter(|(_, (_, n))| *n > 0.0);
            off.map(|((_, j), (s, n))| {
                let d = [0, 1, 2].map(|k| s[k] / n - j.at[k]);
                d.iter().map(|v| v * v).sum::<f32>().sqrt()
            })
            .sum()
        };
        // The usual one first: it stays when they are alike.
        let all = [1, 3, 0, 2].map(|w| (w, far(w)));
        let best = all.iter().map(|a| a.1).fold(f32::INFINITY, f32::min);
        all.iter().find(|a| a.1 <= best * 1.001).map_or(1, |a| a.0)
    }
}

/// Unreal's animations for a skeleton, in `.psa` files beside the model: the one named after
/// it, or all that move its bones.
fn psa_clips(resolver: &dyn Resolver, limits: &Limits, bones: &[PskBone], way: usize) -> Vec<Clip> {
    let own = resolver.stem().map(|s| format!("{s}.psa"));
    let own = own.filter(|n| resolver.read(n, limits.max_side_file).is_ok());
    let names = own.map_or_else(|| resolver.beside("psa"), |n| vec![n]);
    let mut left = MOST;
    let mut out = Vec::new();
    for name in names.iter().take(MOST_FILES) {
        if let Ok(d) = resolver.read(name, limits.max_side_file) {
            out.extend(Psa::read(&d).clips(bones, way, &mut left));
        }
    }
    out
}

/// A `.psa` file: its bones, what is known of its animations, and where the places of all
/// bones in all frames are.
struct Psa<'a> {
    r: Bin<'a>,
    bones: Vec<PskBone>,
    infos: Vec<usize>,
    /// The first, how many, and how long each is.
    keys: (usize, usize, usize),
}

impl Psa<'_> {
    fn read(d: &[u8]) -> Psa<'_> {
        let mut out = Psa {
            r: Bin(d),
            bones: Vec::new(),
            infos: Vec::new(),
            keys: (0, 0, 32),
        };
        let r = out.r;
        let mut at = 0;
        while at + 32 <= d.len() {
            let (size, n) = (r.len(at + 24), r.len(at + 28));
            let from = at + 32;
            let Ok(all) = r.table(from, n, size) else {
                break;
            };
            match r.raw(at, 8) {
                b"BONENAME" => out.bones = PskBone::read(r, all),
                b"ANIMINFO" => out.infos = all.collect(),
                b"ANIMKEYS" => out.keys = (from, n, size.max(32)),
                _ => {}
            }
            at = from + n * size;
        }
        out
    }

    fn key(&self, nth: usize) -> ([f32; 3], [f32; 4]) {
        let k = self.keys.0 + nth * self.keys.2;
        (self.r.v3(k), [12, 16, 20, 24].map(|n| self.r.f32(k + n)))
    }

    /// Its animations for `bones`; none when it is for others.
    fn clips(&self, bones: &[PskBone], way: usize, left: &mut usize) -> Vec<Clip> {
        // Which of its tracks moves each bone.
        let find = |b: &PskBone| self.bones.iter().position(|n| n.name == b.name);
        let track: Vec<Option<usize>> = bones.iter().map(find).collect();
        if track.iter().filter(|t| t.is_some()).count() * 2 < bones.len() {
            return Vec::new();
        }
        let r = self.r;
        let mut out = Vec::new();
        for &i in &self.infos {
            let (wide, first, frames) = (r.len(i + 128), r.len(i + 160), r.len(i + 164));
            let cost = frames.saturating_mul(bones.len());
            let end = first.saturating_add(frames).saturating_mul(wide);
            if wide != self.bones.len() || end > self.keys.1 || cost > *left {
                continue;
            }
            *left -= cost;
            let place = |f: usize, (b, t): (&PskBone, &Option<usize>)| {
                let key = t.map(|t| self.key((first + f) * wide + t));
                let (at, turn) = key.unwrap_or((b.at, b.turn));
                Place::new(at, PskBone::turned(turn, b.up.is_none(), way))
            };
            let all: Vec<Vec<Place>> = (0..frames)
                .map(|f| bones.iter().zip(&track).map(|b| place(f, b)).collect())
                .collect();
            out.push(even(r.text(i, 64), r.f32(i + 152), &all, false));
        }
        out
    }

    /// The skeleton alone, as its first animation begins.
    fn draw(mut self, limits: &Limits) -> Result<Mesh> {
        if self.keys.1 >= self.bones.len() {
            for i in 0..self.bones.len() {
                (self.bones[i].at, self.bones[i].turn) = self.key(i);
            }
        }
        let way = 1;
        let mut left = MOST;
        let clips = self.clips(&self.bones, way, &mut left);
        let own = |b: &PskBone| (b.up, b.joint(way));
        let rest: Vec<_> = self.bones.iter().map(own).collect();
        bones::draw(limits, Up::Z, &bones::stand(&rest), &[], clips)
    }
}

/// The chunks (name, start, end) between `at` and `end`; `head`: a name and a size.
fn chunks(r: Bin<'_>, mut at: usize, end: usize) -> Vec<(&[u8], usize, usize)> {
    let end = end.min(r.0.len());
    let mut out = Vec::new();
    while at + 8 <= end {
        let to = (at + 8).saturating_add(r.len(at + 4)).min(end);
        out.push((&r.0[at..at + 4], at + 8, to));
        at = to;
    }
    out
}

pub(crate) fn read_b3d(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let r = Bin(d);
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let mut pictures: Vec<Option<u32>> = Vec::new();
    // A zero-ended text and where it ends.
    let text = |at: usize| {
        let t = r.raw(at, 1024);
        (String::from_utf8_lossy(t).into_owned(), at + t.len() + 1)
    };
    // Nodes still to visit, with the place and size of those around them.
    let mut todo: Vec<B3dNode> = Vec::new();
    let origin = Joint::euler([0.0; 3], [0.0; 3]);
    for (tag, from, to) in chunks(r, 12, (8 + r.len(4)).min(d.len())) {
        match tag {
            b"TEXS" => {
                let mut at = from;
                while at < to {
                    let (name, next) = text(at);
                    pictures.push(skins.named(&name, &mut b));
                    at = next + 28;
                }
            }
            b"BRUS" => {
                let n = r.len(from).min(8);
                let mut at = from + 4;
                while at < to {
                    let (name, next) = text(at);
                    let c = [0, 4, 8, 12].map(|k| r.f32(next + k).clamp(0.0, 1.0));
                    let ids = (0..n).filter_map(|i| usize::try_from(r.i32(next + 28 + 4 * i)).ok());
                    let texture = ids.filter_map(|i| *pictures.get(i)?).next();
                    b.add_material(Material {
                        name,
                        base_color: c,
                        texture,
                        ..Material::default()
                    });
                    at = next + 28 + 4 * n;
                }
            }
            b"NODE" => todo.push(B3dNode {
                span: (from, to),
                up: origin,
                big: [1.0; 3],
                joint: 0,
                mesh: None,
            }),
            _ => {}
        }
    }
    let looks = b.materials.len();
    let look = |i: i32| u32::try_from(i).ok().filter(|i| (*i as usize) < looks);
    let mut seen = 0;
    // The model is mirrored: the files count z the other way.
    let mut joints = vec![motion::Joint {
        parent: None,
        rest: Local::Whole(crate::builder::Affine([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
        ])),
    }];
    let mut meshes: Vec<B3dMesh> = Vec::new();
    let mut tracks: Vec<Track> = Vec::new();
    // Frames, and how many a second.
    let mut time = (0.0f32, 60.0f32);
    while let Some(B3dNode {
        span: (from, to),
        up,
        big,
        joint,
        mut mesh,
    }) = todo.pop()
    {
        seen += 1;
        if seen > 100_000 {
            break;
        }
        let (_, at) = text(from);
        let [w, x, y, z] = [24, 28, 32, 36].map(|k| r.f32(at + k));
        let long = (w * w + x * x + y * y + z * z).sqrt().max(1e-9);
        let (p, size) = (r.v3(at), r.v3(at + 12));
        // The turn is written the other way round.
        let own = Joint::quat(
            [0, 1, 2].map(|k| p[k] * big[k]),
            [-x / long, -y / long, -z / long, w / long],
        );
        let here = up.over(&own);
        let big = [0, 1, 2].map(|k| big[k] * size[k]);
        let plain = Place {
            at: p,
            turn: [-x / long, -y / long, -z / long, w / long],
            size,
        };
        joints.push(motion::Joint {
            parent: Some(joint),
            rest: plain.local(),
        });
        let joint = joints.len() as u32 - 1;
        let inside = chunks(r, at + 40, to);
        if inside.iter().any(|c| c.0 == b"MESH") {
            mesh = Some(meshes.len());
        }
        for (tag, from, to) in inside {
            match tag {
                b"NODE" => todo.push(B3dNode {
                    span: (from, to),
                    up: here,
                    big,
                    joint,
                    mesh,
                }),
                b"KEYS" => tracks.extend(b3d_keys(r, from, to, joint)),
                b"ANIM" => time = (r.len(from + 4) as f32, r.f32(from + 8)),
                b"BONE" => {
                    let Some(m) = mesh.and_then(|m| meshes.get_mut(m)) else {
                        continue;
                    };
                    for v in r.table(from, (to - from) / 8, 8)? {
                        if let Some(p) = m.pull.get_mut(r.len(v)) {
                            p.push((joint, r.f32(v + 4)));
                        }
                    }
                }
                b"MESH" => {
                    let all = r.i32(from);
                    let mut s = Soup::default();
                    for (tag, from, to) in chunks(r, from + 4, to) {
                        match tag {
                            b"VRTS" => {
                                let flags = r.u32(from);
                                let (sets, each) = (r.len(from + 4).min(8), r.len(from + 8).min(4));
                                let normal = if flags & 1 != 0 { 12 } else { 0 };
                                let color = if flags & 2 != 0 { 16 } else { 0 };
                                let size = 12 + normal + color + 4 * sets * each;
                                let n = (to - from).saturating_sub(12) / size;
                                for v in r.table(from + 12, n, size)? {
                                    let q = r.v3(v);
                                    let q = here.place([0, 1, 2].map(|k| q[k] * big[k]));
                                    s.at.push([q[0], q[1], -q[2]]);
                                    if normal > 0 {
                                        let q = here.aim(r.v3(v + 12));
                                        s.normals.push([q[0], q[1], -q[2]]);
                                    }
                                    if color > 0 {
                                        let c = v + 12 + normal;
                                        s.colors.push([0, 4, 8, 12].map(|k| {
                                            (r.f32(c + k).clamp(0.0, 1.0) * 255.0).round() as u8
                                        }));
                                    }
                                    if sets > 0 && each >= 2 {
                                        s.uv.push(r.v2(v + 12 + normal + color));
                                    }
                                }
                            }
                            b"TRIS" => {
                                let own = look(r.i32(from)).or(look(all));
                                for f in
                                    r.table(from + 4, (to - from).saturating_sub(4) / 12, 12)?
                                {
                                    s.faces.push(([0, 4, 8].map(|k| r.u32(f + k)), own));
                                }
                            }
                            _ => {}
                        }
                    }
                    meshes.push(B3dMesh {
                        first: b.vertex_count(),
                        at: s.at.clone(),
                        normals: s.normals.clone(),
                        pull: vec![Vec::new(); s.at.len()],
                        joint,
                    });
                    s.pour(&mut b)?;
                }
                _ => {}
            }
        }
    }
    let moves = !tracks.is_empty();
    if moves {
        let fps = if time.1 > 0.0 { time.1 } else { 60.0 };
        let keys = |t: &mut Track| {
            if let Track::Part { keys, .. } = t {
                keys.times.iter_mut().for_each(|t| *t /= fps);
            }
        };
        tracks.iter_mut().for_each(keys);
        let mut m = Motion::rig(joints);
        m.clips.push(Clip::new(String::new(), tracks));
        b.motion = Some(m);
        for m in meshes {
            // What no bone pulls at goes with the mesh.
            let own = |p: Vec<_>| match p.is_empty() {
                true => vec![(m.joint, 1.0)],
                false => p,
            };
            let hold = Hold::skin(0, m.pull.into_iter().map(own));
            b.follow(m.first, m.at, m.normals, m.joint, hold);
        }
    }
    done(b, Up::Y, moves)
}

/// A node still to visit.
struct B3dNode {
    span: (usize, usize),
    /// Where the one around it is.
    up: Joint,
    big: [f32; 3],
    joint: u32,
    /// The mesh whose bones are here.
    mesh: Option<usize>,
}

struct B3dMesh {
    first: u32,
    at: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    pull: Vec<Vec<(u32, f32)>>,
    joint: u32,
}

/// Moves, sizes and turns of a node, as many of them as the flags say; the times are frames.
fn b3d_keys(r: Bin<'_>, from: usize, to: usize, joint: u32) -> Vec<Track> {
    let flags = r.u32(from);
    let parts = [(1, Part::Move, 3), (2, Part::Size, 3), (4, Part::Turn, 4)];
    let own = parts.iter().filter(|p| flags & p.0 != 0);
    let size = 4 + own.clone().map(|p| 4 * p.2).sum::<usize>();
    let count = to.saturating_sub(from + 4) / size;
    let mut skip = 4;
    let mut out = Vec::new();
    for (_, part, width) in own {
        let mut keys = Keys {
            times: Vec::with_capacity(count),
            values: Vec::with_capacity(count * width),
            width: *width,
            how: How::Line,
        };
        for k in (0..count).map(|i| from + 4 + i * size) {
            let t = r.i32(k) as f32;
            if keys.times.last().is_some_and(|l| *l > t) {
                continue;
            }
            keys.times.push(t);
            let v = |n: usize| r.f32(k + skip + 4 * n);
            match part {
                Part::Turn => keys.values.extend([-v(1), -v(2), -v(3), v(0)]),
                _ => keys.values.extend([v(0), v(1), v(2)]),
            }
        }
        skip += 4 * width;
        out.push(Track::Part {
            joint,
            part: *part,
            keys,
        });
    }
    out
}

/// The bones of a Warcraft III model and what moves them.
#[derive(Default)]
struct War3Bones {
    /// By number: the one above, and the place it turns about.
    all: std::collections::BTreeMap<u32, (Option<u32>, [f32; 3])>,
    /// Where the keys of a bone are: its number, which part of it, the first byte.
    keys: Vec<(u32, Part, usize)>,
}

/// A surface of the model: its number, first vertex, places, normals and bones.
type War3Surface = (u32, u32, Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<Vec<(u32, f32)>>);

impl War3Bones {
    fn read(r: Bin<'_>, all: &[(&[u8], usize, usize)]) -> War3Bones {
        let mut out = War3Bones::default();
        let pivots = all
            .iter()
            .find(|c| c.0 == b"PIVT")
            .map_or((0, 0), |c| (c.1, c.2));
        for (tag, from, to) in all.iter().filter(|c| matches!(c.0, b"BONE" | b"HELP")) {
            let mut at = *from;
            while at + 96 <= *to {
                let end = at + r.len(at).max(96);
                let id = r.u32(at + 84);
                let up = Some(r.u32(at + 88)).filter(|p| *p != u32::MAX && *p != id);
                let pivot = pivots.0.saturating_add(12 * id as usize);
                let pivot = if pivot + 12 <= pivots.1 {
                    r.v3(pivot)
                } else {
                    [0.0; 3]
                };
                out.all.insert(id, (up, pivot));
                let mut p = at + 96;
                while p + 16 <= end.min(*to) {
                    let (part, width) = match r.raw(p, 4) {
                        b"KGTR" => (Part::Move, 3),
                        b"KGRT" => (Part::Turn, 4),
                        b"KGSC" => (Part::Size, 3),
                        _ => break,
                    };
                    out.keys.push((id, part, p + 4));
                    let each = if r.u32(p + 8) > 1 { 3 } else { 1 };
                    p += 16 + r.len(p + 4).min(r.0.len()) * (4 + 4 * width * each);
                }
                // Which surface a bone belongs to, and its visibility.
                at = end + if *tag == b"BONE" { 8 } else { 0 };
            }
        }
        out
    }

    fn hold(
        self,
        r: Bin<'_>,
        all: &[(&[u8], usize, usize)],
        b: &mut Builder,
        surfaces: Vec<War3Surface>,
    ) {
        let part = |tag: &[u8; 4]| all.iter().find(|c| c.0 == tag).map(|c| (c.1, c.2));
        let table = |tag: &[u8; 4], size: usize| {
            let (from, to) = part(tag).unwrap_or_default();
            (0..(to - from) / size).map(move |i| from + i * size)
        };
        // Those above come first.
        let mut order: Vec<u32> = Vec::new();
        let mut place: std::collections::HashMap<u32, u32> = Default::default();
        for id in self.all.keys() {
            let mut way = Vec::new();
            let mut next = Some(*id);
            while let Some(n) = next.filter(|n| !place.contains_key(n) && !way.contains(n)) {
                let Some(b) = self.all.get(&n) else { break };
                way.push(n);
                next = b.0;
            }
            for n in way.into_iter().rev() {
                place.insert(n, order.len() as u32);
                order.push(n);
            }
        }
        let joints = order.iter().map(|id| {
            let (up, own) = self.all[id];
            let base = up.and_then(|u| self.all.get(&u)).map_or([0.0; 3], |u| u.1);
            motion::Joint {
                parent: up.and_then(|u| place.get(&u).copied()),
                // A move and a turn of one's own, so that either may have keys.
                rest: Local::Parts {
                    t: [0, 1, 2].map(|k| f64::from(own[k] - base[k])),
                    r: [0.0, 0.0, 0.0, 1.0],
                    s: [1.0; 3],
                },
            }
        });
        let mut m = Motion::rig(joints.collect());
        // Joints that only say whose surface is there.
        let mut shown: std::collections::HashMap<u32, u32> = Default::default();
        for (number, ..) in &surfaces {
            let rest = Local::Whole(crate::builder::Affine::IDENTITY);
            shown.insert(*number, m.joint(None, rest));
        }
        let global: Vec<u32> = table(b"GLBS", 4).map(|g| r.u32(g)).collect();
        let mut alphas = Vec::new();
        if let Some((mut at, to)) = part(b"GEOA") {
            while at + 28 <= to {
                let end = at + r.len(at).max(28);
                let own = shown.get(&r.u32(at + 24));
                let keys =
                    (at + 28..end.min(to).saturating_sub(4)).find(|p| r.raw(*p, 4) == b"KGAO");
                alphas.extend(own.map(|j| (*j, r.f32(at + 4), keys.map(|k| k + 4))));
                at = end;
            }
        }
        let mut left = MOST;
        for s in table(b"SEQS", 132).take(4096) {
            let (start, end) = (r.u32(s + 80), r.u32(s + 84));
            let mut tracks = Vec::new();
            for (id, part, at) in &self.keys {
                let Some(joint) = place.get(id).copied() else {
                    continue;
                };
                let rest = match (part, m.joints[joint as usize].rest) {
                    (Part::Move, Local::Parts { t, .. }) => t.map(|v| v as f32),
                    _ => [0.0; 3],
                };
                let turn = *part == Part::Turn;
                let width = if turn { 4 } else { 3 };
                let keys = war3_keys(r, *at, width, turn, (start, end), &global, &mut left);
                let Some(mut keys) = keys else { continue };
                if *part == Part::Move {
                    for v in keys.values.chunks_exact_mut(3) {
                        v.iter_mut().zip(rest).for_each(|(v, r)| *v += r);
                    }
                }
                tracks.push(Track::Part {
                    joint,
                    part: *part,
                    keys,
                });
            }
            for (joint, alpha, at) in &alphas {
                let keys =
                    at.and_then(|at| war3_keys(r, at, 1, false, (start, end), &global, &mut left));
                let mut keys = keys.unwrap_or(Keys {
                    times: vec![0.0],
                    values: vec![*alpha],
                    width: 1,
                    how: How::Step,
                });
                // Gone when it is all but clear.
                for v in &mut keys.values {
                    *v = if *v > 0.05 { 1.0 } else { 0.0 };
                }
                tracks.push(Track::Seen {
                    joint: *joint,
                    keys,
                });
            }
            let long = end.saturating_sub(start) as f32 / 1000.0;
            m.clips.push(Clip::of(r.text(s, 80), long, tracks));
        }
        if m.clips.iter().all(|c| c.length() <= 0.0) {
            return;
        }
        b.motion = Some(m);
        for (number, first, at, normals, pull) in surfaces {
            let to_place = |l: Vec<(u32, f32)>| -> Vec<(u32, f32)> {
                let all = l.into_iter();
                all.filter_map(|(j, w)| Some((*place.get(&j)?, w)))
                    .collect()
            };
            let mut pull: Vec<_> = pull.into_iter().map(to_place).collect();
            pull.resize(at.len(), Vec::new());
            let hold = Hold::skin(0, pull.into_iter());
            b.follow(first, at, normals, shown[&number], hold);
        }
    }
}

/// The keys of a Warcraft III track within one animation, in seconds from its start; none
/// when there are none in it. Those that follow a clock of their own (`global`: how long it
/// goes round) are repeated.
fn war3_keys(
    r: Bin<'_>,
    at: usize,
    width: usize,
    turn: bool,
    (start, end): (u32, u32),
    global: &[u32],
    left: &mut usize,
) -> Option<Keys> {
    let (count, how) = (r.len(at), r.u32(at + 4));
    let each = if how > 1 { 3 } else { 1 };
    let size = 4 + 4 * width * each;
    let all: Vec<usize> = r.table(at + 12, count, size).ok()?.collect();
    let long = end.saturating_sub(start);
    let round = global.get(r.u32(at + 8) as usize).filter(|g| **g > 0);
    let own: Vec<(u32, usize)> = match round {
        None => all
            .into_iter()
            .map(|k| (r.u32(k), k))
            .filter(|(t, _)| (start..=end).contains(t))
            .map(|(t, k)| (t - start, k))
            .collect(),
        Some(g) => (0..=long / g)
            .flat_map(|i| all.iter().map(move |k| (i, *k)))
            .map(|(i, k)| (i.saturating_mul(*g).saturating_add(r.u32(k).min(*g)), k))
            .take_while(|(t, _)| *t <= long.saturating_add(*g))
            .take(*left)
            .collect(),
    };
    if own.is_empty() || own.len() > *left || !own.is_sorted_by_key(|k| k.0) {
        return None;
    }
    *left -= own.len();
    let value = |k: usize, which: usize| -> [f32; 4] {
        std::array::from_fn(|n| match n < width {
            true => r.f32(k + 4 + 4 * (which * width + n)),
            false => 0.0,
        })
    };
    let mut keys = Keys {
        times: Vec::with_capacity(own.len()),
        values: Vec::with_capacity(own.len() * width),
        width,
        how: if how == 0 { How::Step } else { How::Line },
    };
    for (i, (t, k)) in own.iter().enumerate() {
        let from = value(*k, 0);
        keys.times.push(*t as f32 / 1000.0);
        keys.values.extend(&from[..width]);
        let Some((next, l)) = own.get(i + 1).filter(|n| how > 1 && n.0 > *t) else {
            continue;
        };
        // Curved ways: a few steps between the keys are as good.
        let (to, leave, come) = (value(*l, 0), value(*k, 2), value(*l, 1));
        for step in 1..CURVED {
            let f = step as f32 / CURVED as f32;
            keys.times
                .push((*t as f32 + (next - t) as f32 * f) / 1000.0);
            let v = if turn {
                let a = motion::slerp(from, to, f);
                motion::slerp(a, motion::slerp(leave, come, f), 2.0 * f * (1.0 - f))
            } else {
                let (g, f2, f3) = (1.0 - f, f * f, f * f * f);
                let by = match how {
                    2 => [
                        2.0 * f3 - 3.0 * f2 + 1.0,
                        f3 - 2.0 * f2 + f,
                        f3 - f2,
                        3.0 * f2 - 2.0 * f3,
                    ],
                    _ => [g * g * g, 3.0 * f * g * g, 3.0 * f2 * g, f3],
                };
                [0, 1, 2, 3]
                    .map(|n| from[n] * by[0] + leave[n] * by[1] + come[n] * by[2] + to[n] * by[3])
            };
            keys.values.extend(&v[..width]);
        }
    }
    Some(keys)
}

/// Straight steps for a curved way from one key to the next.
const CURVED: u32 = 6;

pub(crate) fn read_mdx(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let r = Bin(d);
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let all = chunks(r, 4, d.len());
    let part = |tag: &[u8; 4]| all.iter().find(|c| c.0 == tag).map(|c| (c.1, c.2));
    let version = part(b"VERS").map_or(800, |c| r.u32(c.0));
    // A colour stands for the player's own (kind 1 and 2) or another replaced picture.
    let mut pictures: Vec<(u32, Option<u32>)> = Vec::new();
    if let Some((from, to)) = part(b"TEXS") {
        for t in r.table(from, (to - from) / 268, 268)? {
            pictures.push((r.u32(t), skins.named(&r.text(t + 4, 260), &mut b)));
        }
    }
    if let Some((from, to)) = part(b"MTLS") {
        let mut at = from;
        while at + 12 < to {
            let size = r.len(at).max(12);
            // The layers of the look, bottom first.
            let mut layer = at + 12;
            if version > 800 && version < 1100 {
                layer += 80;
            }
            let count = r.len(layer + 4);
            layer += 8;
            let mut base = None;
            let mut own = false;
            for _ in 0..count.min(16) {
                let (mode, id) = (r.u32(layer + 4), r.len(layer + 12));
                match pictures.get(id) {
                    Some((1 | 2, _)) => own = true,
                    Some((_, Some(t))) if base.is_none() => base = Some((mode, *t)),
                    _ => {}
                }
                layer += r.len(layer).max(4);
            }
            let mut m = wearing(String::new(), base.map(|b| b.1), &b);
            // What the picture leaves open shows the player's colour below it.
            m.alpha = match base {
                _ if own => Alpha::Opaque,
                Some((1, _)) => Alpha::Mask(0.75),
                Some((2.., _)) => Alpha::Blend { front: false },
                _ => Alpha::Opaque,
            };
            b.add_material(m);
            at += size;
        }
    }
    let looks = b.materials.len() as u32;
    let bones = War3Bones::read(r, &all);
    let mut surfaces = Vec::new();
    let mut number = 0;
    let (from, to) = part(b"GEOS").unwrap_or_default();
    let mut at = from;
    while at + 4 < to {
        let end = (at + r.len(at).max(4)).min(to);
        let mut p = at + 4;
        at = end;
        let mut s = Soup::default();
        let mut kinds = Vec::new();
        let mut counts = Vec::new();
        let mut list: Vec<u32> = Vec::new();
        // Vertices name a group of bones; or up to four bones with their weights.
        let (mut group, mut sizes, mut members) = (Vec::new(), Vec::new(), Vec::new());
        let mut skin: Vec<Vec<(u32, f32)>> = Vec::new();
        let own = number;
        number += 1;
        let mut look = None;
        let mut skip = false;
        while p + 8 <= end {
            let n = r.len(p + 4);
            let body = p + 8;
            let mut table = |size: usize| {
                p = body.saturating_add(n.saturating_mul(size));
                r.table(body, n, size)
            };
            match &d[body - 8..body - 4] {
                b"VRTX" => s.at = table(12)?.map(|v| r.v3(v)).collect(),
                b"NRMS" => s.normals = table(12)?.map(|v| r.v3(v)).collect(),
                b"PTYP" => kinds = table(4)?.map(|v| r.u32(v)).collect(),
                b"PCNT" => counts = table(4)?.map(|v| r.len(v)).collect(),
                b"PVTX" => list = table(2)?.map(|v| r.u16(v).into()).collect(),
                b"GNDX" => group = table(1)?.map(|v| usize::from(r.u8(v))).collect(),
                b"SKIN" => {
                    p = body.saturating_add(n);
                    let four = |v: usize| {
                        let all = (0..4).map(|k| (r.u8(v + k).into(), f32::from(r.u8(v + 4 + k))));
                        all.collect()
                    };
                    skin = r.table(body, n / 8, 8)?.map(four).collect();
                }
                b"MTGC" => sizes = table(4)?.map(|v| r.len(v)).collect(),
                b"TANG" => drop(table(16)?),
                b"UVBS" => {
                    let uv: Vec<[f32; 2]> = table(8)?.map(|v| r.v2(v)).collect();
                    if s.uv.is_empty() {
                        s.uv = uv;
                    }
                }
                // How many sets of texture coordinates follow.
                b"UVAS" => p = body,
                b"MATS" => {
                    members = table(4)?.map(|v| r.u32(v)).collect();
                    look = Some(r.u32(p)).filter(|m| *m < looks);
                    p += 12;
                    if version > 800 {
                        // Coarser levels of detail say so.
                        skip = r.i32(p) > 0;
                        p += 84;
                    }
                    // The bounds, one more for every animation.
                    p += 28;
                    p += 4 + 28 * r.len(p).min(d.len());
                }
                _ => break,
            }
        }
        if skip {
            continue;
        }
        let mut first = 0;
        for (kind, n) in kinds.iter().zip(counts) {
            let run = &list[first..(first + n).min(list.len())];
            first = (first + n).min(list.len());
            if *kind == 4 {
                s.faces
                    .extend(run.as_chunks::<3>().0.iter().map(|f| (*f, look)));
            }
        }
        if skin.len() != s.at.len() {
            let mut from = 0;
            let mut groups: Vec<Vec<(u32, f32)>> = Vec::new();
            for n in sizes {
                let all = members.iter().skip(from).take(n);
                groups.push(all.map(|j| (*j, 1.0)).collect());
                from = from.saturating_add(n);
            }
            let of = |g: &usize| groups.get(*g).cloned().unwrap_or_default();
            skin = group.iter().map(of).collect();
        }
        surfaces.push((own, b.vertex_count(), s.at.clone(), s.normals.clone(), skin));
        s.pour(&mut b)?;
    }
    let title = part(b"MODL").map(|c| r.text(c.0, 80));
    let moves = part(b"SEQS").is_some_and(|c| c.1 > c.0);
    bones.hold(r, &all, &mut b, surfaces);
    let mut m = done(b, Up::Z, moves)?;
    m.title = title.filter(|t| !t.is_empty());
    Ok(m)
}

#[cfg(test)]
mod tests;
