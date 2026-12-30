//! trueSpace objects (`.cob`, `.scn`) of Caligari, binary and text: polygon meshes with texture
//! coordinates, holes, and the materials of each. Every object says where it is in the world.

use std::collections::HashMap;

use super::{dyed, num};
use crate::builder::{Affine, Builder};
use crate::poly::{Attr, Poly, emit, keys_by_angle};
use crate::soup::{Bin, Skins};
use crate::text::{lines, string};
use crate::{Error, Limits, Mesh, Resolver, Result, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    d.starts_with(b"Caligari V")
}

/// A corner: its point and its texture coordinate.
type Corner = (u32, u32);

struct Face {
    corners: Vec<Corner>,
    part: i32,
}

struct Own {
    id: i32,
    at: Affine,
    points: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    faces: Vec<Face>,
}

struct Look {
    /// The object it is of.
    of: i32,
    part: i32,
    /// Up to which angle faces are smooth; none.
    smooth: f32,
    colour: [f32; 3],
    solid: f32,
    texture: String,
}

/// Faces, where one with the mark 8 is a hole in the one before.
fn add(faces: &mut Vec<Face>, points: &[[f32; 3]], mark: i32, corners: Vec<Corner>, part: i32) {
    if mark & 8 == 0 {
        faces.push(Face { corners, part });
    } else if let Some(f) = faces.last_mut() {
        bridge(&mut f.corners, corners, points);
    }
}

/// Joins a hole to what is round it, by the shortest way from its first corner.
fn bridge(outer: &mut Vec<Corner>, mut hole: Vec<Corner>, points: &[[f32; 3]]) {
    let at = |c: &Corner| points.get(c.0 as usize).copied().unwrap_or_default();
    let normal = |l: &[Corner]| {
        let mut n = [0.0f32; 3];
        for i in 0..l.len() {
            let (a, b) = (at(&l[i]), at(&l[(i + 1) % l.len()]));
            for (k, n) in n.iter_mut().enumerate() {
                let (u, v) = ((k + 1) % 3, (k + 2) % 3);
                *n += (a[u] - b[u]) * (a[v] + b[v]);
            }
        }
        n
    };
    let (n, m) = (normal(outer), normal(&hole));
    if (0..3).map(|k| n[k] * m[k]).sum::<f32>() > 0.0 {
        hole.reverse();
    }
    let Some(first) = hole.first().copied() else {
        return;
    };
    let far = |c: &Corner| {
        let (a, b) = (at(c), at(&first));
        (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>()
    };
    let near = (0..outer.len()).min_by(|a, b| far(&outer[*a]).total_cmp(&far(&outer[*b])));
    if let Some(i) = near {
        hole.push(first);
        hole.push(outer[i]);
        outer.splice(i + 1..i + 1, hole);
    }
}

pub(crate) fn read(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    if !is(d) || d.len() < 32 {
        return bad("not a trueSpace file");
    }
    let (mut own, mut looks) = (Vec::new(), Vec::new());
    match (d[15], d[16]) {
        (b'A', _) => plain(&d[32..], &mut own, &mut looks),
        (b'B', b'L') => binary(&d[32..], &mut own, &mut looks)?,
        _ => return Err(Error::Unsupported("a trueSpace file of a Macintosh".into())),
    }
    let mut b = Builder::new(limits);
    let mut skins = Skins::new(resolver);
    let mut made: HashMap<(i32, i32), (u32, f32)> = HashMap::new();
    for l in &looks {
        let own = (l.colour, l.solid);
        let m = dyed(&mut b, &mut skins, "", own, &l.texture);
        made.entry((l.of, l.part)).or_insert((m, l.smooth));
    }
    for o in &own {
        let counts: Vec<u32> = o.faces.iter().map(|f| f.corners.len() as u32).collect();
        let corners = || o.faces.iter().flat_map(|f| &f.corners);
        let indices: Vec<u32> = corners().map(|c| c.0).collect();
        let look = |f: &Face| made.get(&(o.id, f.part)).copied();
        let materials: Vec<Option<u32>> = o.faces.iter().map(|f| look(f).map(|l| l.0)).collect();
        let uvs: Vec<[f32; 2]> = corners()
            .map(|c| o.uvs.get(c.1 as usize).copied().unwrap_or_default())
            .collect();
        let mut p = Poly::new(&o.points, &counts, &indices);
        let keys = keys_by_angle(&p, |f| (look(&o.faces[f]).map_or(0.0, |l| l.1), 0));
        p.smooth_keys = Some(&keys);
        p.face_materials = Some(&materials);
        if o.uvs.len() > 1 {
            p.uvs = Attr::Corner(&uvs);
        }
        emit(&mut b, &p, &o.at)?;
    }
    b.finish()
}

/// How smooth `faceted`, `smooth`, and `auto` with its angle are.
fn smooth(how: u8, angle: f64) -> f32 {
    match how {
        b's' => std::f32::consts::PI,
        b'a' => (angle as f32).to_radians(),
        _ => 0.0,
    }
}

fn binary(d: &[u8], own: &mut Vec<Own>, looks: &mut Vec<Look>) -> Result<()> {
    let mut at = 0;
    while at + 20 <= d.len() {
        let h = Bin(&d[at..]);
        let kind = &d[at..at + 4];
        let version = h.i16(6);
        let (id, of, size) = (h.i32(8), h.i32(12), h.i32(16));
        at += 20;
        let size = usize::try_from(size).unwrap_or(d.len()).min(d.len() - at);
        let body = Bin(&d[at..at + size]);
        at += size;
        match kind {
            b"PolH" => own.push(object(body, id)?),
            b"Mat1" => {
                let mut look = Look {
                    of,
                    part: i32::from(body.i16(0)),
                    smooth: smooth(body.u8(3), f64::from(body.u8(4))),
                    colour: body.v3(5),
                    solid: body.f32(17),
                    texture: String::new(),
                };
                // After four more numbers what it is covered with: `e:` surroundings,
                // `t:` a texture, `b:` bumps.
                let mut p = if version >= 5 { 37 } else { 33 };
                if body.bytes(p, 2) == b"e:" {
                    p += 5 + body.len16(p + 3);
                }
                if body.bytes(p, 2) == b"t:" {
                    look.texture = string(body.raw(p + 5, body.len16(p + 3)));
                }
                looks.push(look);
            }
            b"END " => break,
            _ => {}
        }
    }
    Ok(())
}

impl Bin<'_> {
    fn len16(self, at: usize) -> usize {
        self.u16(at) as usize
    }
}

