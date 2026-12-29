//! Valve's models: Half-Life's compiled ones (`.mdl`, "IDST" version 10, pictures inside or
//! in `<model>t.mdl`), those of the Source engine (versions 44 to 49, with their `.vvd` and
//! `.vtx` files beside them), and the text files both are made from (`.smd`), with their
//! skeletons and animations (a `.smd` holds one; those beside the model that move the same
//! bones are taken along).

use crate::bones::{self, MOST, Place, even};
use crate::builder::{Affine, Builder};
use crate::motion::{self, Clip, Motion};
use crate::soup::{Bin, Joint, Skins, Soup, hang, tga, wearing};
use crate::{Alpha, Error, Limits, Mesh, Resolver, Result, Up, bad};

const MOST_BONES: usize = 1024;

pub(crate) fn is_mdl(d: &[u8]) -> bool {
    d.starts_with(b"IDST") && matches!(Bin(d).u32(4), 10 | 44..=49)
}

pub(crate) fn read_mdl(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let mut b = Builder::new(limits);
    b.up = Up::Z;
    let old = Bin(d).u32(4) == 10;
    let title = if old {
        half_life(d, resolver, &mut b)?;
        Bin(d).text(8, 64)
    } else {
        source(d, resolver, &mut b)?;
        Bin(d).text(12, 64)
    };
    // Sequences.
    b.animated = Bin(d).len(if old { 164 } else { 188 }) > 0;
    let mut m = b.finish()?;
    m.title = Some(title).filter(|t| !t.is_empty());
    Ok(m)
}

