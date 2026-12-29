//! More models of games: Doom 3's (`.md5mesh`), Inter-Quake (`.iqm`), Unreal's (`.psk`,
//! `.pskx`), Blitz3D's (`.b3d`) and Warcraft III's (`.mdx`). Shown at rest.

use crate::builder::Builder;
use crate::soup::{Bin, Joint, Skins, Soup, wearing};
use crate::{Alpha, ImageData, Limits, Material, Mesh, Resolver, Result, Up, bad};

pub(crate) fn is_md5(d: &[u8]) -> bool {
    d.trim_ascii_start().starts_with(b"MD5Version")
}

pub(crate) fn is_iqm(d: &[u8]) -> bool {
    d.starts_with(b"INTERQUAKEMODEL\0") && Bin(d).u32(16) == 2
}

pub(crate) fn is_psk(d: &[u8]) -> bool {
    d.starts_with(b"ACTRHEAD")
}

pub(crate) fn is_b3d(d: &[u8]) -> bool {
    d.starts_with(b"BB3D")
}

pub(crate) fn is_mdx(d: &[u8]) -> bool {
    d.starts_with(b"MDLX")
}

fn done(mut b: Builder, up: Up, moves: bool) -> Result<Mesh> {
    b.up = up;
    if moves {
        b.note(crate::STILL);
    }
    b.finish()
}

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
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let mut joints: Vec<Joint> = Vec::new();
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
                    // The turn's fourth part is left out of the file.
                    let w = -(1.0 - a * a - b * b - c * c).max(0.0).sqrt();
                    joints.push(Joint::quat([x, y, z], [a, b, c, w]));
                }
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
                    for (j, much, at) in weights.iter().skip(from).take(count) {
                        let Some(j) = joints.get(*j) else { continue };
                        let q = j.place(*at);
                        p = [0, 1, 2].map(|k| p[k] + q[k] * much);
                    }
                    s.at.push(p);
                }
                // The shader is a name in the game's scripts; the picture is often called the
                // same, or that and `_d`.
                let plain = skins.named(&shader, &mut b);
                let there = |t: &Option<u32>, b: &Builder| {
                    t.is_some_and(|t| matches!(b.images[t as usize], ImageData::Bytes { .. }))
                };
                let t = match there(&plain, &b) {
                    true => plain,
                    false => {
                        let d = skins.named(&format!("{shader}_d"), &mut b);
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
    done(b, Up::Z, false)
}

pub(crate) fn read_iqm(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let r = Bin(d);
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let n = r.len(48);
    let mut s = Soup::default();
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
            _ => {}
        }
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

pub(crate) fn read_psk(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let r = Bin(d);
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let mut points: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut wedges = Vec::new();
    let mut colors = Vec::new();
    let mut faces = Vec::new();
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
    s.pour(&mut b)?;
    done(b, Up::Z, false)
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
    let mut todo: Vec<(usize, usize, Joint, [f32; 3])> = Vec::new();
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
            b"NODE" => todo.push((from, to, origin, [1.0; 3])),
            _ => {}
        }
    }
    let looks = b.materials.len();
    let look = |i: i32| u32::try_from(i).ok().filter(|i| (*i as usize) < looks);
    let mut seen = 0;
    let mut moves = false;
    while let Some((from, to, up, big)) = todo.pop() {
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
        let inside = chunks(r, at + 40, to);
        for (tag, from, to) in inside {
            match tag {
                b"NODE" => todo.push((from, to, here, big)),
                b"KEYS" => moves = true,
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
                    s.pour(&mut b)?;
                }
                _ => {}
            }
        }
    }
    done(b, Up::Y, moves)
}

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
                b"GNDX" | b"SKIN" => drop(table(1)?),
                b"MTGC" => drop(table(4)?),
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
                    drop(table(4)?);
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
        s.pour(&mut b)?;
    }
    let title = part(b"MODL").map(|c| r.text(c.0, 80));
    let moves = part(b"SEQS").is_some_and(|c| c.1 > c.0);
    let mut m = done(b, Up::Z, moves)?;
    m.title = title.filter(|t| !t.is_empty());
    Ok(m)
}

#[cfg(test)]
mod tests;
