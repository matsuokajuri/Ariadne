//! COLLADA (`.dae`, and `.zae` packages): the visual scene's node tree with its transforms
//! (`matrix`, `translate`, `rotate`, `scale`, `skew`, `lookat`; `instance_node` too),
//! geometries instanced in it (`triangles`, `polylist`, `polygons`, `trifans`, `tristrips`,
//! `lines`, `linestrips`; convex meshes, those given only by their points too; splines;
//! positions, normals, texture coordinates and colours with their offsets and sets), materials bound per
//! primitive (an effect's diffuse colour or texture, through samplers and surfaces to an
//! image), the asset's up axis, unit, title and authoring tool.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use crate::builder::{Affine, Builder};
use crate::curve::{Basis, Wrap, cubic, steps};
use crate::curved::geom::{P, add, cross, dot, mul as times, sub, unit};
use crate::poly::{Attr, Poly};
use crate::strokes::PLAIN;
use crate::xml::{Node, parse};
use crate::{Alpha, Error, ImageData, Limits, Material, Mesh, Resolver, Result, Unit, Up, bad};

mod moves;

const MAX_NODES: usize = 20_000_000;

type M4 = [[f64; 4]; 4];

struct Doc<'a> {
    ids: HashMap<&'a str, &'a Node>,
    resolver: &'a dyn Resolver,
    materials: HashMap<String, Option<u32>>,
    images: HashMap<String, Option<u32>>,
    /// Float arrays already parsed, by source id.
    floats: HashMap<String, std::rc::Rc<(Vec<f32>, usize)>>,
    /// Nodes visited so far ([`MAX_NODE_VISITS`]).
    visits: usize,
    /// Set when something may move.
    rig: Option<moves::Rig<'a>>,
}

/// Node visits per file, at most: `instance_node` may name a node instancing the next one
/// twice (or itself), which would otherwise visit exponentially many nodes.
const MAX_NODE_VISITS: usize = 1 << 20;

fn index<'a>(n: &'a Node, ids: &mut HashMap<&'a str, &'a Node>) {
    if let Some(id) = n.attr("id") {
        ids.entry(id).or_insert(n);
    }
    for c in &n.children {
        index(c, ids);
    }
}

fn nums<T: std::str::FromStr>(s: &str) -> Vec<T> {
    s.split_ascii_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect()
}

fn floats(s: &str) -> Vec<f32> {
    s.split_ascii_whitespace()
        .map(|t| {
            t.parse::<f32>().unwrap_or_else(|_| {
                // Exporters that wrote numbers in their locale ("21,92").
                if t.contains(',') && !t.contains('.') {
                    t.replace(',', ".").parse().unwrap_or(f32::NAN)
                } else {
                    f32::NAN
                }
            })
        })
        .collect()
}