fn object(d: Bin<'_>, id: i32) -> Result<Own> {
    // How many are named the same, the name, and the axes of its own.
    let mut p = 4 + d.len16(2) + 48;
    let mut m = Affine::IDENTITY;
    for (i, v) in m.0.iter_mut().flatten().enumerate() {
        *v = f64::from(d.f32(p + 4 * i));
    }
    p += 48;
    let n = d.len(p);
    let points = d.table(p + 4, n, 12)?.map(|i| d.v3(i)).collect::<Vec<_>>();
    p += 4 + 12 * n;
    let n = d.len(p);
    let uvs = (d.table(p + 4, n, 8)?).map(|i| [d.f32(i), 1.0 - d.f32(i + 4)]);
    let uvs = uvs.collect();
    p += 4 + 8 * n;
    let n = d.len(p);
    p += 4;
    let mut faces = Vec::new();
    for _ in 0..n {
        if p >= d.0.len() {
            break;
        }
        let mark = i32::from(d.u8(p));
        let count = d.len16(p + 1);
        p += 3;
        let mut part = 0;
        if mark & 8 == 0 {
            part = i32::from(d.i16(p));
            p += 2;
        }
        let corners = d.table(p, count, 8)?.map(|i| (d.u32(i), d.u32(i + 4)));
        add(&mut faces, &points, mark, corners.collect(), part);
        p += 8 * count;
    }
    Ok(Own {
        id,
        at: sound(m),
        points,
        uvs,
        faces,
    })
}

/// A transform of nothing leaves things where they are.
fn sound(m: Affine) -> Affine {
    if m.inverse().is_some() {
        m
    } else {
        Affine::IDENTITY
    }
}