fn half_life(d: &[u8], resolver: &dyn Resolver, b: &mut Builder) -> Result<()> {
    let r = Bin(d);
    let own = |at: usize| {
        let up = usize::try_from(r.i32(at + 32)).ok();
        (up, Joint::euler(r.v3(at + 64), r.v3(at + 76)))
    };
    let own: Vec<_> = r
        .table(r.len(144), r.len(140).min(MOST_BONES), 112)?
        .map(own)
        .collect();
    let stand = bones::stand(&own);
    let bones: Vec<Joint> = stand.iter().map(|b| b.1).collect();
    let mut motion = Motion::rig(hang(&stand));
    motion.clips = sequences(r, resolver, b.limits.max_side_file)?;
    b.motion = Some(motion);
    // The pictures are in a file of their own when many models share them.
    let other;
    let mut t = r;
    if r.len(180) == 0 {
        let name = r.text(8, 64);
        let stem = name.rsplit(['/', '\\']).next().unwrap_or("");
        let stem = stem.strip_suffix(".mdl").unwrap_or(stem);
        let tries = resolver.stem().into_iter().chain([stem.to_owned()]);
        other = tries
            .flat_map(|s| [format!("{s}t.mdl"), format!("{s}T.mdl")])
            .find_map(|n| resolver.read(&n, b.limits.max_side_file).ok())
            .filter(|d| d.starts_with(b"IDST"));
        if let Some(o) = &other {
            t = Bin(o);
        } else {
            b.note("textures are not loaded");
        }
    }
    let mut sizes = Vec::new();
    for at in t.table(t.len(184), t.len(180).min(4096), 80)? {
        let (flags, w, h, from) = (
            t.u32(at + 64),
            t.len(at + 68),
            t.len(at + 72),
            t.len(at + 76),
        );
        sizes.push([w.max(1) as f32, h.max(1) as f32]);
        let end = w.checked_mul(h).and_then(|n| n.checked_add(from));
        let end = end.filter(|e| e + 768 <= t.0.len());
        let picture = end.and_then(|end| {
            let color = |i: usize| t.0[end + i];
            let pixels = t.0[from..end].iter().map(|i| {
                let k = 3 * usize::from(*i);
                // The last colour is a hole where the picture says so.
                let a = if flags & 0x40 != 0 && *i == 255 {
                    0
                } else {
                    255
                };
                [color(k), color(k + 1), color(k + 2), a]
            });
            b.add_image(tga(w, h, pixels))
        });
        let mut m = wearing(t.text(at, 64), picture, b);
        if flags & 0x40 != 0 {
            m.alpha = Alpha::Mask(0.5);
        }
        b.add_material(m);
    }
    let skin = |i: usize| match t.len(192) {
        n if i < n => usize::from(t.u16(t.len(200) + 2 * i)),
        _ => i,
    };
    for part in r.table(r.len(208), r.len(204).min(1024), 76)? {
        // A part has variants; the first is worn by default.
        let Some(model) = r
            .table(r.len(part + 72), r.len(part + 64).min(1), 112)?
            .next()
        else {
            continue;
        };
        let bone = |table: usize, i: usize| bones.get(usize::from(r.u8(table + i)));
        let vertices = r.len(model + 80);
        let at: Vec<[f32; 3]> = r
            .table(r.len(model + 88), vertices, 12)?
            .enumerate()
            .map(|(i, v)| match bone(r.len(model + 84), i) {
                Some(j) => j.place(r.v3(v)),
                None => r.v3(v),
            })
            .collect();
        let normals: Vec<[f32; 3]> = r
            .table(r.len(model + 100), r.len(model + 92), 12)?
            .enumerate()
            .map(|(i, v)| match bone(r.len(model + 96), i) {
                Some(j) => j.aim(r.v3(v)),
                None => r.v3(v),
            })
            .collect();
        for mesh in r.table(r.len(model + 76), r.len(model + 72), 20)? {
            let material = skin(r.len(mesh + 8));
            let size = sizes.get(material).copied().unwrap_or([1.0; 2]);
            let look = (material < sizes.len()).then_some(material as u32);
            let mut s = Soup::default();
            let mut at_cmd = r.len(mesh + 4);
            loop {
                let n = r.i16(at_cmd);
                at_cmd += 2;
                let count = usize::from(n.unsigned_abs());
                if count == 0 || at_cmd + 8 * count > d.len() {
                    break;
                }
                let first = s.at.len() as u32;
                for v in (0..count).map(|i| at_cmd + 8 * i) {
                    let (p, q) = (usize::from(r.u16(v)), usize::from(r.u16(v + 2)));
                    s.at.push(at.get(p).copied().unwrap_or_default());
                    let whose = u32::from(r.u8(r.len(model + 84) + p));
                    s.pull.push(match (whose as usize) < bones.len() {
                        true => vec![(whose, 1.0)],
                        false => Vec::new(),
                    });
                    s.normals
                        .push(normals.get(q).copied().unwrap_or([0.0, 0.0, 1.0]));
                    s.uv.push([
                        f32::from(r.i16(v + 4)) / size[0],
                        f32::from(r.i16(v + 6)) / size[1],
                    ]);
                }
                at_cmd += 8 * count;
                for i in 2..count as u32 {
                    let (a, b) = match (n < 0, i % 2) {
                        (true, _) => (0, i - 1),
                        (_, 0) => (i - 2, i - 1),
                        _ => (i - 1, i - 2),
                    };
                    s.faces.push(([first + a, first + b, first + i], look));
                }
            }
            s.pour(b)?;
        }
    }
    Ok(())
}

