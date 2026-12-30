//! What a material looks like as far as one colour and one picture can say it: followed back
//! from the output of its nodes, or read from the settings files had before those.

use std::collections::HashMap;
use std::rc::Rc;

use super::file::View;
use crate::builder::{Builder, srgb_to_linear};
use crate::{Alpha, ImageData, Material, Resolver};

/// Texture coordinates to those of the picture: `u' = a·u + b·v + c`, and so for v.
pub(super) type Turn = [[f64; 3]; 2];

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Look {
    pub index: Option<u32>,
    /// The colours painted on the mesh count.
    pub tint: bool,
    pub turn: Option<Turn>,
}

pub(super) struct Looks<'r> {
    pub resolver: &'r dyn Resolver,
    known: HashMap<usize, Look>,
    images: HashMap<usize, Option<u32>>,
    /// Materials whose colour is computed point by point.
    pub made_up: usize,
}

/// The nodes of a material or a group, and what leads into each socket.
struct Tree<'f, 'a> {
    nodes: Vec<View<'f, 'a>>,
    into: HashMap<usize, (View<'f, 'a>, View<'f, 'a>)>,
}

/// Which groups we are in: the tree outside and the node that stands for this one.
type Path<'f, 'a> = Vec<(Rc<Tree<'f, 'a>>, View<'f, 'a>)>;

#[derive(Clone, Debug)]
enum Ink {
    Plain([f64; 4]),
    Image {
        at: usize,
        /// Multiplied with the picture.
        by: [f64; 4],
        turn: Option<Turn>,
    },
    Painted,
    /// Something no picture or colour stands for.
    Other,
}

#[derive(Clone, Debug)]
struct Surface {
    ink: Ink,
    alpha: f64,
    /// The picture's own alpha counts.
    cut: bool,
    lit: bool,
}

const DEEP: usize = 40;

impl<'f, 'a> Tree<'f, 'a> {
    fn of(t: &View<'f, 'a>) -> Rc<Tree<'f, 'a>> {
        let links = t.list("links");
        let ends = links.iter().filter_map(|l| {
            let from = (l.to("fromnode")?, l.to("fromsock")?);
            Some((l.to("tosock")?.at, from))
        });
        Rc::new(Tree {
            nodes: t.list("nodes"),
            into: ends.collect(),
        })
    }

    /// The node everything ends in.
    fn end(&self, kind: &str) -> Option<View<'f, 'a>> {
        let own = || self.nodes.iter().filter(|n| n.word("idname") == kind);
        // Several may be there; one is in use.
        own()
            .find(|n| n.int("flag") & (1 << 6) != 0)
            .or_else(|| own().next())
            .copied()
    }
}

fn socket<'f, 'a>(n: &View<'f, 'a>, side: &str, names: &str) -> Option<View<'f, 'a>> {
    let all = n.list(side);
    let find = |what: &str| {
        names
            .split('|')
            .find_map(|n| all.iter().find(|s| s.word(what) == n))
            .copied()
    };
    find("identifier").or_else(|| find("name"))
}

fn value(s: &View<'_, '_>) -> Vec<f64> {
    s.to("default_value")
        .map(|v| v.nums("value"))
        .unwrap_or_default()
}

fn colour(v: &[f64]) -> Ink {
    match v {
        [r, g, b, a, ..] => Ink::Plain([*r, *g, *b, *a]),
        [x, y, z] => Ink::Plain([*x, *y, *z, 1.0]),
        [x] => Ink::Plain([*x, *x, *x, 1.0]),
        _ => Ink::Other,
    }
}

/// Follows links through reroutes and into and out of groups.
struct Walk<'f, 'a> {
    path: Path<'f, 'a>,
    tree: Rc<Tree<'f, 'a>>,
    deep: usize,
}

impl<'f, 'a> Walk<'f, 'a> {
    fn go(&self, tree: Rc<Tree<'f, 'a>>, path: Path<'f, 'a>) -> Walk<'f, 'a> {
        Walk {
            path,
            tree,
            deep: self.deep + 1,
        }
    }

