//! Valve's models: Half-Life's compiled ones (`.mdl`, "IDST" version 10, pictures inside or
//! in `<model>t.mdl`), those of the Source engine (versions 44 to 49, with their `.vvd` and
//! `.vtx` files beside them), and the text files both are made from (`.smd`). Shown at rest.

use crate::builder::Builder;
use crate::soup::{Bin, Joint, Skins, Soup, tga, wearing};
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
    if Bin(d).len(if old { 164 } else { 188 }) > 0 {
        b.note(crate::STILL);
    }
    let mut m = b.finish()?;
    m.title = Some(title).filter(|t| !t.is_empty());
    Ok(m)
}

fn half_life(d: &[u8], resolver: &dyn Resolver, b: &mut Builder) -> Result<()> {
    let r = Bin(d);
    let mut bones: Vec<Joint> = Vec::new();
    for at in r.table(r.len(144), r.len(140).min(MOST_BONES), 112)? {
        let own = Joint::euler(r.v3(at + 64), r.v3(at + 76));
        let up = usize::try_from(r.i32(at + 32)).ok();
        bones.push(match up.and_then(|p| bones.get(p)) {
            Some(p) => p.over(&own),
            None => own,
        });
    }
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
            let mut n = l.split_ascii_whitespace().skip(1).map(|w| {
                let v = w.parse::<f32>().unwrap_or(0.0);
                if v.is_finite() { v } else { 0.0 }
            });
            let v: [f32; 8] = [(); 8].map(|()| n.next().unwrap_or(0.0));
            s.at.push([v[0], v[1], v[2]]);
            s.normals.push([v[3], v[4], v[5]]);
            s.uv.push([v[6], 1.0 - v[7]]);
        }
        s.faces.push(([first, first + 1, first + 2], Some(look)));
        if s.faces.len() > limits.max_triangles {
            break;
        }
    }
    if s.faces.is_empty() {
        return Err(Error::Unsupported(
            "a skeleton's motion without triangles".into(),
        ));
    }
    s.pour(&mut b)?;
    b.finish()
}