/// Half-Life's sequences: for every bone the way each of its six numbers goes, in runs of
/// frames. Those of a group other than the first are in a file of the group's own.
fn sequences(r: Bin<'_>, resolver: &dyn Resolver, max: usize) -> Result<Vec<Clip>> {
    let bones: Vec<usize> = r
        .table(r.len(144), r.len(140).min(MOST_BONES), 112)?
        .collect();
    let mut files: std::collections::HashMap<usize, Option<Vec<u8>>> = Default::default();
    let mut left = MOST;
    let mut out = Vec::new();
    for q in r.table(r.len(168), r.len(164).min(4096), 176)? {
        let (frames, group) = (r.len(q + 56), r.len(q + 156));
        let cost = frames.saturating_mul(bones.len());
        if frames == 0 || cost > left {
            continue;
        }
        let mut from = r.len(q + 124);
        let data = match group {
            0 => {
                from = from.saturating_add(r.len(r.len(176) + 100));
                r
            }
            _ => {
                let file = files.entry(group).or_insert_with(|| {
                    let name = format!("{}{group:02}.mdl", resolver.stem()?);
                    let file = resolver.read(&name, max).ok()?;
                    file.starts_with(b"IDSQ").then_some(file)
                });
                match file {
                    Some(f) => Bin(f),
                    None => continue,
                }
            }
        };
        if from + 12 * bones.len() > data.0.len() {
            continue;
        }
        left -= cost;
        // A walk goes nowhere here: the game itself moves the figure.
        let (still, whose) = (r.u32(q + 68), r.len(q + 72));
        let mut all = vec![Vec::with_capacity(bones.len()); frames];
        for (i, b) in bones.iter().enumerate() {
            let own: [Vec<f32>; 6] = std::array::from_fn(|k| {
                let (base, scale) = (r.f32(b + 64 + 4 * k), r.f32(b + 88 + 4 * k));
                let at = from + 12 * i;
                let skip = usize::from(data.u16(at + 2 * k));
                let run = (skip > 0).then_some(at + skip);
                run_length(data, run, frames)
                    .map(|v| base + v * scale)
                    .collect()
            });
            for (f, all) in all.iter_mut().enumerate() {
                let mut at = [own[0][f], own[1][f], own[2][f]];
                for (k, v) in at.iter_mut().enumerate() {
                    if i == whose && still >> k & 1 != 0 {
                        *v = 0.0;
                    }
                }
                let j = Joint::euler(at, [own[3][f], own[4][f], own[5][f]]);
                all.push(Place::from(&j));
            }
        }
        out.push(even(
            r.text(q, 32),
            r.f32(q + 32),
            &all,
            r.u32(q + 36) & 1 != 0,
        ));
    }
    Ok(out)
}

/// The numbers at `at` for `frames` frames: runs that say how many are written and for how
/// many frames they stand, the last one written staying. Zeros where there are none.
fn run_length(d: Bin<'_>, at: Option<usize>, frames: usize) -> impl Iterator<Item = f32> {
    let mut at = at;
    let (mut written, mut stand, mut k) = (0, 0, 0);
    (0..frames).map(move |_| {
        let Some(p) = &mut at else { return 0.0 };
        while k >= stand {
            if stand > 0 {
                *p += 2 * (written + 1);
                k = 0;
            }
            (written, stand) = (usize::from(d.u8(*p)), usize::from(d.u8(*p + 1)));
            if stand == 0 {
                at = None;
                return 0.0;
            }
        }
        k += 1;
        f32::from(d.i16(*p + 2 * k.min(written)))
    })
}