    /// What leads into a socket: the node, which of its outputs, and where we are then.
    fn from(&self, s: &View<'f, 'a>) -> Option<(Walk<'f, 'a>, View<'f, 'a>, View<'f, 'a>)> {
        if self.deep > DEEP {
            return None;
        }
        let (node, out) = *self.tree.into.get(&s.at)?;
        let here = self.go(Rc::clone(&self.tree), self.path.clone());
        match node.word("idname").as_str() {
            "NodeReroute" => here.from(node.list("inputs").first()?),
            "ShaderNodeGroup" | "NodeGroup" => {
                let tree = Tree::of(&node.to("id")?);
                let end = tree.end("NodeGroupOutput")?;
                let own = socket(&end, "inputs", &out.word("identifier"))?;
                let mut path = self.path.clone();
                path.push((Rc::clone(&self.tree), node));
                let inside = self.go(tree, path);
                // A group's output without a link has a value nobody sees.
                inside.from(&own)
            }
            "NodeGroupInput" => {
                let mut path = self.path.clone();
                let (tree, group) = path.pop()?;
                let own = socket(&group, "inputs", &out.word("identifier"))?;
                let outside = self.go(tree, path);
                outside.from(&own).or({
                    // Nothing leads in: the value set on the group.
                    Some((
                        self.go(Rc::clone(&self.tree), self.path.clone()),
                        group,
                        own,
                    ))
                })
            }
            _ => Some((here, node, out)),
        }
    }

    fn input(&self, node: &View<'f, 'a>, names: &str) -> Ink {
        let Some(s) = socket(node, "inputs", names) else {
            return Ink::Other;
        };
        match self.from(&s) {
            Some((walk, node, out)) => walk.ink(&node, &out),
            None if self.tree.into.contains_key(&s.at) => Ink::Other,
            None => colour(&value(&s)),
        }
    }

    /// A number, when it is one.
    fn number(&self, node: &View<'f, 'a>, names: &str) -> Option<f64> {
        match self.input(node, names) {
            Ink::Plain(c) => Some(c[0]),
            _ => None,
        }
    }

    fn ink(&self, node: &View<'f, 'a>, out: &View<'f, 'a>) -> Ink {
        let kind = node.word("idname");
        let through = |names: &str| self.input(node, names);
        match kind.strip_prefix("ShaderNode").unwrap_or(&kind) {
            // The value set on a group.
            "Group" => colour(&value(out)),
            "RGB" | "Value" => colour(&value(out)),
            "VertexColor" | "Attribute" => Ink::Painted,
            "TexImage" | "TexEnvironment" => {
                let Some(image) = node.to("id") else {
                    return Ink::Other;
                };
                let turn = match self.turn(node) {
                    Some(t) => t,
                    None => return Ink::Other,
                };
                Ink::Image {
                    at: image.at,
                    by: [1.0; 4],
                    turn,
                }
            }
            "HueSaturation" | "Gamma" | "BrightContrast" | "RGBCurve" | "Clamp" | "RGBToBW" => {
                through("Color|Value")
            }
            "Invert" => match (through("Color"), self.number(node, "Fac")) {
                (Ink::Plain(c), by) => {
                    let by = by.unwrap_or(1.0);
                    let turn = |v: f64| v * (1.0 - by) + (1.0 - v) * by;
                    Ink::Plain([turn(c[0]), turn(c[1]), turn(c[2]), c[3]])
                }
                (other, _) => other,
            },
            "MixRGB" | "Mix" => {
                let by = self.number(node, "Factor_Float|Fac|Factor");
                let one = through("A_Color|Color1|A");
                let two = through("B_Color|Color2|B");
                let how = match kind.ends_with("Mix") {
                    // The newer node has a structure of its own.
                    true => node.to("storage").map_or(0, |s| s.int("blend_type")),
                    false => node.int("custom1"),
                };
                mixed(one, two, by, how)
            }
            "ValToRGB" => {
                let at = self.number(node, "Fac");
                let own = node.to("storage").map(|b| ramp(&b, at));
                own.map_or(Ink::Other, Ink::Plain)
            }
            "CombineRGB" | "CombineColor" | "CombineXYZ" => {
                let own = ["Red|R|X", "Green|G|Y", "Blue|B|Z"].map(|n| self.number(node, n));
                match own {
                    [Some(r), Some(g), Some(b)] => Ink::Plain([r, g, b, 1.0]),
                    _ => Ink::Other,
                }
            }
            _ => Ink::Other,
        }
    }

