//! Shading groups of a Maya scene, their materials and textures.

use std::collections::HashMap;

use super::parse::File;
use crate::builder::{Builder, srgb_to_linear};
use crate::{Alpha, ImageData, Material, Resolver};

pub(super) struct Looks<'r> {
    resolver: &'r dyn Resolver,
    /// By shading group.
    known: HashMap<usize, Option<u32>>,
    images: HashMap<String, Option<u32>>,
    /// Materials with a pattern that is worked out rather than read.
    pub made_up: usize,
}

/// The materials of a shape.
#[derive(Default)]
pub(super) struct Faces {
    pub each: Option<Vec<Option<u32>>>,
    pub all: Option<u32>,
}

/// Steps from a material to its picture.
const FAR: usize = 8;

impl<'r> Looks<'r> {
    pub fn new(resolver: &'r dyn Resolver) -> Looks<'r> {
        Looks {
            resolver,
            known: HashMap::new(),
            images: HashMap::new(),
            made_up: 0,
        }
    }

    /// What the `count` faces of a shape look like, seen as its instance `i`.
    pub fn faces(&mut self, f: &File, n: usize, i: usize, count: usize, b: &mut Builder) -> Faces {
        let outs = f.outputs(n);
        let groups = |i: usize| {
            let whole = format!("iog[{i}]");
            let part = format!("iog[{i}].og[");
            let mut found: Vec<(Option<&str>, usize)> = Vec::new();
            for (attr, to, there) in outs {
                let set = f.nodes[*to].kind == "shadingEngine" && there.starts_with("dsm");
                if set && *attr == whole {
                    found.push((None, *to));
                } else if set && attr.starts_with(&part) {
                    found.push((Some(attr), *to));
                }
            }
            found
        };
        let mut found = groups(i);
        if found.is_empty() {
            found = groups(0);
        }
        let mut out = Faces::default();
        for (part, group) in found {
            let look = self.of(f, group, b);
            let Some(part) = part else {
                out.all = look;
                continue;
            };
            let words = members(f, n, part);
            let each = out.each.get_or_insert_with(|| vec![None; count]);
            for w in words {
                let Some(r) = w.strip_prefix("f[").and_then(|w| w.strip_suffix(']')) else {
                    continue;
                };
                let (from, to) = r.split_once(':').unwrap_or((r, r));
                let (from, to) = match r {
                    "*" => (0, count),
                    _ => match (from.parse::<usize>(), to.parse::<usize>()) {
                        (Ok(a), Ok(b)) => (a, b.saturating_add(1)),
                        _ => continue,
                    },
                };
                if let Some(own) = each.get_mut(from..to.min(count)) {
                    own.fill(look);
                }
            }
        }
        out
    }

    fn of(&mut self, f: &File, group: usize, b: &mut Builder) -> Option<u32> {
        if let Some(l) = self.known.get(&group) {
            return *l;
        }
        let made = f.input(group, "ss").map(|(m, _)| self.material(f, m, b));
        self.known.insert(group, made);
        made
    }

    fn material(&mut self, f: &File, m: usize, b: &mut Builder) -> u32 {
        let node = &f.nodes[m];
        let unlit = node.kind == "surfaceShader";
        // The names the kinds of materials have for their colour.
        let names = match unlit {
            true => &["oc"] as &[&str],
            false => &[
                "c",
                "bc",
                "base_color",
                "baseColor",
                "diffuse",
                "dc",
                "TEX_color_map",
            ],
        };
        let color = names.iter().find_map(|n| node.three(n));
        let lit = |v: f64| match f.linear {
            true => v as f32,
            false => srgb_to_linear(v as f32),
        };
        let mut color = color.map_or([0.5; 3], |c| c.map(lit));
        let through = match node.kind {
            "standardSurface" | "aiStandardSurface" | "openPBRSurface" => {
                let glass = node.num("t").or(node.num("transmission")).unwrap_or(0.0);
                let solid = node
                    .three("o")
                    .or(node.three("opacity"))
                    .unwrap_or([1.0; 3]);
                1.0 - (solid.iter().sum::<f64>() / 3.0) * (1.0 - 0.7 * glass.clamp(0.0, 1.0))
            }
            _ => node
                .three("it")
                .map_or(0.0, |t| t.iter().sum::<f64>() / 3.0),
        };
        let from = names.iter().find_map(|n| f.input(m, n));
        let mut texture = None;
        if let Some((t, _)) = from {
            texture = self.picture(f, t, b);
            match texture {
                Some(_) => color = [1.0; 3],
                None => self.made_up += 1,
            }
        }
        b.add_material(Material {
            name: node.name.clone(),
            base_color: [
                color[0],
                color[1],
                color[2],
                (1.0 - through).clamp(0.0, 1.0) as f32,
            ],
            texture,
            alpha: Alpha::Auto,
            unlit,
            aside: false,
        })
    }

    /// The first picture on the way to a material.
    fn picture(&mut self, f: &File, from: usize, b: &mut Builder) -> Option<u32> {
        let (mut next, mut seen) = (vec![from], 0);
        while let Some(t) = next.pop() {
            seen += 1;
            if seen > FAR * FAR {
                break;
            }
            let node = &f.nodes[t];
            let name = node.word("ftn").or(node.word("filename"));
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                let name = name.replace("\\\\", "/").replace('\\', "/");
                if let Some(i) = self.images.get(&name) {
                    return *i;
                }
                let read = self.read(&name, b);
                let made = b.add_image(read);
                self.images.insert(name, made);
                return made;
            }
            // Of a mixture, what was plugged in last comes first.
            next.extend(f.inputs(t).iter().filter(|i| !place(&i.0)).map(|i| i.1));
        }
        None
    }

    fn read(&self, name: &str, b: &Builder) -> ImageData {
        let max = b.limits.max_side_file;
        let name = name.replace("<UDIM>", "1001").replace("<udim>", "1001");
        let bare = name.rsplit('/').next().unwrap_or(&name);
        let mut tries = vec![name.clone(), bare.to_owned()];
        // The usual folders of a project.
        tries.extend(["sourceimages", "textures"].map(|d| format!("{d}/{bare}")));
        let mut reason = String::new();
        for t in &tries {
            match self.resolver.read(t, max) {
                Ok(bytes) => return ImageData::Bytes { bytes, mime: None },
                Err(e) => reason = e,
            }
        }
        ImageData::Missing { name, reason }
    }
}

/// Where a texture lies rather than what it shows.
fn place(attr: &str) -> bool {
    [
        "uv", "c", "vt", "fs", "rf", "mu", "mv", "s", "wu", "wv", "re", "of", "r", "n1", "n2",
    ]
    .iter()
    .filter(|a| **a != "c")
    .any(|a| *a == attr)
}

/// The faces of one group of a shape, as the file names them.
fn members<'a>(f: &File<'a>, n: usize, part: &str) -> Vec<&'a str> {
    let own: Vec<&str> = f.nodes[n].words(&format!("{part}.gcl")).collect();
    if !own.is_empty() {
        return own;
    }
    // Only in the step of the history that made the group.
    let id = f.input(n, &format!("{part}.gid"));
    let steps = id.iter().flat_map(|(id, _)| f.outputs(*id));
    let step = steps
        .clone()
        .find(|(_, to, _)| f.nodes[*to].kind == "groupParts");
    step.map_or_else(Vec::new, |(_, to, _)| f.nodes[*to].words("ic").collect())
}