/// The Source engine's: the vertices are in the `.vvd`, the triangles in the `.vtx`, and the
/// `.mdl` says which vertices and which material a mesh takes.
fn source(d: &[u8], resolver: &dyn Resolver, b: &mut Builder) -> Result<()> {
    let r = Bin(d);
    let name = r.text(12, 64);
    let named = name.rsplit(['/', '\\']).next().unwrap_or("").to_owned();
    let named = named.strip_suffix(".mdl").unwrap_or(&named).to_owned();
    let stems: Vec<String> = resolver.stem().into_iter().chain([named]).collect();
    let max = b.limits.max_side_file;
    let beside = |ends: &[&str]| {
        stems
            .iter()
            .flat_map(|s| ends.iter().map(move |e| format!("{s}.{e}")))
            .find_map(|n| resolver.read(&n, max).ok())
    };
    let missing = |end: &str| {
        let stem = stems.first().map_or("", String::as_str);
        Error::Unsupported(format!("\"{stem}.{end}\" is missing beside the model"))
    };
    let vvd = beside(&["vvd"]).ok_or_else(|| missing("vvd"))?;
    let vtx = beside(&["dx90.vtx", "dx80.vtx", "sw.vtx", "vtx"]).ok_or_else(|| missing("vtx"))?;
    let (v, x) = (Bin(&vvd), Bin(&vtx));
    if !vvd.starts_with(b"IDSV") || x.u32(0) != 7 {
        return bad("the model's vertex files");
    }
    // The vertices of the finest level: all in one piece, or in several put together.
    let count = v.len(16);
    let base = v.len(56);
    let mut vertices: Vec<usize> = Vec::new();
    if v.len(48) == 0 {
        vertices.extend(v.table(base, count, 48)?);
    } else {
        for f in v.table(v.len(52), v.len(48), 12)? {
            let (from, n) = (v.len(f + 4), v.len(f + 8));
            vertices.extend(v.table(base + 48 * from.min(vvd.len()), n, 48)?);
        }
    }
    // Pictures: material files that name others, in folders of their own. One lying beside
    // the model is used.
    let mut skins = Skins::new(resolver);
    let textures = r.len(208);
    for at in r.table(textures, r.len(204).min(4096), 64)? {
        let name = r.text(at + r.len(at), 260);
        let file = name.rsplit(['/', '\\']).next().unwrap_or("").to_owned();
        let picture = skins.named(&file, b);
        let m = wearing(name, picture, b);
        b.add_material(m);
    }
    let looks = b.materials.len();
    let bones = source_bones(r)?;
    let count = bones.0.len();
    if count > 0 {
        let mut m = Motion::rig(bones.0);
        m.skins[0].inverse = bones.1;
        m.clips = source_clips(r)?;
        b.motion = Some(m);
    }
    let skin = |i: usize| match r.len(220) {
        n if i < n => usize::from(r.u16(r.len(228) + 2 * i)),
        _ => i,
    };
    let parts = r.table(r.len(236), r.len(232).min(1024), 16)?;
    let xparts = x.table(x.len(32), x.len(28).min(1024), 8)?;
    for (part, xpart) in parts.zip(xparts) {
        let models = r.table(part + r.len(part + 12), r.len(part + 4), 148)?;
        let xmodels = x.table(xpart + x.len(xpart + 4), x.len(xpart), 8)?;
        for (k, (model, xmodel)) in models.zip(xmodels).enumerate() {
            if k > 0 || x.len(xmodel) == 0 {
                continue;
            }
            // The finest level of detail.
            let level = xmodel + x.len(xmodel + 4);
            // A byte offset into all vertices.
            let start = r.len(model + 84) / 48;
            let meshes = r.table(model + r.len(model + 76), r.len(model + 72), 116)?;
            let xmeshes = x.table(level + x.len(level + 4), x.len(level), 9)?;
            for (mesh, xmesh) in meshes.zip(xmeshes) {
                let look = skin(r.len(mesh));
                let look = (look < looks).then_some(look as u32);
                let own = start + r.len(mesh + 12);
                for g in x.table(xmesh + x.len(xmesh + 4), x.len(xmesh), 25)? {
                    let mut s = Soup::default();
                    for p in x.table(g + x.len(g + 4), x.len(g), 9)? {
                        let i = own + usize::from(x.u16(p + 4));
                        let at = vertices.get(i).copied().unwrap_or(usize::MAX - 64);
                        s.at.push(v.v3(at + 16));
                        let pull = (0..usize::from(v.u8(at + 15).min(3)))
                            .map(|k| (u32::from(v.u8(at + 12 + k)), v.f32(at + 4 * k)))
                            .filter(|(j, _)| (*j as usize) < count);
                        s.pull.push(pull.collect());
                        s.normals.push(v.v3(at + 28));
                        s.uv.push(v.v2(at + 40));
                    }
                    let list: Vec<u32> = x
                        .table(g + x.len(g + 12), x.len(g + 8), 2)?
                        .map(|i| x.u16(i).into())
                        .collect();
                    s.faces = list.as_chunks::<3>().0.iter().map(|f| (*f, look)).collect();
                    s.pour(b)?;
                }
            }
        }
    }
    Ok(())
}

/// The joints of a Source model, and for each the way from the model to it at rest.
fn source_bones(r: Bin<'_>) -> Result<(Vec<motion::Joint>, Vec<Affine>)> {
    let mut joints = Vec::new();
    let mut inverse = Vec::new();
    for (i, at) in r
        .table(r.len(160), r.len(156).min(MOST_BONES), 216)?
        .enumerate()
    {
        let turn = [0, 4, 8, 12].map(|k| r.f32(at + 44 + k));
        joints.push(motion::Joint {
            parent: u32::try_from(r.i32(at + 4))
                .ok()
                .filter(|p| (*p as usize) < i),
            rest: Place::new(r.v3(at + 32), turn).local(),
        });
        let row = |k: usize| [0, 4, 8, 12].map(|c| f64::from(r.f32(at + 96 + 16 * k + c)));
        inverse.push(Affine([row(0), row(1), row(2)]));
    }
    Ok((joints, inverse))
}

