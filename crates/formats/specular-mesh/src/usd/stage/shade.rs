//! What surfaces look like: the base colour, its picture and how see-through they are, from
//! `UsdPreviewSurface`, MaterialX (Standard Surface, OpenPBR, glTF PBR), Arnold and
//! NVIDIA's MDL materials, through node graphs and the interfaces of materials. What an MDL
//! material sets itself is read out of its module when that lies beside the scene.

use super::*;

/// How texture coordinates change on the way to the picture: scaled, turned (degrees),
/// moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Change {
    pub scale: [f64; 2],
    pub turn: f64,
    pub shift: [f64; 2],
}

impl Change {
    const NONE: Change = Change {
        scale: [1.0; 2],
        turn: 0.0,
        shift: [0.0; 2],
    };

    pub fn at(&self, t: [f32; 2]) -> [f32; 2] {
        let p = [0, 1].map(|a| f64::from(t[a]) * self.scale[a]);
        let (s, c) = self.turn.to_radians().sin_cos();
        let q = [c * p[0] - s * p[1], s * p[0] + c * p[1]];
        [0, 1].map(|a| (q[a] + self.shift[a]) as f32)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Picture {
    name: String,
    /// The layer whose folder it is relative to.
    base: String,
    /// The texture coordinates it is laid on with.
    pub coordinates: Option<String>,
    pub change: Option<Change>,
    /// What its colours are multiplied with.
    scale: [f32; 3],
}

impl Picture {
    /// One picture for each unit square of the texture coordinates.
    pub fn tiled(&self) -> bool {
        self.name.contains("<UDIM>")
    }
}

/// A material as far as it is drawn.
#[derive(Clone, Debug)]
pub(super) struct Look {
    name: String,
    colour: [f32; 4],
    pub picture: Option<Picture>,
    /// Its opacity comes from a picture too.
    holes: bool,
    cut: Option<f32>,
}

enum Source {
    /// With the layer that has it.
    Value(V, usize),
    /// The output of a shader.
    Shader(String),
}

/// A colour or a picture at the end of a graph.
enum Paint {
    Colour([f32; 3]),
    Picture(Picture),
}

/// Inputs that hold the colour of the surface, the usual ones first.
const COLOURS: [&str; 11] = [
    "diffuseColor",
    "base_color",
    "baseColor",
    "diffuse_reflection_color",
    "diffuse_color_constant",
    "base_color_factor",
    "diffuse_color",
    "glass_color",
    "transmittance_color",
    "albedo",
    "diffuse",
];
/// And its picture, where that is an input of its own.
const PICTURES: [&str; 8] = [
    "diffuse_texture",
    "base_color_texture",
    "base_color_texture_file",
    "diffuse_reflection_color_image",
    "diffuse_color_texture",
    "albedo_texture",
    "BaseColorMap",
    "basecolor_texture",
];
const FILES: [&str; 3] = ["inputs:file", "inputs:texture", "inputs:filename"];
/// How see-through glass is drawn; nothing behind it is bent or tinted here.
const GLASS: f32 = 0.35;

fn rgb(v: &V) -> Option<[f32; 3]> {
    let n = v.nums()?;
    match n.len() {
        1 => Some([n[0] as f32; 3]),
        3 | 4 => Some([n[0] as f32, n[1] as f32, n[2] as f32]),
        _ => None,
    }
}

/// The part of an MDL module that says what one of its materials is made of.
struct Module {
    text: String,
    layer: String,
}

impl Module {
    /// What follows `key:` among the arguments.
    fn argument(&self, key: &str) -> Option<&str> {
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == ':';
        self.text.match_indices(key).find_map(|(i, _)| {
            let rest = self.text[i + key.len()..].trim_start().strip_prefix(':')?;
            let free = !self.text[..i].ends_with(word) && !rest.starts_with(':');
            free.then(|| rest.trim_start())
        })
    }

    fn numbers(&self, key: &str) -> Option<Vec<f64>> {
        let rest = self.argument(key)?;
        let list = match rest.split_once('(') {
            Some((kind, list)) if kind.chars().all(char::is_alphanumeric) => {
                list.split_once(')')?.0
            }
            _ => rest.split([',', ')', ';']).next()?,
        };
        let one = |s: &str| s.trim().trim_end_matches(['f', 'd']).parse().ok();
        list.split(',').map(one).collect()
    }

    fn colour(&self, key: &str) -> Option<[f32; 3]> {
        let n = self.numbers(key)?;
        rgb(&V::Nums {
            arity: n.len(),
            data: n,
        })
    }

    fn file(&self, key: &str) -> Option<&str> {
        let rest = self.argument(key)?.strip_prefix("texture_2d")?.trim_start();
        let rest = rest.strip_prefix('(')?.trim_start().strip_prefix('"')?;
        rest.split('"').next().filter(|f| !f.is_empty())
    }
}

impl Look {
    pub fn tiled(&self) -> bool {
        self.picture.as_ref().is_some_and(Picture::tiled)
    }
}

impl Stage<'_> {
    /// Where `prim`'s attribute gets its value: through connections to the attribute that
    /// has one, or to the output of a shader.
    fn source(&mut self, prim: &str, name: &str, depth: usize) -> Option<Source> {
        if depth > 16 {
            return None;
        }
        let nodes = self.prim(prim);
        let to = self.targets(&nodes, name, "connectionPaths");
        if let Some((prim, name)) = to.first().and_then(|t| t.rsplit_once('.'))
            && let Some(s) = self.source(prim, name, depth + 1)
        {
            return Some(s);
        }
        if name.starts_with("outputs:") {
            return (!nodes.is_empty()).then(|| Source::Shader(prim.to_owned()));
        }
        let (v, k) = self.attr_from(&nodes, name)?;
        Some(Source::Value(v, nodes[k].layer))
    }

    fn value_of(&mut self, prim: &str, name: &str) -> Option<V> {
        match self.source(prim, name, 0)? {
            Source::Value(v, _) => Some(v),
            Source::Shader(_) => None,
        }
    }

    fn pair_of(&mut self, prim: &str, name: &str) -> Option<[f64; 2]> {
        let v = self.value_of(prim, name)?;
        let n = v.nums()?;
        (n.len() == 2).then(|| [n[0], n[1]])
    }

    /// The colour or picture that comes out of a shader: its own file, or the first of the
    /// things it mixes that has one.
    fn paint(&mut self, shader: &str, depth: usize) -> Option<Paint> {
        if depth > 12 {
            return None;
        }
        for f in FILES {
            if let Some(Source::Value(v, layer)) = self.source(shader, f, 0)
                && let Some(name) = v.as_str().filter(|n| !n.is_empty())
            {
                let (coordinates, change) = self.coordinates(shader);
                return Some(Paint::Picture(Picture {
                    name: name.to_owned(),
                    base: self.ids[layer].clone(),
                    coordinates,
                    change,
                    scale: self
                        .value_of(shader, "inputs:scale")
                        .and_then(|v| rgb(&v))
                        .unwrap_or([1.0; 3]),
                }));
            }
        }
        let mut plain = None;
        for i in [
            "in", "in1", "fg", "bg", "in2", "color", "a_color", "a", "x", "value", "default",
        ] {
            match self.source(shader, &format!("inputs:{i}"), 0) {
                Some(Source::Shader(s)) => match self.paint(&s, depth + 1) {
                    Some(Paint::Colour(c)) => plain = plain.or(Some(c)),
                    Some(p) => return Some(p),
                    None => {}
                },
                Some(Source::Value(v, _)) => plain = plain.or_else(|| rgb(&v)),
                None => {}
            }
        }
        plain.map(Paint::Colour)
    }

    /// The texture coordinates a texture shader uses, and what happens to them on the way.
    fn coordinates(&mut self, texture: &str) -> (Option<String>, Option<Change>) {
        let mut change = Change::NONE;
        // MaterialX tiles in the picture's own node.
        if let Some(s) = self.pair_of(texture, "inputs:uvtiling") {
            change.scale = s;
        }
        if let Some(o) = self.pair_of(texture, "inputs:uvoffset") {
            change.shift = o.map(|v| -v);
        }
        let mut name = None;
        let mut at = texture.to_owned();
        for _ in 0..8 {
            let next = ["inputs:st", "inputs:texcoord", "inputs:in"]
                .into_iter()
                .find_map(|i| match self.source(&at, i, 0) {
                    Some(Source::Shader(s)) => Some(s),
                    _ => None,
                });
            let Some(next) = next.filter(|n| *n != at) else {
                break;
            };
            at = next;
            let id = self.value_of(&at, "info:id");
            if id.as_ref().and_then(V::as_str) == Some("UsdTransform2d") {
                let turn = self.value_of(&at, "inputs:rotation");
                change = Change {
                    scale: self.pair_of(&at, "inputs:scale").unwrap_or([1.0; 2]),
                    turn: turn.and_then(|v| v.as_f64()).unwrap_or(0.0),
                    shift: self.pair_of(&at, "inputs:translation").unwrap_or([0.0; 2]),
                };
            }
            for i in ["inputs:varname", "inputs:geomprop"] {
                if let Some(v) = self.value_of(&at, i) {
                    name = v.as_str().map(str::to_owned).or(name);
                }
            }
        }
        (name, Some(change).filter(|c| *c != Change::NONE))
    }

    fn module(&mut self, shader: &str) -> Option<Module> {
        let nodes = self.prim(shader);
        let first = |st: &Self, names: [&str; 2]| {
            let found = names.into_iter().find_map(|n| st.attr_from(&nodes, n));
            found.and_then(|(v, k)| Some((v.as_str()?.to_owned(), nodes[k].layer)))
        };
        let (file, layer) = first(self, ["info:mdl:sourceAsset", "module"])?;
        let names = ["info:mdl:sourceAsset:subIdentifier", "name"];
        let (name, _) = first(self, names)?;
        let id = join(&self.ids[layer], &file)?;
        let bytes = self.files.read(&id, 4 << 20).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let own = text.match_indices("material").find_map(|(i, w)| {
            let rest = text[i + w.len()..].trim_start().strip_prefix(&*name)?;
            let end = !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
            end.then_some(rest)
        })?;
        Some(Module {
            text: own.split("export ").next()?.to_owned(),
            layer: id,
        })
    }

    /// The shader a material's surface comes from.
    fn surface(&mut self, material: &str) -> Vec<String> {
        let mut found = Vec::new();
        for kind in ["", "mtlx:", "mdl:", "arnold:", "ri:", "kma:", "glslfx:"] {
            let name = format!("outputs:{kind}surface");
            let nodes = self.prim(material);
            if self.targets(&nodes, &name, "connectionPaths").is_empty() {
                continue;
            }
            if let Some(Source::Shader(s)) = self.source(material, &name, 0)
                && s != material
            {
                found.push(s);
            }
        }
        if found.is_empty() {
            // Older files connect nothing.
            let nodes = self.prim(material);
            for c in self.children(&nodes) {
                let path = child_path(material, &c);
                let c = self.prim(&path);
                if self.field(&c, "typeName").and_then(V::as_str) == Some("Shader") {
                    found.push(path);
                }
            }
        }
        found
    }

    pub(super) fn look(&mut self, path: &str) -> Option<Rc<Look>> {
        if let Some(l) = self.looks.get(path) {
            return l.clone();
        }
        self.looks.insert(path.to_owned(), None);
        let shaders = self.surface(path);
        let look = shaders.iter().find_map(|s| self.shader(s)).map(|mut l| {
            path.rsplit('/')
                .next()
                .unwrap_or("")
                .clone_into(&mut l.name);
            Rc::new(l)
        });
        self.looks.insert(path.to_owned(), look.clone());
        look
    }

    /// `None` when nothing it says is known here.
    fn shader(&mut self, path: &str) -> Option<Look> {
        let input = |n: &str| format!("inputs:{n}");
        let module = self.module(path);
        let (mut colour, mut picture) = (None, None);
        let mut factor = false;
        for name in COLOURS {
            match self.source(path, &input(name), 0) {
                Some(Source::Value(v, _)) => colour = rgb(&v),
                Some(Source::Shader(s)) => match self.paint(&s, 0) {
                    Some(Paint::Colour(c)) => colour = Some(c),
                    Some(Paint::Picture(p)) => picture = Some(p),
                    None => {}
                },
                None => {}
            }
            let given = || module.as_ref().and_then(|m| m.colour(name));
            colour = colour.or_else(given);
            if colour.is_some() || picture.is_some() {
                factor = name == "base_color_factor";
                break;
            }
        }
        if picture.is_none() {
            for name in PICTURES {
                match self.source(path, &input(name), 0) {
                    Some(Source::Value(v, layer)) => {
                        let file = v.as_str().filter(|n| !n.is_empty());
                        picture = file.map(|name| Picture {
                            name: name.to_owned(),
                            base: self.ids[layer].clone(),
                            coordinates: None,
                            change: None,
                            scale: [1.0; 3],
                        });
                    }
                    Some(Source::Shader(s)) => {
                        if let Some(Paint::Picture(p)) = self.paint(&s, 0) {
                            picture = Some(p);
                        }
                    }
                    None => {}
                }
                let file = module.as_ref().and_then(|m| Some((m, m.file(name)?)));
                if let (None, Some((m, file))) = (&picture, file) {
                    picture = Some(Picture {
                        name: file.to_owned(),
                        base: m.layer.clone(),
                        coordinates: None,
                        change: None,
                        scale: [1.0; 3],
                    });
                }
                if picture.is_some() {
                    break;
                }
            }
            if let Some(p) = &mut picture
                && p.change.is_none()
            {
                p.change = self.spread(path, module.as_ref());
            }
        }
        let word = |st: &mut Self, n: &str| {
            let v = st.value_of(path, n)?;
            v.as_str().map(str::to_owned)
        };
        let id = word(self, "info:mdl:sourceAsset:subIdentifier");
        let id = id.or_else(|| word(self, "info:id")).unwrap_or_default();
        // What those have that are known but say no colour.
        let plain = match &*id {
            "UsdPreviewSurface" => 0.18,
            _ if id.starts_with("OmniPBR") || id.starts_with("AperturePBR") => 0.2,
            _ if id.starts_with("ND_") && id.contains("surface") => 0.8,
            _ if colour.is_some() || picture.is_some() => 0.0,
            _ => return None,
        };
        let mut c = match (&picture, colour) {
            (Some(_), Some(c)) if factor => c,
            (Some(p), _) => p.scale,
            (None, c) => c.unwrap_or([plain; 3]),
        };
        let number = |st: &mut Self, n: &str| -> Option<f64> {
            match st.source(path, &input(n), 0) {
                Some(Source::Value(v, _)) => v.as_f64().or_else(|| {
                    let n = v.nums()?;
                    Some(n.iter().sum::<f64>() / n.len().max(1) as f64)
                }),
                Some(Source::Shader(_)) => None,
                None => {
                    let n = module.as_ref()?.numbers(n)?;
                    n.first().copied()
                }
            }
        };
        let tint = match self.source(path, "inputs:diffuse_tint", 0) {
            Some(Source::Value(v, _)) => rgb(&v),
            _ => module.as_ref().and_then(|m| m.colour("diffuse_tint")),
        };
        let mut weight = number(self, "albedo_brightness").unwrap_or(1.0);
        weight *= number(self, "base_weight").unwrap_or(1.0);
        if id.starts_with("ND_standard_surface") {
            weight *= number(self, "base").unwrap_or(0.8);
        }
        for (c, t) in c.iter_mut().zip(tint.unwrap_or([1.0; 3])) {
            *c *= t * weight as f32;
        }
        let mut alpha = 1.0;
        let mut holes = false;
        for name in ["opacity", "geometry_opacity", "alpha", "base_alpha"] {
            if let Some(v) = number(self, name) {
                alpha = v.clamp(0.0, 1.0) as f32;
            }
            holes |= matches!(self.source(path, &input(name), 0), Some(Source::Shader(_)));
        }
        if number(self, "enable_opacity") == Some(1.0)
            && let Some(v) = number(self, "opacity_constant")
        {
            alpha = v.clamp(0.0, 1.0) as f32;
        }
        let through = ["transmission", "transmission_weight"];
        let through = through.into_iter().find_map(|n| number(self, n));
        if through.is_some_and(|t| t > 0.5)
            || ["Glass", "Translucent"].iter().any(|w| id.contains(w))
        {
            alpha = alpha.min(GLASS);
        }
        let cut = number(self, "opacityThreshold").filter(|c| *c > 0.0);
        Some(Look {
            name: String::new(),
            colour: [c[0], c[1], c[2], alpha],
            picture,
            holes,
            cut: cut.map(|c| c as f32),
        })
    }

    /// How an MDL material lays its pictures out.
    fn spread(&mut self, path: &str, module: Option<&Module>) -> Option<Change> {
        let mut of = |name: &str| -> Option<Vec<f64>> {
            match self.value_of(path, &format!("inputs:{name}")) {
                Some(v) => v.nums().map(|n| n.into_owned()),
                None => module?.numbers(name),
            }
        };
        let pair = |v: Option<Vec<f64>>, none: f64| match v.as_deref() {
            Some([a, b]) => [*a, *b],
            Some([a]) => [*a; 2],
            _ => [none; 2],
        };
        let change = Change {
            scale: pair(of("texture_scale"), 1.0),
            turn: of("texture_rotate").map_or(0.0, |v| v[0]),
            shift: pair(of("texture_translate"), 0.0),
        };
        Some(change).filter(|c| *c != Change::NONE)
    }

    /// The material bound at `path` (stage path), added to the builder once; `tile` is the
    /// number of the picture of a tiled one.
    pub(super) fn material(
        &mut self,
        path: &str,
        tile: Option<u32>,
        b: &mut Builder,
    ) -> Option<u32> {
        let key = (path.to_owned(), tile.unwrap_or(0));
        if let Some(m) = self.materials.get(&key) {
            return *m;
        }
        let look = self.look(path)?;
        let texture = match &look.picture {
            Some(p) => self.image(p, tile, b),
            None => None,
        };
        let alpha = match look.cut {
            Some(c) => Alpha::Mask(c),
            None if look.holes && texture.is_some() => Alpha::Blend { front: false },
            None => Alpha::default(),
        };
        let i = b.add_material(Material {
            name: look.name.clone(),
            base_color: look.colour,
            texture,
            alpha,
            ..Material::default()
        });
        self.materials.insert(key, Some(i));
        Some(i)
    }

    fn image(&mut self, p: &Picture, tile: Option<u32>, b: &mut Builder) -> Option<u32> {
        let name = p.name.replace("<UDIM>", &tile.unwrap_or(1001).to_string());
        let id = join(&p.base, &name);
        let key = id.clone().unwrap_or_else(|| name.clone());
        if let Some(i) = self.images.get(&key) {
            return *i;
        }
        let missing = |reason: String| ImageData::Missing {
            name: name.clone(),
            reason,
        };
        let data = match id {
            Some(id) => match self.files.read(&id, b.limits.max_side_file) {
                Ok(bytes) => ImageData::Bytes {
                    bytes,
                    mime: mime_of(&id).map(str::to_owned),
                },
                Err(reason) => missing(reason),
            },
            None => missing("not a relative path inside the model's folder".into()),
        };
        let i = b.add_image(data);
        self.images.insert(key, i);
        i
    }
}