    /// How a picture lies on the texture coordinates; `None` when it does not follow them.
    fn turn(&self, node: &View<'f, 'a>) -> Option<Option<Turn>> {
        let own = socket(node, "inputs", "Vector")?;
        let Some((walk, from, out)) = self.from(&own) else {
            return Some(None);
        };
        match from.word("idname").as_str() {
            "ShaderNodeUVMap" => Some(None),
            "ShaderNodeAttribute" => Some(None),
            "ShaderNodeTexCoord" => (out.word("name") == "UV").then_some(None),
            "ShaderNodeMapping" => {
                let first = walk.turn(&from)?;
                let three = |name: &str, old: &str| -> Option<[f64; 3]> {
                    let v = socket(&from, "inputs", name).map(|s| value(&s));
                    let v = v.filter(|v| v.len() > 2);
                    let old = || Some(from.to("storage")?.nums(old));
                    v.or_else(old)?.first_chunk().copied()
                };
                let by = three("Location", "loc")?;
                let angle = three("Rotation", "rot")?[2];
                let size = three("Scale", "size")?;
                let (sin, cos) = angle.sin_cos();
                let own = match from.int("custom1") {
                    // For textures: the other way round.
                    1 => {
                        let one = |k: f64| if k == 0.0 { 0.0 } else { 1.0 / k };
                        let (x, y) = (one(size[0]), one(size[1]));
                        let (a, b) = (cos * x, sin * x);
                        let (c, d) = (-sin * y, cos * y);
                        let back = |a: f64, b: f64| -(a * by[0] + b * by[1]);
                        [[a, b, back(a, b)], [c, d, back(c, d)]]
                    }
                    _ => [
                        [cos * size[0], -sin * size[1], by[0]],
                        [sin * size[0], cos * size[1], by[1]],
                    ],
                };
                Some(Some(match first {
                    Some(f) => after(&own, &f),
                    None => own,
                }))
            }
            _ => None,
        }
    }

