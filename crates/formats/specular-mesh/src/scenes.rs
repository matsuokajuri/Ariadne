//! Text scene formats, from their public descriptions:
//!
//! - AC3D (`.ac`, "AC3Db"): materials, then nested objects with a location, a rotation
//!   matrix, vertices and surfaces (polygons fanned, lines) naming a material.

use crate::builder::{Affine, Builder};
use crate::strokes::PLAIN;
use crate::{Limits, Material, Mesh, Result, Up, bad};

pub(crate) fn is_ac3d(d: &[u8]) -> bool {
    d.starts_with(b"AC3D")
}

pub(crate) fn is_bvh(d: &[u8]) -> bool {
    let t = String::from_utf8_lossy(&d[..d.len().min(64)]);
    t.trim_start().starts_with("HIERARCHY")
}

fn num(s: &str) -> f32 {
    s.parse().unwrap_or(0.0)
}

/// A 4×4 row-major matrix as the builder's affine (row vectors: p' = p M).
pub(crate) fn affine_rows(m: &[f32; 16]) -> Affine {
    let mut a = Affine::IDENTITY;
    for r in 0..3 {
        for c in 0..3 {
            a.0[c][r] = f64::from(m[r * 4 + c]);
        }
        a.0[r][3] = f64::from(m[12 + r]);
    }
    a
}

// ---------------------------------------------------------------- AC3D

/// A surface: its flags, material and corners (vertex, texture coordinate).
type AcSurface = (u32, u32, Vec<(usize, [f32; 2])>);

struct AcObject {
    loc: [f32; 3],
    rot: [f32; 9],
    verts: Vec<[f32; 3]>,
    /// Beside the points in the `.acc` files of racing games.
    normals: Vec<[f32; 3]>,
    surfs: Vec<AcSurface>,
    kids: usize,
}