/// The Source model's own animations. Those that only add to others are left out, and so
/// are those kept in a file for all the game's figures.
fn source_clips(r: Bin<'_>) -> Result<Vec<Clip>> {
    let bones: Vec<usize> = r
        .table(r.len(160), r.len(156).min(MOST_BONES), 216)?
        .collect();
    // What stands still is where the bone says.
    let rest: Vec<Place> = (bones.iter())
        .map(|b| Place::new(r.v3(b + 32), [0, 4, 8, 12].map(|k| r.f32(b + 44 + k))))
        .collect();
    let mut left = MOST;
    let mut out = Vec::new();
    for a in r.table(r.len(184), r.len(180).min(4096), 100)? {
        let (flags, frames) = (r.u32(a + 12), r.len(a + 16));
        let cost = frames.saturating_mul(bones.len());
        // Added to others; all at rest; in another file.
        if flags & (0x4 | 0x20) != 0 || r.len(a + 52) != 0 || frames < 2 || cost > left {
            continue;
        }
        left -= cost;
        let mut all: Vec<Vec<Place>> = vec![rest.clone(); frames];
        // Long ones are cut into pieces of so many frames.
        let each = r.len(a + 84);
        let pieces = frames.checked_div(each).map_or(1, |n| n + 2);
        for piece in 0..pieces {
            let (mut at, first, count) = match each {
                0 => (a + r.len(a + 56), 0, frames),
                _ => {
                    let s = a + r.len(a + 80) + 8 * piece;
                    if r.len(s) != 0 {
                        continue;
                    }
                    let first = (piece * each).min(frames);
                    (a + r.len(s + 4), first, each.min(frames - first))
                }
            };
            for _ in 0..bones.len() {
                let (bone, kind) = (usize::from(r.u8(at)), r.u8(at + 1));
                let Some(b) = bones.get(bone).copied().filter(|_| at + 4 <= r.0.len()) else {
                    break;
                };
                source_track(r, at, kind, b, &mut all[first..first + count], bone);
                match r.u16(at + 2) {
                    0 => break,
                    n => at += usize::from(n),
                }
            }
        }
        let name = r.text(a + r.len(a + 4), 260);
        let name = name.trim_start_matches('@').to_owned();
        out.push(even(name, r.f32(a + 8), &all, flags & 1 != 0));
    }
    Ok(out)
}

/// One bone's part of an animation: a turn and a move, each written once or run by run.
fn source_track(r: Bin<'_>, at: usize, kind: u8, b: usize, out: &mut [Vec<Place>], bone: usize) {
    let mut p = at + 4;
    let from = |k: usize| u32::from(r.u16(k));
    if kind & 0x20 != 0 {
        let v = u64::from(r.u32(p)) | u64::from(r.u32(p + 4)) << 32;
        let part = |n: u32| ((v >> n & 0x1F_FFFF) as f32 - 1_048_576.0) / 1_048_576.5;
        let turn = full_turn([part(0), part(21), part(42)], v >> 63 != 0);
        out.iter_mut().for_each(|f| f[bone].turn = turn);
        p += 8;
    } else if kind & 0x2 != 0 {
        let z = from(p + 4);
        let v = [
            (from(p) as f32 - 32768.0) / 32768.0,
            (from(p + 2) as f32 - 32768.0) / 32768.0,
            ((z & 0x7FFF) as f32 - 16384.0) / 16384.0,
        ];
        let turn = full_turn(v, z & 0x8000 != 0);
        out.iter_mut().for_each(|f| f[bone].turn = turn);
        p += 6;
    }
    let runs = |p: usize, base: [f32; 3], scale: [f32; 3]| -> [Vec<f32>; 3] {
        std::array::from_fn(|k| {
            let skip = r.i16(p + 2 * k).max(0) as usize;
            let run = (skip > 0).then_some(p + skip);
            run_length(r, run, out.len())
                .map(|v| base[k] + v * scale[k])
                .collect()
        })
    };
    let mut turns = None;
    if kind & 0x8 != 0 {
        turns = Some(runs(p, r.v3(b + 60), r.v3(b + 84)));
        p += 6;
    }
    let mut moves = None;
    if kind & 0x1 != 0 {
        let at = [0, 2, 4].map(|k| half(r.u16(p + k)));
        out.iter_mut().for_each(|f| f[bone].at = at);
    } else if kind & 0x4 != 0 {
        moves = Some(runs(p, r.v3(b + 32), r.v3(b + 72)));
    }
    for (i, f) in out.iter_mut().enumerate() {
        if let Some(t) = &turns {
            let j = Joint::euler([0.0; 3], [t[0][i], t[1][i], t[2][i]]);
            f[bone].turn = Place::from(&j).turn;
        }
        if let Some(m) = &moves {
            f[bone].at = [m[0][i], m[1][i], m[2][i]];
        }
    }
}