    fn surface(&self, s: &View<'f, 'a>) -> Option<Surface> {
        let (walk, node, _) = self.from(s)?;
        let kind = node.word("idname");
        let kind = kind.strip_prefix("ShaderNode").unwrap_or(&kind);
        let made = |ink: Ink, alpha: f64| Surface {
            ink,
            alpha,
            cut: false,
            lit: false,
        };
        let through = |names: &str| walk.input(&node, names);
        Some(match kind {
            "BsdfPrincipled" => {
                let ink = through("Base Color");
                let clear = walk.number(&node, "Transmission Weight|Transmission");
                let glass = 1.0 - 0.7 * clear.unwrap_or(0.0).clamp(0.0, 1.0);
                let dark = matches!(ink, Ink::Plain(c) if c[..3].iter().all(|v| *v < 0.01));
                let strong = walk.number(&node, "Emission Strength").unwrap_or(1.0);
                let shine = through("Emission Color|Emission");
                let bright = match &shine {
                    Ink::Plain(c) => strong > 0.0 && c[..3].iter().any(|v| v * strong > 0.05),
                    Ink::Image { .. } => strong > 0.0,
                    _ => false,
                };
                let mut own = match dark && bright {
                    true => Surface {
                        lit: true,
                        ..made(shine, 1.0)
                    },
                    false => made(ink, 1.0),
                };
                own.alpha = glass;
                match through("Alpha") {
                    Ink::Plain(a) => own.alpha *= a[0].clamp(0.0, 1.0),
                    Ink::Image { .. } => own.cut = true,
                    _ => {}
                }
                own
            }
            "BsdfGlass" | "BsdfRefraction" => made(through("Color"), 0.3),
            "BsdfTransparent" => made(through("Color"), 0.0),
            "Emission" => Surface {
                lit: true,
                ..made(through("Color"), 1.0)
            },
            "MixShader" => {
                let all = node.list("inputs");
                let of = |i: usize| walk.surface(all.get(i)?);
                let by = walk.input(&node, "Fac");
                match (of(1), of(2)) {
                    (Some(a), Some(b)) if a.alpha == 0.0 || b.alpha == 0.0 => {
                        let first = a.alpha == 0.0;
                        let mut own = if first { b } else { a };
                        match by {
                            Ink::Plain(c) if first => own.alpha *= c[0].clamp(0.0, 1.0),
                            Ink::Plain(c) => own.alpha *= 1.0 - c[0].clamp(0.0, 1.0),
                            Ink::Image { .. } => own.cut = true,
                            _ => {}
                        }
                        own
                    }
                    (Some(a), Some(b)) => match by {
                        Ink::Plain(c) if c[0] > 0.5 => b,
                        Ink::Plain(_) => a,
                        // Mixed by the angle of sight, most often: what lies beneath.
                        _ => a,
                    },
                    (a, b) => a.or(b)?,
                }
            }
            "AddShader" => {
                let all = node.list("inputs");
                let of = |i: usize| walk.surface(all.get(i)?);
                match (of(0), of(1)) {
                    (Some(a), Some(b)) => match a.lit {
                        true => b,
                        false => a,
                    },
                    (a, b) => a.or(b)?,
                }
            }
            k if k.starts_with("Bsdf") || k == "SubsurfaceScattering" => {
                made(through("Color"), 1.0)
            }
            "EeveeSpecular" => made(through("Base Color"), 1.0),
            _ => return None,
        })
    }
}

/// `b` after `a`.
fn after(b: &Turn, a: &Turn) -> Turn {
    b.map(|r| {
        [
            r[0] * a[0][0] + r[1] * a[1][0],
            r[0] * a[0][1] + r[1] * a[1][1],
            r[0] * a[0][2] + r[1] * a[1][2] + r[2],
        ]
    })
}

fn mixed(one: Ink, two: Ink, by: Option<f64>, how: i64) -> Ink {
    let f = by.unwrap_or(0.5).clamp(0.0, 1.0);
    let blend = |a: [f64; 4], b: [f64; 4]| -> [f64; 4] {
        std::array::from_fn(|k| match (k, how) {
            (3, _) => a[3],
            (_, 1) => a[k] + b[k] * f,
            (_, 2) => a[k] * (1.0 - f + b[k] * f),
            (_, 3) => (a[k] - b[k] * f).max(0.0),
            _ => a[k] * (1.0 - f) + b[k] * f,
        })
    };
    let tinted = |at: usize, by: [f64; 4], turn: Option<Turn>, with: [f64; 4]| {
        let near = |k: usize| by[k] * (1.0 - f + with[k] * f);
        Ink::Image {
            at,
            by: [near(0), near(1), near(2), by[3]],
            turn,
        }
    };
    match (one, two) {
        (Ink::Plain(a), Ink::Plain(b)) => Ink::Plain(blend(a, b)),
        (Ink::Image { at, by, turn }, Ink::Plain(b)) if how == 2 => tinted(at, by, turn, b),
        (Ink::Plain(b), Ink::Image { at, by, turn }) if how == 2 => tinted(at, by, turn, b),
        (a, _) if f == 0.0 => a,
        (_, b) if f == 1.0 && matches!(how, 0) => b,
        (a @ Ink::Image { .. }, _) => a,
        (_, b @ Ink::Image { .. }) => b,
        (Ink::Painted, _) | (_, Ink::Painted) => Ink::Painted,
        _ => Ink::Other,
    }
}