pub(crate) fn read_ac3d(d: &[u8], limits: &Limits) -> Result<Mesh> {
    let text = String::from_utf8_lossy(d);
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .peekable();
    let head = lines.next().unwrap_or("");
    if !head.starts_with("AC3D") {
        return bad("not an AC3D file");
    }
    let mut b = Builder::new(limits);
    let mut materials = 0u32;
    // (object, transform of its parent, kids left).
    let mut stack: Vec<(Affine, usize)> = Vec::new();
    let mut objects = 0usize;
    while let Some(l) = lines.next() {
        let toks: Vec<&str> = l.split_whitespace().collect();
        match toks.first().copied() {
            Some("MATERIAL") => {
                let rgb = l.find(" rgb ").map(|i| {
                    let v: Vec<f32> = l[i + 5..].split_whitespace().take(3).map(num).collect();
                    v
                });
                let trans = l.find(" trans ").map_or(0.0, |i| {
                    num(l[i + 7..].split_whitespace().next().unwrap_or("0"))
                });
                let name = l.split('"').nth(1).unwrap_or("").to_owned();
                let c = rgb.unwrap_or_default();
                b.add_material(Material {
                    name,
                    base_color: [
                        c.first().copied().unwrap_or(0.8),
                        c.get(1).copied().unwrap_or(0.8),
                        c.get(2).copied().unwrap_or(0.8),
                        1.0 - trans.clamp(0.0, 1.0),
                    ],
                    texture: None,
                    ..Material::default()
                });
                materials += 1;
            }
            Some("OBJECT") => {
                objects += 1;
                if objects > 100_000 {
                    return bad("too many AC3D objects");
                }
                let mut o = AcObject {
                    loc: [0.0; 3],
                    rot: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                    verts: Vec::new(),
                    normals: Vec::new(),
                    surfs: Vec::new(),
                    kids: 0,
                };
                while let Some(&l) = lines.peek() {
                    let t: Vec<&str> = l.split_whitespace().collect();
                    match t.first().copied() {
                        Some("loc") if t.len() >= 4 => o.loc = [num(t[1]), num(t[2]), num(t[3])],
                        Some("rot") if t.len() >= 10 => {
                            for k in 0..9 {
                                o.rot[k] = num(t[k + 1]);
                            }
                        }
                        Some("numvert") => {
                            lines.next();
                            let n: usize = t.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                            for _ in 0..n.min(limits.max_vertices) {
                                let v: Vec<f32> = lines
                                    .next()
                                    .unwrap_or("")
                                    .split_whitespace()
                                    .map(num)
                                    .collect();
                                o.verts.push([
                                    v.first().copied().unwrap_or(0.0),
                                    v.get(1).copied().unwrap_or(0.0),
                                    v.get(2).copied().unwrap_or(0.0),
                                ]);
                                if let Some(&[x, y, z]) = v.get(3..6) {
                                    o.normals.push([x, y, z]);
                                }
                            }
                            continue;
                        }
                        Some("numsurf") => {
                            lines.next();
                            let n: usize = t.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                            for _ in 0..n.min(limits.max_triangles) {
                                let (mut flags, mut mat, mut refs) = (0u32, 0u32, Vec::new());
                                while let Some(l) = lines.next() {
                                    let s: Vec<&str> = l.split_whitespace().collect();
                                    match s.first().copied() {
                                        Some("SURF") => {
                                            flags = s
                                                .get(1)
                                                .and_then(|v| {
                                                    u32::from_str_radix(
                                                        v.trim_start_matches("0x"),
                                                        16,
                                                    )
                                                    .ok()
                                                })
                                                .unwrap_or(0)
                                        }
                                        Some("mat") => {
                                            mat = s.get(1).and_then(|v| v.parse().ok()).unwrap_or(0)
                                        }
                                        Some("refs") => {
                                            let k: usize =
                                                s.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                                            for _ in 0..k.min(1 << 16) {
                                                let r: Vec<&str> = lines
                                                    .next()
                                                    .unwrap_or("")
                                                    .split_whitespace()
                                                    .collect();
                                                refs.push((
                                                    r.first()
                                                        .and_then(|v| v.parse().ok())
                                                        .unwrap_or(0),
                                                    [
                                                        num(r.get(1).unwrap_or(&"0")),
                                                        num(r.get(2).unwrap_or(&"0")),
                                                    ],
                                                ));
                                            }
                                            break;
                                        }
                                        _ => {}
                                    }
                                }
                                o.surfs.push((flags, mat, refs));
                            }
                            continue;
                        }
                        Some("kids") => {
                            o.kids = t.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                            lines.next();
                            break;
                        }
                        Some("OBJECT") | Some("MATERIAL") => break,
                        _ => {}
                    }
                    lines.next();
                }
                // Its transform: the parent's, then its own rotation and location.
                let parent = stack.last().map_or(Affine::IDENTITY, |s| s.0);
                let mut own = Affine::IDENTITY;
                for r in 0..3 {
                    for c in 0..3 {
                        own.0[r][c] = f64::from(o.rot[r * 3 + c]);
                    }
                    own.0[r][3] = f64::from(o.loc[r]);
                }
                let m = parent.then_after(&own);
                let turned = (o.normals.len() == o.verts.len()).then(|| m.normals());
                // Points of smooth surfaces share a normal.
                let key = *b.keys().1;
                *b.keys().1 += o.verts.len() as u32;
                for (flags, mat, refs) in &o.surfs {
                    let place = |b: &mut Builder, i: usize| {
                        let p = o.verts.get(i)?;
                        Some(b.near.place(m.exact(p.map(f64::from))))
                    };
                    if matches!(flags & 15, 1 | 2) {
                        // An open line (2) or a closed one.
                        let mut run: Vec<[f32; 3]> =
                            refs.iter().filter_map(|r| place(&mut b, r.0)).collect();
                        if flags & 15 == 1 {
                            run.extend(run.first().copied());
                        }
                        let own = b.materials.get(*mat as usize);
                        let base = own.map_or(PLAIN, |m| m.base_color);
                        b.strokes.line(run, Vec::new(), base);
                        continue;
                    }
                    // A polygon, or in the .acc of racing games a strip of triangles.
                    let strip = flags & 15 == 4;
                    if flags & 15 != 0 && !strip || refs.len() < 3 {
                        continue;
                    }
                    b.material((*mat < materials).then_some(*mat));
                    let mut idx = Vec::with_capacity(refs.len());
                    for (i, uv) in refs {
                        let Some(p) = place(&mut b, *i) else {
                            continue;
                        };
                        let n = turned.map(|t| crate::builder::apply3(&t, o.normals[*i]));
                        idx.push(b.vertex(p, n, None, Some([uv[0], 1.0 - uv[1]]))?);
                        if let Some(k) = b.keys().0.last_mut().filter(|_| flags & 0x10 != 0) {
                            *k = key + *i as u32;
                        }
                    }
                    for k in 1..idx.len().saturating_sub(1) {
                        let [x, y, z] = if !strip {
                            [0, k, k + 1]
                        } else if k % 2 == 1 {
                            [k - 1, k, k + 1]
                        } else {
                            [k, k - 1, k + 1]
                        };
                        // Strips are joined by triangles without an area.
                        let own = [x, y, z].map(|i| refs.get(i).map(|r| r.0));
                        if own[0] != own[1] && own[1] != own[2] && own[0] != own[2] {
                            b.triangle(idx[x], idx[y], idx[z])?;
                        }
                    }
                }
                // Pop finished parents, then push this one if it has kids.
                if let Some(top) = stack.last_mut() {
                    top.1 = top.1.saturating_sub(1);
                }
                while stack.last().is_some_and(|s| s.1 == 0) {
                    stack.pop();
                }
                if o.kids > 0 {
                    stack.push((m, o.kids));
                }
            }
            _ => {}
        }
    }
    b.up = Up::Y;
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_ac3d() {
        let ac = b"AC3Db\nMATERIAL \"red\" rgb 1 0 0  amb 0.2 0.2 0.2  emis 0 0 0  spec 0.5 0.5 0.5  shi 10  trans 0\nOBJECT world\nkids 1\nOBJECT poly\nname \"q\"\nloc 0 0 1\nnumvert 4\n0 0 0\n1 0 0\n1 1 0\n0 1 0\nnumsurf 1\nSURF 0x10\nmat 0\nrefs 4\n0 0 0\n1 1 0\n2 1 1\n3 0 1\nkids 0\n";
        let m = read_ac3d(ac, &Limits::default()).unwrap();
        assert_eq!(m.indices.len(), 6);
        assert!(m.positions.iter().all(|p| (p[2] - 1.0).abs() < 1e-6));
        assert_eq!(m.materials[0].base_color[0], 1.0);
        // Two faces bent at a right angle, smooth or not, and with normals beside the points.
        let bent = |points: &str, flags: &str| {
            let surf = |refs: &str| format!("SURF {flags}\nmat 0\nrefs 4\n{refs}\n");
            let text = format!(
                "AC3Db\nMATERIAL \"m\" rgb 1 1 1\nOBJECT poly\nnumvert 6\n{points}\nnumsurf 2\n{}{}kids 0\n",
                surf("0 0 0\n1 0 0\n2 0 0\n3 0 0"),
                surf("3 0 0\n2 0 0\n4 0 0\n5 0 0"),
            );
            read_ac3d(text.as_bytes(), &Limits::default()).unwrap()
        };
        let points = ["0 0 0", "1 0 0", "1 1 0", "0 1 0", "1 1.9 0.3", "0 1.9 0.3"];
        let soft = bent(&points.join("\n"), "0x10");
        assert!(soft.normals.iter().any(|n| n[1] < -0.1 && n[1] > -0.25));
        let hard = bent(&points.join("\n"), "0x0");
        assert!(hard.normals.iter().all(|n| n[1] > -0.01 || n[1] < -0.3));
        let given = bent(&points.map(|p| format!("{p} 0 1 0")).join("\n"), "0x10");
        assert!(given.file_normals && given.normals.iter().all(|n| n[1] > 0.99));
        // A strip: every second triangle is turned round, those without an area are left out.
        let strip = b"AC3Db\nOBJECT poly\nnumvert 5\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 2 0\nnumsurf 1\nSURF 0x24\nmat 0\nrefs 6\n0 0 0\n1 0 0\n2 0 0\n3 0 0\n4 0 0\n4 0 0\nkids 0\n";
        let strip = read_ac3d(strip, &Limits::default()).unwrap();
        assert_eq!(strip.indices.len(), 9);
        assert!(strip.normals.iter().all(|n| n[2] > 0.99));
    }
}