fn full_turn(v: [f32; 3], minus: bool) -> [f32; 4] {
    let w = (1.0 - v.iter().map(|c| c * c).sum::<f32>()).max(0.0).sqrt();
    [v[0], v[1], v[2], if minus { -w } else { w }]
}

/// A number of sixteen bits.
fn half(v: u16) -> f32 {
    let sign = if v & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (e, m) = (i32::from(v >> 10 & 0x1F), f32::from(v & 0x3FF));
    match e {
        0 => sign * m * (2.0f32).powi(-24),
        31 => 0.0,
        _ => sign * (1.0 + m / 1024.0) * (2.0f32).powi(e - 15),
    }
}

pub(crate) fn is_smd(d: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&d[..d.len().min(4096)]).into_owned();
    let mut lines = head
        .lines()
        .map(|l| l.split("//").next().unwrap_or("").trim())
        .filter(|l| !l.is_empty());
    lines.next().is_some_and(|l| l.starts_with("version "))
        && lines.next().is_some_and(|l| l == "nodes")
}

pub(crate) fn read_smd(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let text = String::from_utf8_lossy(d);
    let mut b = Builder::new(limits);
    b.up = Up::Z;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let mut skins = Skins::new(resolver);
    let mut s = Soup::default();
    let mut looks: std::collections::HashMap<&str, u32> = Default::default();
    let moves = SmdMoves::read(&text, MOST);
    let count = moves.as_ref().map_or(0, |m| m.bones.len());
    lines.find(|l| *l == "triangles");
    'all: while let Some(name) = lines.next().filter(|l| *l != "end") {
        let look = match looks.get(name) {
            Some(m) => *m,
            None => {
                let t = skins.named(name, &mut b);
                let m = wearing(name.to_owned(), t, &b);
                let m = b.add_material(m);
                looks.insert(name, m);
                m
            }
        };
        let first = s.at.len() as u32;
        for _ in 0..3 {
            let Some(l) = lines.next() else { break 'all };
            let bone = l.split_ascii_whitespace().next();
            let bone = bone.and_then(|w| w.parse::<f32>().ok()).unwrap_or(0.0);
            let mut n = l.split_ascii_whitespace().skip(1).map(|w| {
                let v = w.parse::<f32>().unwrap_or(0.0);
                if v.is_finite() { v } else { 0.0 }
            });
            let v: [f32; 8] = [(); 8].map(|()| n.next().unwrap_or(0.0));
            s.at.push([v[0], v[1], v[2]]);
            s.normals.push([v[3], v[4], v[5]]);
            s.uv.push([v[6], 1.0 - v[7]]);
            // Newer ones may say more bones and how much each pulls; the first has the rest.
            let more = n.next().unwrap_or(0.0) as usize;
            let mut pull = Vec::new();
            for _ in 0..more.min(16) {
                let (Some(j), Some(w)) = (n.next(), n.next()) else {
                    break;
                };
                pull.push((j as u32, w));
            }
            let rest = 1.0 - pull.iter().map(|p| p.1).sum::<f32>();
            if rest > 1e-3 {
                pull.push((bone as u32, rest));
            }
            pull.retain(|p| (p.0 as usize) < count);
            s.pull.push(pull);
        }
        s.faces.push(([first, first + 1, first + 2], Some(look)));
        if s.faces.len() > limits.max_triangles {
            break;
        }
    }
    let Some(moves) = moves else {
        s.pull.clear();
        s.pour(&mut b)?;
        return b.finish();
    };
    let stand = moves.stand();
    let own = moves.clip(String::new());
    if s.faces.is_empty() {
        return bones::draw(limits, Up::Z, &stand, &[], own.into_iter().collect());
    }
    let mut m = Motion::rig(hang(&stand));
    m.clips.extend(own);
    let mut left = MOST;
    for name in resolver.beside("smd").iter().take(200) {
        let stem = name.rsplit_once('.').map_or(&**name, |n| n.0);
        if resolver.stem().is_some_and(|s| s == stem) {
            continue;
        }
        let Ok(d) = resolver.read(name, limits.max_side_file) else {
            continue;
        };
        let other = SmdMoves::read(&String::from_utf8_lossy(&d), left);
        if let Some(o) = other.filter(|o| o.bones == moves.bones) {
            left -= o.frames.len() * o.bones.len();
            m.clips.extend(o.clip(stem.to_owned()));
        }
    }
    b.motion = Some(m);
    s.pour(&mut b)?;
    b.finish()
}

