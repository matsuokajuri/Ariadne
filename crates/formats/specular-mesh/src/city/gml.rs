//! CityGML: the members of the city are read one after another; what they are made of is
//! told by the names of the elements around the polygons.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use super::{Face, Gathered, Kind, Look, Object, Place, Ring, open_ring};
use crate::xml::{self, Node};
use crate::{Error, Result};

/// Elements in all, and depth of nested objects.
const MOST: usize = 400_000_000;
const DEEPEST: usize = 200;
/// Surfaces that placed copies of objects may add.
const COPIES: usize = 20_000_000;

/// Names are only compared, and there are millions of them.
fn tag(s: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    s.trim().trim_start_matches('#').hash(&mut h);
    h.finish() | 1
}

fn numbers(s: &str) -> impl Iterator<Item = f64> + '_ {
    let cut = s.split(|c: char| c.is_ascii_whitespace() || c == ',');
    cut.filter(|w| !w.is_empty())
        .map(|w| w.parse().unwrap_or(f64::NAN))
}

/// Where an element stands.
#[derive(Clone, Copy)]
struct At {
    unit: usize,
    kind: Kind,
    lod: Option<u16>,
    /// The innermost named element around it, in [`Reader::chains`]; 0: none.
    chain: u32,
    flip: bool,
    depth: usize,
}

struct Loop {
    id: u64,
    at: Vec<[f64; 3]>,
}

/// A polygon as it stands in the file.
struct Raw {
    at: At,
    rings: Vec<Loop>,
}

/// A copy of an object, by a matrix and a point.
struct Copied {
    at: At,
    what: std::result::Result<Rc<Vec<Raw>>, u64>,
    turn: [f64; 12],
    to: [f64; 3],
}

#[derive(Default)]
struct Reader {
    raw: Vec<Raw>,
    /// The names around, and the one around each.
    chains: Vec<(u64, u32)>,
    /// What the surfaces named elsewhere are.
    kinds: HashMap<u64, Kind>,
    images: HashMap<u64, u32>,
    colours: HashMap<u64, u32>,
    /// Texture coordinates of the rings.
    pins: HashMap<u64, Rc<Vec<[f32; 2]>>>,
    named: HashMap<String, u32>,
    models: HashMap<u64, Rc<Vec<Raw>>>,
    copies: Vec<Copied>,
}

pub(super) fn read(d: &[u8], out: &mut Gathered) -> Result<()> {
    let mut r = Reader {
        chains: vec![(0, 0)],
        ..Reader::default()
    };
    let mut city = false;
    let root = xml::parse_with(d, MOST, &mut |n, depth, above| {
        if depth != 2 || above != "CityModel" {
            return Some(n);
        }
        city = true;
        r.member(&n, out);
        None
    })?;
    if !city && root.name != "CityModel" {
        return Err(Error::Unsupported("CityGML without a city model".into()));
    }
    r.finish(out)
}

impl Reader {
    fn member(&mut self, n: &Node, out: &mut Gathered) {
        match n.name.as_str() {
            "name" if out.title.is_none() => {
                out.title = Some(n.text_trim().to_owned()).filter(|t| !t.is_empty());
            }
            "boundedBy" => {
                if let Some(s) = n.child("Envelope").and_then(|e| e.attr("srsName")) {
                    out.system = Some(s.to_owned());
                }
            }
            "appearanceMember" | "appearance" => {
                for a in n.all("Appearance") {
                    self.appearance(a, out);
                }
            }
            "cityObjectMember" | "featureMember" => {
                for o in &n.children {
                    *out.objects.entry(o.name.clone()).or_default() += 1;
                    out.units.push(Object::default());
                    let at = At {
                        unit: out.units.len() - 1,
                        kind: Kind::Other,
                        lod: None,
                        chain: 0,
                        flip: false,
                        depth: 0,
                    };
                    self.walk(o, at, out);
                }
            }
            _ => {}
        }
    }