/// A band of colours at a place in it, or the middle one of them.
fn ramp(b: &View<'_, '_>, at: Option<f64>) -> [f64; 4] {
    let n = b.int("tot").clamp(0, 32) as usize;
    let all: Vec<[f64; 5]> = (b.items("data").iter().take(n))
        .map(|c| ["r", "g", "b", "a", "pos"].map(|k| c.num(k)))
        .collect();
    let bare = |c: &[f64; 5]| [c[0], c[1], c[2], c[3]];
    let Some(at) = at else {
        let sum = |k: usize| all.iter().map(|c| c[k]).sum::<f64>() / n.max(1) as f64;
        return [sum(0), sum(1), sum(2), 1.0];
    };
    let next = all.iter().position(|c| c[4] >= at);
    match next {
        Some(0) => bare(&all[0]),
        Some(i) => {
            let (a, b) = (&all[i - 1], &all[i]);
            let f = (at - a[4]) / (b[4] - a[4]).max(1e-9);
            std::array::from_fn(|k| a[k] * (1.0 - f) + b[k] * f)
        }
        None => all.last().map_or([0.5, 0.5, 0.5, 1.0], bare),
    }
}

impl<'r> Looks<'r> {
    pub fn new(resolver: &'r dyn Resolver) -> Looks<'r> {
        Looks {
            resolver,
            known: HashMap::new(),
            images: HashMap::new(),
            made_up: 0,
        }
    }

    pub fn of(&mut self, m: &View<'_, '_>, b: &mut Builder) -> Look {
        if let Some(l) = self.known.get(&m.at) {
            return *l;
        }
        let nodes = m.to("nodetree");
        let nodes = nodes.filter(|_| m.int("use_nodes") != 0 || m.file().version >= 500);
        let look = match nodes {
            Some(t) => self.noded(m, &t, b),
            None => self.plain(m, b),
        };
        self.known.insert(m.at, look);
        look
    }

    /// The colour set for the view, which is there whatever the nodes do.
    fn viewed(m: &View<'_, '_>) -> [f32; 4] {
        let own = ["r", "g", "b"].map(|n| m.num(n) as f32);
        let own = match m.file().version < 250 {
            true => own.map(srgb_to_linear),
            false => own,
        };
        let a = if m.has("a") { m.num("a") as f32 } else { 1.0 };
        [own[0], own[1], own[2], a]
    }

    fn noded(&mut self, m: &View<'_, '_>, t: &View<'_, '_>, b: &mut Builder) -> Look {
        let tree = Tree::of(t);
        let end = tree.end("ShaderNodeOutputMaterial");
        let walk = Walk {
            path: Vec::new(),
            tree,
            deep: 0,
        };
        let own = end.and_then(|e| walk.surface(&socket(&e, "inputs", "Surface")?));
        let Some(own) = own else {
            self.made_up += 1;
            return self.add(m, b, Self::viewed(m), None, Alpha::Auto, false);
        };
        let alpha = own.alpha as f32;
        let cut = match m.int("blend_method") {
            3 => Alpha::Mask(m.num("alpha_threshold") as f32),
            _ => Alpha::Blend { front: false },
        };
        let how = if own.cut { cut } else { Alpha::Auto };
        let own_alpha = |c: [f64; 4]| [c[0] as f32, c[1] as f32, c[2] as f32, alpha];
        match own.ink {
            Ink::Plain(c) => self.add(m, b, own_alpha(c), None, Alpha::Auto, own.lit),
            Ink::Image { at, by, turn } => {
                let image = self.image(m, at, b);
                let mut look = self.add(m, b, own_alpha(by), image, how, own.lit);
                look.turn = turn;
                look
            }
            Ink::Painted => {
                let mut look = self.add(m, b, [1.0, 1.0, 1.0, alpha], None, Alpha::Auto, own.lit);
                look.tint = true;
                look
            }
            Ink::Other => {
                self.made_up += 1;
                let mut c = Self::viewed(m);
                c[3] = alpha;
                self.add(m, b, c, None, Alpha::Auto, own.lit)
            }
        }
    }

    /// Before nodes: a colour, and textures one above the other.
    fn plain(&mut self, m: &View<'_, '_>, b: &mut Builder) -> Look {
        let mut c = Self::viewed(m);
        if !m.has("a") && m.has("alpha") && m.int("mode") & (1 << 16 | 64) != 0 {
            c[3] = m.num("alpha") as f32;
        }
        let mut look = Look::default();
        for t in m.pins("mtex").into_iter().flatten() {
            let tex = t.to("tex");
            let image = tex.filter(|x| x.int("type") == 8).and_then(|x| x.to("ima"));
            // On the colour, by texture coordinates.
            if t.int("mapto") & 1 == 0 || t.int("texco") & 16 == 0 {
                continue;
            }
            let Some(image) = image else {
                self.made_up += usize::from(tex.is_some());
                continue;
            };
            let image = self.image(m, image.at, b);
            look = self.add(m, b, [1.0, 1.0, 1.0, c[3]], image, Alpha::Auto, false);
            let (size, by) = (t.three("size"), t.three("ofs"));
            if let (Some(s), Some(o)) = (size, by) {
                let by = |k: usize| 0.5 - 0.5 * s[k] + o[k];
                look.turn = Some([[s[0], 0.0, by(0)], [0.0, s[1], by(1)]]);
            }
            return look;
        }
        look.index = self.add(m, b, c, None, Alpha::Auto, false).index;
        look
    }

    fn add(
        &self,
        m: &View<'_, '_>,
        b: &mut Builder,
        base_color: [f32; 4],
        texture: Option<u32>,
        alpha: Alpha,
        unlit: bool,
    ) -> Look {
        let index = b.add_material(Material {
            name: m.title(),
            base_color,
            texture,
            alpha: if texture.is_some() {
                alpha
            } else {
                Alpha::Auto
            },
            unlit,
            aside: false,
        });
        Look {
            index: Some(index),
            ..Look::default()
        }
    }

    fn image(&mut self, m: &View<'_, '_>, at: usize, b: &mut Builder) -> Option<u32> {
        if let Some(i) = self.images.get(&at) {
            return *i;
        }
        let own = m.file().ids(b"IM").find(|i| i.at == at);
        let own = own.and_then(|i| self.data(&i, b.limits.max_side_file));
        let own = own.and_then(|i| b.add_image(i));
        self.images.insert(at, own);
        own
    }

    fn data(&self, i: &View<'_, '_>, max: usize) -> Option<ImageData> {
        let packed = i.to("packedfile").or_else(|| {
            let all = i.list("packedfiles");
            all.iter().find_map(|p| p.to("packedfile"))
        });
        if let Some(p) = packed {
            let own = p.raw("data")?;
            let n = (p.int("size").max(0) as usize).min(own.len());
            return Some(ImageData::Bytes {
                bytes: own[..n].to_vec(),
                mime: None,
            });
        }
        let name = i.word("name|filepath").replace('\\', "/");
        let name = name.trim_start_matches("//").replace("<UDIM>", "1001");
        if name.is_empty() {
            // Made by Blender itself: a grid or one colour.
            return None;
        }
        let bare = name.rsplit('/').next().unwrap_or("").to_owned();
        let mut reason = String::new();
        for n in [&name, &bare] {
            match self.resolver.read(n, max) {
                Ok(bytes) => return Some(ImageData::Bytes { bytes, mime: None }),
                Err(e) => reason = e,
            }
        }
        Some(ImageData::Missing { name, reason })
    }
}