fn plain(d: &[u8], own: &mut Vec<Own>, looks: &mut Vec<Look>) {
    let mut rows = lines(d).map(|l| string(l).trim().to_owned()).peekable();
    // The chunk being read, by its name.
    let mut kind = String::new();
    while let Some(l) = rows.next() {
        let mut words = l.split_ascii_whitespace();
        let first = words.next().unwrap_or("");
        let second = words.next().unwrap_or("");
        let list = |l: &str| -> Vec<f64> {
            let own = l.split([' ', ',', '\t']).filter(|w| !w.is_empty());
            own.map(num).collect()
        };
        let after = |key: &str| {
            let mut own = l.split_ascii_whitespace().skip_while(|w| *w != key);
            own.nth(1).map_or(0.0, num)
        };
        if first.len() == 4 && second.starts_with('V') && l.contains(" Id ") {
            first.clone_into(&mut kind);
            let (id, of) = (after("Id") as i32, after("Parent") as i32);
            match first {
                "PolH" => own.push(Own {
                    id,
                    at: Affine::IDENTITY,
                    points: Vec::new(),
                    uvs: Vec::new(),
                    faces: Vec::new(),
                }),
                "Mat1" => looks.push(Look {
                    of,
                    part: 0,
                    smooth: 0.0,
                    colour: [0.6; 3],
                    solid: 1.0,
                    texture: String::new(),
                }),
                "END" => break,
                _ => {}
            }
            continue;
        }
        if let ("PolH", Some(o)) = (&*kind, own.last_mut()) {
            match (first, second) {
                ("Transform", _) => {
                    let mut m = Affine::IDENTITY;
                    for r in 0..4 {
                        let Some(l) = rows.next() else { break };
                        for (c, v) in list(&l).into_iter().take(4).enumerate() {
                            if r < 3 {
                                m.0[r][c] = v;
                            }
                        }
                    }
                    o.at = sound(m);
                }
                ("World", "Vertices") => {
                    for _ in 0..after("Vertices") as usize {
                        let Some(l) = rows.next() else { break };
                        let v = list(&l);
                        let at = |i: usize| v.get(i).map_or(0.0, |v| *v as f32);
                        o.points.push([at(0), at(1), at(2)]);
                    }
                }
                ("Texture", "Vertices") => {
                    for _ in 0..after("Vertices") as usize {
                        let Some(l) = rows.next() else { break };
                        let v = list(&l);
                        let at = |i: usize| v.get(i).map_or(0.0, |v| *v as f32);
                        o.uvs.push([at(0), 1.0 - at(1)]);
                    }
                }
                ("Face" | "Hole", "verts") => {
                    let mark = if first == "Hole" { 8 } else { 0 };
                    let n = after("verts") as usize;
                    let part = after("mat") as i32;
                    let mut corners: Vec<Corner> = Vec::new();
                    // The corners may go on over several lines.
                    while corners.len() < n && rows.peek().is_some_and(|l| l.starts_with('<')) {
                        let l = rows.next().unwrap_or_default();
                        for c in l.split('<').skip(1) {
                            let c = c.split('>').next().unwrap_or("");
                            let (a, b) = c.split_once(',').unwrap_or((c, "0"));
                            corners.push((num(a.trim()) as u32, num(b.trim()) as u32));
                        }
                    }
                    add(&mut o.faces, &o.points, mark, corners, part);
                }
                _ => {}
            }
        } else if let ("Mat1", Some(m)) = (&*kind, looks.last_mut()) {
            match first {
                "mat#" => m.part = num(second) as i32,
                "shader:" => {
                    let facet = l.split("facet:").nth(1).unwrap_or("").trim();
                    let angle = facet.trim_start_matches(|c: char| !c.is_ascii_digit());
                    m.smooth = smooth(facet.bytes().next().unwrap_or(0), num(angle));
                }
                "rgb" => {
                    let v = list(&l[3..]);
                    m.colour = [0, 1, 2].map(|i| v.get(i).map_or(0.0, |v| *v as f32));
                }
                "alpha" => m.solid = num(second) as f32,
                "texture:" => l[8..].trim().clone_into(&mut m.texture),
                _ => {}
            }
        }
    }
}