    fn walk(&mut self, n: &Node, mut at: At, out: &mut Gathered) {
        at.depth += 1;
        if at.depth > DEEPEST {
            return;
        }
        if out.system.is_none()
            && let Some(s) = n.attr("srsName")
        {
            out.system = Some(s.to_owned());
        }
        if let Some(id) = n.attr("id") {
            self.chains.push((tag(id), at.chain));
            at.chain = (self.chains.len() - 1) as u32;
        }
        let name = n.name.as_str();
        match name {
            "Polygon" | "PolygonPatch" | "Triangle" | "Rectangle" => return self.polygon(n, at),
            // Not there in the world: they close what is open.
            "ClosureSurface" | "WaterClosureSurface" => return,
            "appearance" => {
                for a in n.all("Appearance") {
                    self.appearance(a, out);
                }
                return;
            }
            "BuildingPart" | "BridgePart" | "TunnelPart" => {
                out.units.push(Object {
                    parent: Some(at.unit),
                    ..Object::default()
                });
                at.unit = out.units.len() - 1;
                at.lod = None;
            }
            "ImplicitGeometry" => return self.copy(n, at, out),
            "OrientableSurface" => at.flip ^= n.attr("orientation") == Some("-"),
            _ => {}
        }
        if let Some(k) = Kind::of(name) {
            at.kind = k;
        }
        if let Some(l) = name.strip_prefix("lod").and_then(|l| l.chars().next())
            && let Some(l) = l.to_digit(10)
        {
            if name.ends_with("TerrainIntersection") {
                return;
            }
            at.lod = Some(l as u16 * 10);
        } else if let Some(l) = n.child("lod").and_then(|l| l.text_trim().parse().ok()) {
            // A relief says it in an element of its own.
            let l: u16 = l;
            at.lod = Some(l.min(9) * 10);
        }
        if let Some(h) = n.attr("href")
            && !matches!(at.kind, Kind::Other | Kind::Building)
        {
            self.kinds.entry(tag(h)).or_insert(at.kind);
        }
        for c in &n.children {
            self.walk(c, at, out);
        }
    }

    fn polygon(&mut self, n: &Node, at: At) {
        let mut rings = Vec::new();
        let outer = n.all("exterior").chain(n.all("outerBoundaryIs"));
        let inner = n.all("interior").chain(n.all("innerBoundaryIs"));
        for r in outer.chain(inner).flat_map(|b| b.all("LinearRing")) {
            let mut all: Vec<[f64; 3]> = Vec::new();
            let mut add = |s: &str, dims: Option<usize>| {
                let v: Vec<f64> = numbers(s).collect();
                let dims = dims.unwrap_or(match v.len() % 3 {
                    0 => 3,
                    _ => 2,
                });
                for p in v.chunks_exact(dims.max(2)) {
                    all.push([p[0], p[1], p.get(2).copied().unwrap_or(0.0)]);
                }
            };
            for c in &r.children {
                let dims = c.attr("srsDimension").and_then(|d| d.parse().ok());
                match c.name.as_str() {
                    "posList" | "pos" => add(&c.text, dims),
                    "coordinates" => {
                        let first = c.text_trim().split_ascii_whitespace().next();
                        add(&c.text, first.map(|f| f.split(',').count()));
                    }
                    "pointProperty" => {
                        if let Some(p) = c.find("pos") {
                            add(&p.text, None);
                        }
                    }
                    _ => {}
                }
            }
            if all.iter().flatten().all(|v| v.is_finite()) {
                rings.push(Loop {
                    id: r.attr("id").map_or(0, tag),
                    at: all,
                });
            }
        }
        if !rings.is_empty() {
            self.raw.push(Raw { at, rings });
        }
    }

    /// An object kept once and put in many places.
    fn copy(&mut self, n: &Node, at: At, out: &mut Gathered) {
        let turn: Vec<f64> = n
            .child("transformationMatrix")
            .map(|m| numbers(&m.text).collect())
            .unwrap_or_default();
        let to: Vec<f64> = n
            .child("referencePoint")
            .and_then(|p| p.find("pos"))
            .map(|p| numbers(&p.text).collect())
            .unwrap_or_default();
        let own = n
            .child("relativeGMLGeometry")
            .or_else(|| n.child("relativeGeometry"));
        let what = match own {
            Some(g) if !g.children.is_empty() => {
                let from = self.raw.len();
                for c in &g.children {
                    self.walk(c, at, out);
                }
                let all = Rc::new(self.raw.split_off(from));
                for c in &g.children {
                    if let Some(id) = c.attr("id") {
                        self.models.insert(tag(id), all.clone());
                    }
                }
                Ok(all)
            }
            Some(g) => match g.attr("href") {
                Some(h) => Err(tag(h)),
                None => return,
            },
            None => {
                out.outside += 1;
                return;
            }
        };
        let mut m = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        if turn.len() >= 12 && turn.iter().all(|v| v.is_finite()) {
            m.copy_from_slice(&turn[..12]);
        }
        let to = match to[..] {
            [x, y, z, ..] => [x, y, z],
            [x, y] => [x, y, 0.0],
            _ => [0.0; 3],
        };
        self.copies.push(Copied {
            at,
            what,
            turn: m,
            to,
        });
    }

    fn appearance(&mut self, a: &Node, out: &mut Gathered) {
        let parts = a.all("surfaceDataMember").chain(a.all("surfaceData"));
        for s in parts.flat_map(|m| &m.children) {
            match s.name.as_str() {
                "ParameterizedTexture" => self.texture(s, out),
                "GeoreferencedTexture" => out.draped += 1,
                "X3DMaterial" => {
                    let of = |name| s.child(name).map(|c| c.text_trim());
                    let Some(c) = of("diffuseColor") else {
                        continue;
                    };
                    let c: Vec<f64> = numbers(c).collect();
                    let [r, g, b] = c[..] else {
                        continue;
                    };
                    let gone: f64 = of("transparency")
                        .and_then(|t| t.parse().ok())
                        .unwrap_or(0.0);
                    let rgb = [r, g, b].map(|v| (v.clamp(0.0, 1.0) as f32).powf(2.2));
                    let name = of("name").unwrap_or_default().to_owned();
                    let opaque = (1.0 - gone.clamp(0.0, 1.0)) as f32;
                    let rgba = [rgb[0], rgb[1], rgb[2], opaque];
                    out.colours.push((name, rgba));
                    let i = (out.colours.len() - 1) as u32;
                    for t in s.all("target") {
                        self.colours.entry(tag(&t.text)).or_insert(i);
                    }
                }
                _ => {}
            }
        }
    }