/// A URI's path, percent-decoded, without a leading `./`.
fn uri_path(u: &str) -> String {
    let mut out = Vec::new();
    let b = u.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&u[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    let s = String::from_utf8_lossy(&out).into_owned();
    s.strip_prefix("./").map(str::to_owned).unwrap_or(s)
}

impl<'a> Doc<'a> {
    fn by_url(&self, url: &str) -> Option<&'a Node> {
        self.ids.get(url.strip_prefix('#')?).copied()
    }

    /// A source's floats and stride.
    fn source(&mut self, url: &str) -> Option<std::rc::Rc<(Vec<f32>, usize)>> {
        let id = url.strip_prefix('#')?;
        if let Some(f) = self.floats.get(id) {
            return Some(f.clone());
        }
        let n = *self.ids.get(id)?;
        let arr = n.child("float_array")?;
        let data = floats(arr.text_trim());
        let stride = n
            .child("technique_common")
            .and_then(|t| t.child("accessor"))
            .and_then(|a| a.attr("stride"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(1usize)
            .max(1);
        let r = std::rc::Rc::new((data, stride));
        self.floats.insert(id.to_owned(), r.clone());
        Some(r)
    }

    fn image(&mut self, id: &str, b: &mut Builder) -> Option<u32> {
        if let Some(i) = self.images.get(id) {
            return *i;
        }
        let img = self.ids.get(id).copied()?;
        let init = img.child("init_from")?;
        let path = match init.child("ref") {
            Some(r) => r.text_trim().to_owned(),
            None => init.text_trim().to_owned(),
        };
        let path = uri_path(&path);
        let data = match self.resolver.read(&path, b.limits.max_side_file) {
            Ok(bytes) => ImageData::Bytes { bytes, mime: None },
            Err(reason) => ImageData::Missing {
                name: path.clone(),
                reason,
            },
        };
        let i = b.add_image(data);
        self.images.insert(id.to_owned(), i);
        i
    }

    /// The builder material of a `<material>` (by url).
    fn material(&mut self, url: &str, b: &mut Builder) -> Option<u32> {
        if let Some(m) = self.materials.get(url) {
            return *m;
        }
        let mat = self.by_url(url)?;
        let mut out = Material {
            name: mat.attr("name").or(mat.attr("id")).unwrap_or("").to_owned(),
            ..Material::default()
        };
        if let Some(effect) = mat
            .child("instance_effect")
            .and_then(|i| i.attr("url"))
            .and_then(|u| self.by_url(u))
            && let Some(profile) = effect.child("profile_COMMON")
            && let Some(tech) = profile.child("technique")
        {
            let shading = ["phong", "lambert", "blinn", "constant"]
                .iter()
                .find_map(|s| tech.child(s));
            let diffuse = shading.and_then(|s| s.child("diffuse").or(s.child("emission")));
            if let Some(d) = diffuse {
                if let Some(c) = d.child("color") {
                    let v = floats(c.text_trim());
                    if v.len() >= 3 && v.iter().all(|x| x.is_finite()) {
                        // Its fourth number says nothing; `transparent` does.
                        out.base_color = [v[0], v[1], v[2], 1.0];
                    }
                } else if let Some(t) = d.child("texture").and_then(|t| t.attr("texture")) {
                    // texture → sampler2D newparam → its source surface → init_from image
                    // (1.4), or straight to an image (1.5 and lax exporters).
                    let param = |sid: &str| {
                        profile
                            .all("newparam")
                            .chain(tech.all("newparam"))
                            .find(|p| p.attr("sid") == Some(sid))
                    };
                    let image = match param(t).and_then(|p| p.child("sampler2D")) {
                        Some(s) => match s.child("source") {
                            Some(src) => param(src.text_trim())
                                .and_then(|p| p.child("surface"))
                                .and_then(|s| s.child("init_from"))
                                .map(|i| i.text_trim().to_owned()),
                            None => s
                                .child("instance_image")
                                .and_then(|i| i.attr("url"))
                                .map(|u| u.trim_start_matches('#').to_owned()),
                        },
                        None => Some(t.to_owned()),
                    };
                    if let Some(img) = image {
                        out.texture = self.image(&img, b);
                    }
                }
            }
            if let Some(s) = shading {
                see_through(s, &mut out);
            }
        }
        let i = b.add_material(out);
        self.materials.insert(url.to_owned(), Some(i));
        Some(i)
    }
}

/// `transparent` and `transparency`: how much of what lies behind an effect shows.
fn see_through(shading: &Node, out: &mut Material) {
    let how = shading.child("transparency").and_then(|t| t.child("float"));
    let how = how.and_then(|f| floats(f.text_trim()).first().copied());
    let Some(t) = shading.child("transparent") else {
        // Without a colour that says for what, exporters mean opacity.
        out.base_color[3] = how.unwrap_or(1.0).clamp(0.0, 1.0);
        return;
    };
    if t.child("texture").is_some() {
        if out.texture.is_some() {
            out.alpha = Alpha::Blend { front: false };
        }
        return;
    }
    let how = how.unwrap_or(1.0);
    let c = t.child("color").map(|c| floats(c.text_trim()));
    let c = c.filter(|c| c.len() >= 3);
    let at = |i: usize| c.as_ref().and_then(|c| c.get(i)).copied().unwrap_or(1.0);
    let light = at(0) * 0.2126 + at(1) * 0.7152 + at(2) * 0.0722;
    let alpha = match t.attr("opaque").unwrap_or("A_ONE") {
        "RGB_ZERO" => 1.0 - light * how,
        "RGB_ONE" => light * how,
        "A_ZERO" => 1.0 - at(3) * how,
        _ => at(3) * how,
    };
    if alpha.is_finite() {
        out.base_color[3] = alpha.clamp(0.0, 1.0);
    }
}

/// A node's local transform from its transform children, in document order.
fn node_transform(n: &Node) -> M4 {
    let mut m = IDENT;
    for c in &n.children {
        let v: Vec<f64> = floats(c.text_trim()).into_iter().map(f64::from).collect();
        if let Some(t) = step(&c.name, &v) {
            m = mul(&m, &t);
        }
    }
    m
}

/// One step of a node's transform.
fn step(name: &str, v: &[f64]) -> Option<M4> {
    let mut t = IDENT;
    match name {
        "matrix" if v.len() >= 16 => {
            for r in 0..4 {
                for k in 0..4 {
                    t[r][k] = v[r * 4 + k];
                }
            }
        }
        "translate" if v.len() >= 3 => {
            t[0][3] = v[0];
            t[1][3] = v[1];
            t[2][3] = v[2];
        }
        "scale" if v.len() >= 3 => {
            t[0][0] = v[0];
            t[1][1] = v[1];
            t[2][2] = v[2];
        }
        "rotate" if v.len() >= 4 => t = axis_angle([v[0], v[1], v[2]], v[3]),
        "skew" if v.len() >= 7 => t = skew(v[0], [v[1], v[2], v[3]], [v[4], v[5], v[6]]),
        "lookat" if v.len() >= 9 => {
            let at = |i: usize| [v[i], v[i + 1], v[i + 2]];
            t = look_at(at(0), at(3), at(6));
        }
        _ => return None,
    }
    Some(t)
}

const IDENT: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn mul(a: &[[f64; 4]; 4], b: &[[f64; 4]; 4]) -> [[f64; 4]; 4] {
    let mut m = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            m[r][c] = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    m
}

/// Points moved along `by`, the further the more they are along `of`, so that this leans
/// by `deg` degrees.
fn skew(deg: f64, of: P, by: P) -> [[f64; 4]; 4] {
    let mut m = IDENT;
    let Some(by) = unit(by) else {
        return m;
    };
    let Some(of) = unit(sub(of, times(by, dot(of, by)))) else {
        return m;
    };
    let t = deg.to_radians().tan();
    if t.is_finite() {
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] += t * by[r] * of[c];
            }
        }
    }
    m
}