/// The bones of a `.smd` file and where they are in each frame.
struct SmdMoves {
    /// Names, each with the one it hangs on.
    bones: Vec<(String, Option<usize>)>,
    frames: Vec<Vec<Joint>>,
}

impl SmdMoves {
    /// None as well when it has more than `most` places of joints.
    fn read(text: &str, most: usize) -> Option<SmdMoves> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        lines.find(|l| *l == "nodes")?;
        let mut bones: Vec<(String, Option<usize>)> = Vec::new();
        for l in lines.by_ref().take_while(|l| *l != "end") {
            let mut parts = l.splitn(3, '"');
            let id: usize = parts.next()?.trim().parse().ok()?;
            let name = parts.next()?.to_ascii_lowercase();
            let up: i64 = parts.next()?.trim().parse().ok()?;
            if id != bones.len() || id >= MOST_BONES {
                return None;
            }
            bones.push((name, usize::try_from(up).ok()));
        }
        lines.find(|l| *l == "skeleton")?;
        let mut frames: Vec<Vec<Joint>> = Vec::new();
        for l in lines.take_while(|l| *l != "end") {
            let mut w = l.split_ascii_whitespace();
            let first = w.next()?;
            if first == "time" {
                // A bone that is not named stays as it was.
                let last = frames.last().cloned();
                let none = || vec![Joint::euler([0.0; 3], [0.0; 3]); bones.len()];
                frames.push(last.unwrap_or_else(none));
                if frames.len() * bones.len() > most {
                    return None;
                }
                continue;
            }
            let v: Vec<f32> = w.map_while(|w| w.parse().ok()).collect();
            let to = frames.last_mut()?.get_mut(first.parse::<usize>().ok()?);
            if let (Some(to), &[x, y, z, a, b, c, ..]) = (to, v.as_slice()) {
                *to = Joint::euler([x, y, z], [a, b, c]);
            }
        }
        (!bones.is_empty() && !frames.is_empty()).then_some(SmdMoves { bones, frames })
    }

    /// Where the bones are in the first frame.
    fn stand(&self) -> Vec<(Option<usize>, Joint)> {
        let ups = self.bones.iter().map(|b| b.1);
        let own: Vec<_> = ups.zip(self.frames[0].iter().copied()).collect();
        bones::stand(&own)
    }

    fn clip(&self, name: String) -> Option<Clip> {
        let places = |f: &Vec<Joint>| f.iter().map(Place::from).collect();
        let frames: Vec<Vec<Place>> = self.frames.iter().map(places).collect();
        (frames.len() > 1).then(|| even(name, 30.0, &frames, false))
    }
}