    fn texture(&mut self, s: &Node, out: &mut Gathered) {
        let Some(name) = s.child("imageURI").map(|c| c.text_trim()) else {
            return;
        };
        let image = *self.named.entry(name.to_owned()).or_insert_with(|| {
            out.images.push(name.to_owned());
            (out.images.len() - 1) as u32
        });
        let mut pin = |around: &Node, target: &str| {
            let Some(list) = around.find("TexCoordList") else {
                return;
            };
            let own = tag(target);
            if self.images.contains_key(&own) {
                return;
            }
            self.images.insert(own, image);
            // Version 3 names the rings beside the coordinates.
            let rings: Vec<&str> = list.all("ring").map(|r| r.text_trim()).collect();
            for (i, c) in list.all("textureCoordinates").enumerate() {
                let Some(ring) = c.attr("ring").or(rings.get(i).copied()) else {
                    continue;
                };
                let all: Vec<f64> = numbers(&c.text).collect();
                let all = all.as_chunks::<2>().0;
                let uv = all.iter().map(|p| p.map(|v| v as f32)).collect();
                self.pins.insert(tag(ring), Rc::new(uv));
            }
        };
        for t in s.all("target") {
            if let Some(u) = t.attr("uri") {
                pin(t, u);
            }
        }
        for t in s.all("textureParameterization") {
            for a in t.all("TextureAssociation") {
                if let Some(u) = a.child("target") {
                    pin(a, u.text_trim());
                }
            }
        }
    }

    fn finish(mut self, out: &mut Gathered) -> Result<()> {
        let mut more = 0;
        let degrees = out.degrees();
        for c in std::mem::take(&mut self.copies) {
            let all = match c.what {
                Ok(all) => all,
                Err(id) => match self.models.get(&id) {
                    Some(all) => all.clone(),
                    None => {
                        out.outside += 1;
                        continue;
                    }
                },
            };
            more += all.len();
            if more > COPIES {
                return Err(Error::TooLarge("city with too many copies".into()));
            }
            // What is copied is in metres, also where the place is in degrees.
            let ground = Place::new(c.to, degrees);
            for r in all.iter() {
                let put = |p: &[f64; 3]| {
                    let m = &c.turn;
                    let one = |k: usize| m[k] * p[0] + m[k + 1] * p[1] + m[k + 2] * p[2] + m[k + 3];
                    let d = ground.back([one(0), one(4), one(8)]);
                    [c.to[0] + d[0], c.to[1] + d[1], c.to[2] + d[2]]
                };
                let rings = (r.rings.iter()).map(|l| Loop {
                    id: l.id,
                    at: l.at.iter().map(put).collect(),
                });
                self.raw.push(Raw {
                    at: At {
                        chain: r.at.chain,
                        flip: r.at.flip,
                        ..c.at
                    },
                    rings: rings.collect(),
                });
            }
        }
        for r in std::mem::take(&mut self.raw) {
            let mut kind = r.at.kind;
            let (mut image, mut colour) = (None, None);
            let mut at = r.at.chain;
            while at != 0 {
                let (id, up) = self.chains[at as usize];
                if at == r.at.chain
                    && matches!(kind, Kind::Other | Kind::Building)
                    && let Some(k) = self.kinds.get(&id)
                {
                    kind = *k;
                }
                image = image.or(self.images.get(&id).copied());
                colour = colour.or(self.colours.get(&id).copied());
                at = up;
            }
            let pinned = |l: &Loop| self.pins.get(&l.id).filter(|_| l.id != 0);
            let rings: Vec<Ring> = (r.rings.iter())
                .map(|l| {
                    let uv = pinned(l).filter(|_| image.is_some());
                    let uv = uv.map(|u| u.to_vec()).unwrap_or_default();
                    let mut own = open_ring(l.at.clone(), uv);
                    if r.at.flip {
                        own.at.reverse();
                        own.uv.reverse();
                    }
                    own
                })
                .collect();
            let look = match (image, colour) {
                (Some(i), _) if !rings[0].uv.is_empty() => Some(Look::Image(i)),
                (_, Some(c)) => Some(Look::Own(c)),
                _ => None,
            };
            let faces = out.units[r.at.unit].faces.entry(r.at.lod).or_default();
            faces.push(Face { rings, kind, look });
        }
        Ok(())
    }
}