/// Placed at `eye` with its -z towards `to`.
fn look_at(eye: P, to: P, up: P) -> [[f64; 4]; 4] {
    let axes = unit(sub(eye, to)).and_then(|z| {
        let x = unit(cross(up, z))?;
        Some([x, cross(z, x), z])
    });
    let [x, y, z] = axes.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    let row = |i: usize| [x[i], y[i], z[i], eye[i]];
    [row(0), row(1), row(2), IDENT[3]]
}

/// A rotation of `deg` degrees about `axis`.
pub(crate) fn axis_angle(axis: [f64; 3], deg: f64) -> [[f64; 4]; 4] {
    let l = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if l.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || !deg.is_finite() {
        return IDENT;
    }
    let [x, y, z] = axis.map(|v| v / l);
    let (s, c) = deg.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// The inputs of a primitive: (semantic, source url, offset, set).
fn inputs(p: &Node) -> Vec<(String, String, usize, u32)> {
    p.all("input")
        .filter_map(|i| {
            Some((
                i.attr("semantic")?.to_owned(),
                i.attr("source")?.to_owned(),
                i.attr("offset").and_then(|o| o.parse().ok()).unwrap_or(0),
                i.attr("set").and_then(|o| o.parse().ok()).unwrap_or(0),
            ))
        })
        .collect()
}

impl<'a> Doc<'a> {
    /// Adds a `<geometry>`'s mesh primitives under `xf`, materials bound by `bind`
    /// (symbol → material url).
    fn geometry(
        &mut self,
        g: &Node,
        xf: &Affine,
        bind: &HashMap<String, String>,
        held: Option<&moves::Held>,
        b: &mut Builder,
    ) -> Result<()> {
        if let Some(s) = g.child("spline") {
            let from = b.strokes.count();
            self.spline(s, xf, b);
            if let Some(h) = held {
                b.strokes.tie(from, h.joint, 0, Vec::new());
            }
        }
        let Some(mesh) = g.child("mesh").or(g.child("convex_mesh")) else {
            return Ok(());
        };
        let of = mesh.attr("convex_hull_of").and_then(|u| self.by_url(u));
        let around = mesh;
        let mesh = of.and_then(|g| g.child("mesh")).unwrap_or(mesh);
        // <vertices>: the POSITION source (and maybe NORMAL, TEXCOORD).
        let verts = mesh.child("vertices");
        let vid = verts.and_then(|v| v.attr("id")).unwrap_or("").to_owned();
        let vin = verts.map(inputs).unwrap_or_default();
        let pos_url = vin.iter().find(|i| i.0 == "POSITION").map(|i| i.1.clone());
        let Some(pos) = pos_url.and_then(|u| self.source(&u)) else {
            return Ok(());
        };
        let positions: Vec<[f32; 3]> = pos
            .0
            .chunks(pos.1)
            .filter(|c| c.len() >= 3)
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        // Known only by the points it is around.
        let kinds = ["triangles", "polylist", "polygons", "trifans", "tristrips"];
        if around.name == "convex_mesh"
            && !around.children.iter().any(|c| kinds.contains(&&*c.name))
        {
            let points: Vec<P> = positions.iter().map(|p| p.map(f64::from)).collect();
            let sides = crate::hull::hull(&points);
            let counts = vec![3; sides.len()];
            let p = Poly::new(&positions, &counts, sides.as_flattened());
            return self.put(b, &p, xf, &positions, held);
        }
        for prim in &mesh.children {
            let kind = prim.name.as_str();
            if !matches!(
                kind,
                "triangles"
                    | "polylist"
                    | "polygons"
                    | "trifans"
                    | "tristrips"
                    | "lines"
                    | "linestrips"
            ) {
                continue;
            }
            let line = matches!(kind, "lines" | "linestrips");
            let ins = inputs(prim);
            let stride = ins.iter().map(|i| i.2 + 1).max().unwrap_or(1);
            let vertex_off = ins
                .iter()
                .find(|i| i.0 == "VERTEX" && i.1.trim_start_matches('#') == vid)
                .or_else(|| ins.iter().find(|i| i.0 == "VERTEX"))
                .map(|i| i.2);
            let Some(vertex_off) = vertex_off else {
                continue;
            };
            // Faces as corner lists of index tuples.
            let ps: Vec<Vec<u32>> = prim.all("p").map(|p| nums(p.text_trim())).collect();
            let mut counts: Vec<u32> = Vec::new();
            let mut corner_rows: Vec<usize> = Vec::new(); // start of each corner's tuple in flat
            let mut flat: Vec<u32> = Vec::new();
            match kind {
                "triangles" | "polylist" | "lines" => {
                    flat = ps.into_iter().flatten().collect();
                    let n = flat.len() / stride;
                    let vc: Vec<u32> = if kind == "polylist" {
                        prim.child("vcount")
                            .map(|v| nums(v.text_trim()))
                            .unwrap_or_default()
                    } else if line {
                        vec![2; n / 2]
                    } else {
                        vec![3; n / 3]
                    };
                    let mut at = 0usize;
                    for c in vc {
                        if at + c as usize > n {
                            break;
                        }
                        counts.push(c);
                        corner_rows.extend((at..at + c as usize).map(|k| k * stride));
                        at += c as usize;
                    }
                }
                "polygons" | "linestrips" => {
                    for p in ps {
                        let base = flat.len();
                        let n = p.len() / stride;
                        flat.extend_from_slice(&p);
                        counts.push(n as u32);
                        corner_rows.extend((0..n).map(|k| base + k * stride));
                    }
                }
                _ => {
                    // Fans and strips: one per <p>, as triangles.
                    for p in ps {
                        let base = flat.len();
                        let n = p.len() / stride;
                        flat.extend_from_slice(&p);
                        for k in 2..n {
                            let (a, c, d) = if kind == "trifans" {
                                (0, k - 1, k)
                            } else if k % 2 == 0 {
                                (k - 2, k - 1, k)
                            } else {
                                (k - 1, k - 2, k)
                            };
                            counts.push(3);
                            corner_rows.extend([a, c, d].map(|j| base + j * stride));
                        }
                    }
                }
            }
            if flat.len() < stride {
                continue;
            }
            let at = |row: usize, off: usize| flat.get(row + off).copied().unwrap_or(u32::MAX);
            let indices: Vec<u32> = corner_rows.iter().map(|&r| at(r, vertex_off)).collect();
            // Corner attributes: from the primitive's inputs, or the <vertices> element's
            // (by the position index).
            let corner_attr = |doc: &mut Doc, sem: &str, comps: usize| -> Option<Vec<f32>> {
                let inp = ins
                    .iter()
                    .filter(|i| i.0 == sem)
                    .min_by_key(|i| i.3)
                    .map(|i| (i.1.clone(), i.2))
                    .or_else(|| {
                        vin.iter()
                            .filter(|i| i.0 == sem)
                            .min_by_key(|i| i.3)
                            .map(|i| (i.1.clone(), vertex_off))
                    })?;
                let src = doc.source(&inp.0)?;
                let mut out = Vec::with_capacity(corner_rows.len() * comps);
                for &r in &corner_rows {
                    let k = at(r, inp.1) as usize;
                    for c in 0..comps {
                        let v = src.0.get(k * src.1 + c).copied().unwrap_or(if c == 3 {
                            1.0
                        } else {
                            0.0
                        });
                        out.push(if c >= src.1 { 1.0 } else { v });
                    }
                }
                Some(out)
            };
            let normals: Option<Vec<[f32; 3]>> = corner_attr(self, "NORMAL", 3)
                .map(|v| v.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect());
            let uvs: Option<Vec<[f32; 2]>> = corner_attr(self, "TEXCOORD", 2)
                .map(|v| v.chunks_exact(2).map(|c| [c[0], 1.0 - c[1]]).collect());
            let colors: Option<Vec<[u8; 4]>> = corner_attr(self, "COLOR", 4).map(|v| {
                v.chunks_exact(4)
                    .map(|c| {
                        [
                            crate::builder::linear_to_srgb8(c[0]),
                            crate::builder::linear_to_srgb8(c[1]),
                            crate::builder::linear_to_srgb8(c[2]),
                            (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                        ]
                    })
                    .collect()
            });
            let material = prim
                .attr("material")
                .and_then(|s| bind.get(s).cloned().or_else(|| Some(format!("#{s}"))))
                .and_then(|u| self.material(&u, b));
            if line {
                let base = match material {
                    Some(m) => b.materials[m as usize].base_color,
                    None if colors.is_some() => [1.0; 4],
                    None => PLAIN,
                };
                let from = b.strokes.count();
                let mut start = 0;
                for n in counts.iter().map(|&n| n as usize) {
                    let run = start..start + n;
                    start += n;
                    let own = &indices[run.clone()];
                    if own.iter().any(|&i| i as usize >= positions.len()) {
                        continue;
                    }
                    let place =
                        |&i: &u32| b.near.place(xf.exact(positions[i as usize].map(f64::from)));
                    let at = own.iter().map(place).collect();
                    let colors = colors.as_ref().map_or(Vec::new(), |c| c[run].to_vec());
                    b.strokes.line(at, colors, base);
                }
                if let Some(h) = held {
                    b.strokes.tie(from, h.joint, 0, Vec::new());
                }
                continue;
            }
            let mut p = Poly::new(&positions, &counts, &indices);
            if let Some(n) = &normals {
                p.normals = Attr::Corner(n);
            }
            if let Some(t) = &uvs {
                p.uvs = Attr::Corner(t);
            }
            if let Some(c) = &colors {
                p.colors = Attr::Corner(c);
            }
            p.material = material;
            self.put(b, &p, xf, &positions, held)?;
        }
        Ok(())
    }

    /// A `<spline>` as a line. Each control point says how the curve goes on from it.
    fn spline(&mut self, s: &Node, xf: &Affine, b: &mut Builder) {
        let Some(v) = s.child("control_vertices") else {
            return;
        };
        let ins = inputs(v);
        let mut get = |what: &str| -> Vec<P> {
            let url = ins.iter().find(|i| i.0 == what).map(|i| i.1.clone());
            let Some(src) = url.and_then(|u| self.source(&u)) else {
                return Vec::new();
            };
            let at = |c: &[f32], i: usize| f64::from(c.get(i).copied().unwrap_or(0.0));
            let of = |c: &[f32]| [at(c, 0), at(c, 1), at(c, 2)];
            src.0.chunks(src.1).map(of).collect()
        };
        let (at, into, out) = (get("POSITION"), get("IN_TANGENT"), get("OUT_TANGENT"));
        let kinds: Vec<&str> = (ins.iter().find(|i| i.0 == "INTERPOLATION"))
            .and_then(|i| self.by_url(&i.1))
            .and_then(|n| n.child("Name_array").or(n.child("IDREF_array")))
            .map(|n| n.text_trim().split_ascii_whitespace().collect())
            .unwrap_or_default();
        let n = at.len();
        if n < 2 {
            return;
        }
        let closed = matches!(s.attr("closed"), Some("true" | "1"));
        let pieces = if closed { n } else { n - 1 };
        let each = steps(pieces);
        let near = |i: usize, by: isize| {
            let i = i as isize + by;
            match closed {
                true => at[i.rem_euclid(n as isize) as usize],
                false => at[i.clamp(0, n as isize - 1) as usize],
            }
        };
        let mut line: Vec<P> = Vec::new();
        for (i, p) in at.iter().copied().enumerate().take(pieces) {
            let q = near(i, 1);
            let j = (i + 1) % n;
            let (leave, arrive) = (out.get(i).copied(), into.get(j).copied());
            let four = match (kinds.get(i).copied(), leave, arrive) {
                (Some("BEZIER"), Some(a), Some(b)) => Some(([p, a, b, q], Basis::Bezier)),
                (Some("HERMITE"), Some(a), Some(b)) => {
                    let third = 1.0 / 3.0;
                    let four = [p, add(p, times(a, third)), sub(q, times(b, third)), q];
                    Some((four, Basis::Bezier))
                }
                (Some(k @ ("CARDINAL" | "BSPLINE")), ..) => {
                    let four = [near(i, -1), p, q, near(i, 2)];
                    let basis = match k {
                        "BSPLINE" => Basis::BSpline,
                        _ => Basis::CatmullRom,
                    };
                    Some((four, basis))
                }
                _ => None,
            };
            line.pop();
            match four {
                Some((four, basis)) => line.extend(cubic(&four, basis, Wrap::Open, each)),
                None => line.extend([p, q]),
            }
        }
        let at = line
            .into_iter()
            .map(|p| b.near.place(xf.exact(p)))
            .collect();
        b.strokes.line(at, Vec::new(), PLAIN);
    }

    fn node(
        &mut self,
        n: &'a Node,
        (parent, moving): (&M4, bool),
        b: &mut Builder,
        depth: usize,
    ) -> Result<()> {
        if depth > 128 {
            b.note_once("node tree too deep; the rest is not shown");
            return Ok(());
        }
        self.visits += 1;
        if self.visits > MAX_NODE_VISITS {
            b.note_once("nodes instanced too many times; the rest is not shown");
            return Ok(());
        }
        let m = mul(parent, &node_transform(n));
        let xf = Affine([m[0], m[1], m[2]]);
        // The number given in `plant`: the first joint is that of the whole scene.
        let joint = self.visits as u32;
        let moving = moving || self.moved(n);
        for c in &n.children {
            match c.name.as_str() {
                "instance_geometry" => {
                    let Some(g) = c.attr("url").and_then(|u| self.by_url(u)) else {
                        continue;
                    };
                    let mut bind = HashMap::new();
                    let mut im = Vec::new();
                    c.descendants("instance_material", &mut im);
                    for i in im {
                        if let (Some(s), Some(t)) = (i.attr("symbol"), i.attr("target")) {
                            bind.insert(s.to_owned(), t.to_owned());
                        }
                    }
                    let held = moving.then(|| Doc::held(joint));
                    self.geometry(g, &xf, &bind, held.as_ref(), b)?;
                }
                "instance_controller" => {
                    let mut bind = HashMap::new();
                    let mut im = Vec::new();
                    c.descendants("instance_material", &mut im);
                    for i in im {
                        if let (Some(s), Some(t)) = (i.attr("symbol"), i.attr("target")) {
                            bind.insert(s.to_owned(), t.to_owned());
                        }
                    }
                    if let Some((g, held)) = self.controlled(c, joint) {
                        self.geometry(g, &xf, &bind, Some(&held), b)?;
                        continue;
                    }
                    // A skin or morph: its base geometry (the bind pose).
                    let mut url = c.attr("url").map(str::to_owned);
                    let mut shape = IDENT;
                    for _ in 0..8 {
                        let Some(n) = url.as_deref().and_then(|u| self.by_url(u)) else {
                            break;
                        };
                        if n.name == "geometry" {
                            break;
                        }
                        let ctl = n.child("skin").or(n.child("morph"));
                        if let Some(m) = ctl
                            .and_then(|s| s.child("bind_shape_matrix"))
                            .map(|m| nums::<f64>(m.text_trim()))
                            .filter(|v| v.len() >= 16)
                        {
                            let mut t = IDENT;
                            for r in 0..4 {
                                for k in 0..4 {
                                    t[r][k] = m[r * 4 + k];
                                }
                            }
                            shape = mul(&t, &shape);
                        }
                        url = ctl.and_then(|s| s.attr("source")).map(str::to_owned);
                    }
                    let Some(g) = url.as_deref().and_then(|u| self.by_url(u)) else {
                        continue;
                    };
                    if g.name != "geometry" {
                        continue;
                    }
                    let w = mul(&m, &shape);
                    b.note_once("skinned meshes are shown in their bind pose");
                    self.geometry(g, &Affine([w[0], w[1], w[2]]), &bind, None, b)?;
                }
                "instance_node" => {
                    if let Some(t) = c.attr("url").and_then(|u| self.by_url(u)) {
                        self.node(t, (&m, moving), b, depth + 1)?;
                    }
                }
                "node" => self.node(c, (&m, moving), b, depth + 1)?,
                _ => {}
            }
        }
        Ok(())
    }
}

pub(crate) fn read(bytes: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let root = parse(bytes, MAX_NODES)?;
    if root.name != "COLLADA" {
        return bad("not a COLLADA document");
    }
    let mut ids = HashMap::new();
    index(&root, &mut ids);
    let mut b = Builder::new(limits);
    let asset = root.child("asset");
    let up = asset
        .and_then(|a| a.child("up_axis"))
        .map(|u| u.text_trim().to_owned())
        .unwrap_or_else(|| "Y_UP".into());
    let mut top = IDENT;
    b.up = match up.as_str() {
        "Z_UP" => Up::Z,
        "X_UP" => {
            // X up: turned so x becomes y.
            top = axis_angle([0.0, 0.0, 1.0], 90.0);
            Up::Y
        }
        _ => Up::Y,
    };
    if let Some(u) = asset
        .and_then(|a| a.child("unit"))
        .and_then(|u| u.attr("meter"))
        .and_then(|m| m.trim().parse::<f64>().ok())
    {
        b.unit = crate::usd::unit_of(u);
        if b.unit == Unit::Unknown {
            b.note(format!("unit: {u} m"));
        }
    }
    b.title = asset
        .and_then(|a| a.child("title"))
        .map(|t| t.text_trim().to_owned())
        .filter(|t| !t.is_empty());
    let mut tools = Vec::new();
    root.descendants("authoring_tool", &mut tools);
    b.generator = tools
        .first()
        .map(|t| t.text_trim().to_owned())
        .filter(|t| !t.is_empty());
    let mut doc = Doc {
        ids,
        resolver,
        materials: HashMap::new(),
        images: HashMap::new(),
        floats: HashMap::new(),
        visits: 0,
        rig: None,
    };
    let scene = root
        .child("scene")
        .and_then(|s| s.child("instance_visual_scene"))
        .and_then(|i| i.attr("url"))
        .and_then(|u| doc.by_url(u))
        .or_else(|| {
            root.child("library_visual_scenes")
                .and_then(|l| l.child("visual_scene"))
        });
    match scene {
        Some(s) => {
            doc.plant(&root, s, &top);
            for n in s.all("node") {
                doc.node(n, (&top, false), &mut b, 0)?;
            }
            if let Some(r) = doc.rig.take() {
                r.done(&mut b);
            }
        }
        None => {
            // No scene: every geometry where it stands.
            let xf = Affine([top[0], top[1], top[2]]);
            if let Some(lib) = root.child("library_geometries") {
                for g in lib.all("geometry") {
                    doc.geometry(g, &xf, &HashMap::new(), None, &mut b)?;
                }
            }
        }
    }
    b.finish()
}

/// Files of a `.zae` package.
struct ZipFiles(HashMap<String, Vec<u8>>);

impl Resolver for ZipFiles {
    fn read(&self, name: &str, max: usize) -> std::result::Result<Vec<u8>, String> {
        let key = crate::resolve::safe_relative(name)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .ok_or("not a path inside the package")?;
        match self.0.get(&key) {
            Some(b) if b.len() <= max => Ok(b.clone()),
            Some(_) => Err("too large".into()),
            None => Err("not in the package".into()),
        }
    }
}

/// Reads a `.zae` package: its manifest's root document, else its first `.dae`.
pub(crate) fn read_zae(bytes: &[u8], limits: &Limits) -> Result<Mesh> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| Error::Malformed(format!("ZAE package: {e}")))?;
    let mut files = HashMap::new();
    let mut budget = limits.max_unpacked;
    let mut first_dae = None;
    for i in 0..zip.len() {
        let mut f = zip
            .by_index(i)
            .map_err(|e| Error::Malformed(format!("ZAE package: {e}")))?;
        if !f.is_file() {
            continue;
        }
        let name = f
            .name()
            .map_err(|e| Error::Malformed(format!("ZAE package: {e}")))?
            .trim_start_matches('/')
            .replace('\\', "/");
        let mut data = Vec::new();
        (&mut f)
            .take(budget as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| Error::Malformed(format!("{name}: {e}")))?;
        if data.len() > budget {
            return Err(Error::TooLarge("ZAE package unpacks too large".into()));
        }
        budget -= data.len();
        if first_dae.is_none() && name.to_ascii_lowercase().ends_with(".dae") {
            first_dae = Some(name.clone());
        }
        files.insert(name, data);
    }
    let root = files
        .get("manifest.xml")
        .and_then(|m| parse(m, 1000).ok())
        .and_then(|m| m.find("dae_root").map(|r| uri_path(r.text_trim())))
        .filter(|r| files.contains_key(r))
        .or(first_dae)
        .ok_or_else(|| Error::Malformed("ZAE package without a COLLADA document".into()))?;
    let doc = files[&root].clone();
    let dir = root.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
    // Side files relative to the root document's folder inside the package.
    let files = if dir.is_empty() {
        files
    } else {
        files
            .into_iter()
            .filter_map(|(k, v)| {
                k.strip_prefix(&format!("{dir}/"))
                    .map(|r| (r.to_owned(), v))
            })
            .collect()
    };
    read(&doc, &ZipFiles(files), limits)
}
