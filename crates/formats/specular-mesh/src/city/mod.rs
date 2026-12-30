//! City models: CityGML (1.0 to 3.0) and CityJSON (files, and sequences of features one a
//! line), read into one mesh of the objects' surfaces.
//!
//! An object is often kept several times over, coarser and finer: the finest that is seen
//! from outside is shown. Surfaces have the textures and colours of the file's appearance;
//! those without are coloured by what they are (roofs, walls, water, …).

mod gml;
mod json;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};

use crate::builder::Builder;
use crate::ifc::geom::{P2, dot, len, newell, plane_basis, sub};
use crate::ifc::tri2d::triangulate;
use crate::{Alpha, ImageData, Limits, Material, Mesh, Resolver, Result, Unit, Up};

/// A city model that was read.
#[derive(Debug)]
pub struct City {
    pub mesh: Mesh,
    /// How many objects of each kind, by the names of CityGML.
    pub objects: BTreeMap<String, usize>,
    /// The coordinate system as the file names it.
    pub system: Option<String>,
    /// Levels of detail in the file, in tenths, coarsest first.
    pub levels: Vec<u16>,
    /// Objects none of whose surfaces are in the file.
    pub bare: usize,
    /// Objects placed from other files.
    pub outside: usize,
    /// The file ends in the middle.
    pub torn: bool,
}

/// Whether `d` is a CityGML file.
pub fn is_gml(d: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&d[..d.len().min(8192)]);
    head.contains("CityModel") && head.contains("citygml")
}

/// Whether `d` is a CityJSON file or a sequence of CityJSON features.
pub fn is_json(d: &[u8]) -> bool {
    let head = &d[..d.len().min(4096)];
    head.trim_ascii_start().starts_with(b"{") && {
        let has = |d: &[u8]| memchr::memmem::find(d, b"\"CityJSON\"").is_some();
        // The members of an object come in any order. The schemas of the format name it too.
        (has(head) || has(&d[d.len().saturating_sub(4096)..]))
            && memchr::memmem::find(head, b"\"$schema\"").is_none()
    }
}

pub fn read(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<City> {
    let mut all = Gathered::default();
    if is_json(d) {
        json::read(d, &mut all)?;
    } else {
        gml::read(d, &mut all)?;
    }
    all.build(resolver, limits)
}

/// What a surface belongs to, or is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Kind {
    #[default]
    Other,
    Building,
    Roof,
    Wall,
    Ground,
    Window,
    Door,
    Floor,
    Ceiling,
    Road,
    RoadSide,
    Railway,
    Square,
    Bridge,
    Tunnel,
    Water,
    Plant,
    Land,
    Relief,
    Furniture,
}

impl Kind {
    /// By an element's or an object's name; `None` for those that say nothing about it.
    fn of(name: &str) -> Option<Kind> {
        Some(match name {
            "Building" | "BuildingPart" | "BuildingUnit" | "Storey" => Kind::Building,
            "RoofSurface" => Kind::Roof,
            "WallSurface" | "InteriorWallSurface" => Kind::Wall,
            "GroundSurface" => Kind::Ground,
            "Window" | "WindowSurface" => Kind::Window,
            "Door" | "DoorSurface" => Kind::Door,
            "FloorSurface" | "OuterFloorSurface" => Kind::Floor,
            "CeilingSurface" | "OuterCeilingSurface" => Kind::Ceiling,
            "Road" | "TransportationComplex" | "TrafficArea" | "TrafficSpace" | "Track" => {
                Kind::Road
            }
            "AuxiliaryTrafficArea" | "AuxiliaryTrafficSpace" => Kind::RoadSide,
            "Railway" => Kind::Railway,
            "Square" | "TransportSquare" => Kind::Square,
            "Bridge" | "BridgePart" | "BridgeConstructionElement" | "BridgeConstructiveElement" => {
                Kind::Bridge
            }
            "Tunnel" | "TunnelPart" | "TunnelConstructiveElement" => Kind::Tunnel,
            "WaterBody" | "WaterSurface" | "Waterway" => Kind::Water,
            "WaterGroundSurface" => Kind::Ground,
            "PlantCover" | "SolitaryVegetationObject" => Kind::Plant,
            "LandUse" => Kind::Land,
            "ReliefFeature" | "TINRelief" => Kind::Relief,
            "CityFurniture" => Kind::Furniture,
            "GenericCityObject" | "OtherConstruction" | "CityObjectGroup" => Kind::Other,
            _ => return None,
        })
    }

    /// Linear.
    fn colour(self) -> [f32; 4] {
        let c: [u8; 3] = match self {
            Kind::Other => [190, 190, 186],
            Kind::Building | Kind::Wall => [222, 214, 200],
            Kind::Roof => [186, 98, 78],
            Kind::Ground | Kind::Floor => [150, 146, 138],
            Kind::Ceiling => [226, 224, 218],
            Kind::Window => [132, 172, 204],
            Kind::Door => [140, 104, 76],
            Kind::Road => [120, 122, 126],
            Kind::RoadSide => [158, 164, 150],
            Kind::Railway => [112, 100, 92],
            Kind::Square => [176, 170, 160],
            Kind::Bridge => [176, 180, 184],
            Kind::Tunnel => [142, 144, 148],
            Kind::Water => [92, 150, 200],
            Kind::Plant => [98, 148, 84],
            Kind::Land => [190, 200, 160],
            Kind::Relief => [170, 160, 132],
            Kind::Furniture => [204, 170, 90],
        };
        let [r, g, b] = c.map(|v| (f32::from(v) / 255.0).powf(2.2));
        [r, g, b, 1.0]
    }
}

/// Where a surface's look comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Look {
    Image(u32),
    /// One of the colours the file has.
    Own(u32),
    Kind(Kind),
}

#[derive(Clone, Debug, Default)]
struct Ring {
    at: Vec<[f64; 3]>,
    /// As written: from the bottom up. As many as there are corners.
    uv: Vec<[f32; 2]>,
}

/// A surface: its outline, then its holes.
#[derive(Clone, Debug)]
struct Face {
    rings: Vec<Ring>,
    kind: Kind,
    look: Option<Look>,
}

/// An object, or a part of one that is modelled on its own.
#[derive(Debug, Default)]
struct Object {
    parent: Option<usize>,
    /// By level of detail in tenths; `None` where the file has but one.
    faces: BTreeMap<Option<u16>, Vec<Face>>,
}

/// The finest level that is seen from outside; from the fourth on there are rooms too.
const OUTSIDE: u16 = 39;

impl Object {
    /// The level to show.
    fn best(&self) -> Option<Option<u16>> {
        let all = || self.faces.iter().filter(|f| !f.1.is_empty()).map(|f| *f.0);
        all()
            .filter(|l| l.is_none_or(|l| l <= OUTSIDE))
            .max()
            .or_else(|| all().max())
    }
}

/// What the readers put together.
#[derive(Default)]
struct Gathered {
    units: Vec<Object>,
    objects: BTreeMap<String, usize>,
    system: Option<String>,
    title: Option<String>,
    /// Names of the pictures.
    images: Vec<String>,
    /// Linear, with opacity.
    colours: Vec<(String, [f32; 4])>,
    outside: usize,
    torn: bool,
    /// Pictures that cover the ground from above, not a surface.
    draped: usize,
}

impl Gathered {
    /// The coordinates are degrees: latitude, longitude (or the other way round) and metres.
    fn degrees(&self) -> Option<bool> {
        let s = self.system.as_deref()?;
        if s.contains("CRS84") {
            return Some(false);
        }
        // `…/EPSG/0/6697`, `urn:ogc:def:crs:EPSG::4326`, `EPSG:4326`, also with a second
        // system for the heights: `urn:ogc:def:crs,crs:EPSG::4258,crs:EPSG::5783`.
        let after = &s[s.find("EPSG")? + 4..];
        let codes = after.split(|c: char| !c.is_ascii_digit());
        let code: u32 = codes.filter_map(|c| c.parse().ok()).find(|c| *c > 1000)?;
        let own = matches!(
            code,
            4001..=4999 | 6668 | 6697 | 7423 | 7843 | 7844 | 9518 | 10_162
        );
        own.then_some(true)
    }

    fn build(mut self, resolver: &dyn Resolver, limits: &Limits) -> Result<City> {
        // A building whose parts are finer than itself shows the parts.
        let best: Vec<Option<Option<u16>>> = self.units.iter().map(Object::best).collect();
        let mut shown: Vec<bool> = best.iter().map(Option::is_some).collect();
        for (i, u) in self.units.iter().enumerate() {
            let (Some(p), Some(own)) = (u.parent, best[i]) else {
                continue;
            };
            if best[p].is_some_and(|b| b < own) {
                shown[p] = false;
            }
        }
        let mut lone = vec![true; self.units.len()];
        for (i, u) in self.units.iter().enumerate().rev() {
            if best[i].is_some() || !lone[i] {
                lone[i] = false;
                if let Some(p) = u.parent {
                    lone[p] = false;
                }
            }
        }
        let bare = (self.units.iter().zip(&lone))
            .filter(|(u, l)| u.parent.is_none() && **l)
            .count();
        let mut levels: Vec<u16> = (self.units.iter())
            .flat_map(|u| u.faces.keys().filter_map(|k| *k))
            .collect();
        levels.sort_unstable();
        levels.dedup();
        let degrees = self.degrees();
        let mut faces: Vec<Face> = Vec::new();
        for (i, u) in self.units.iter_mut().enumerate() {
            if let Some(l) = best[i].filter(|_| shown[i]) {
                faces.extend(u.faces.remove(&l).unwrap_or_default());
            }
            u.faces.clear();
        }
        let look = |f: &Face| f.look.unwrap_or(Look::Kind(f.kind));
        faces.sort_by_key(look);

        let mut b = Builder::new(limits);
        b.up = Up::Z;
        b.unit = Unit::Metre;
        b.title = self.title.take();
        let first = faces
            .iter()
            .flat_map(|f| f.rings.first()?.at.first())
            .next();
        let place = Place::new(first.copied().unwrap_or_default(), degrees);
        let mut made: HashMap<Look, u32> = HashMap::new();
        for f in &faces {
            let l = look(f);
            let m = *made.entry(l).or_insert_with(|| {
                let m = self.material(l, f.kind, resolver, limits, &mut b);
                b.add_material(m)
            });
            b.material(Some(m));
            lay(f, &place, matches!(l, Look::Image(_)), &mut b)?;
        }
        if self.draped > 0 {
            b.note(format!(
                "{} textures laid over the ground not shown",
                self.draped
            ));
        }
        let mesh = b.finish()?;
        Ok(City {
            mesh,
            objects: self.objects,
            system: self.system,
            levels,
            bare,
            outside: self.outside,
            torn: self.torn,
        })
    }

    fn material(
        &self,
        look: Look,
        kind: Kind,
        resolver: &dyn Resolver,
        limits: &Limits,
        b: &mut Builder,
    ) -> Material {
        match look {
            Look::Kind(k) => Material {
                name: format!("{k:?}"),
                base_color: k.colour(),
                ..Material::default()
            },
            Look::Own(i) => {
                let (name, c) = &self.colours[i as usize];
                Material {
                    name: name.clone(),
                    base_color: *c,
                    ..Material::default()
                }
            }
            Look::Image(i) => {
                let name = &self.images[i as usize];
                let read = resolver.read(name, limits.max_side_file);
                let found = read.is_ok();
                let image = b.add_image(match read {
                    Ok(bytes) => ImageData::Bytes { bytes, mime: None },
                    Err(reason) => ImageData::Missing {
                        name: name.clone(),
                        reason,
                    },
                });
                Material {
                    name: name.clone(),
                    base_color: match found && image.is_some() {
                        true => [1.0; 4],
                        false => kind.colour(),
                    },
                    texture: image,
                    // Pictures of trees and railings are cut out.
                    alpha: match name.to_ascii_lowercase().ends_with(".png") {
                        true => Alpha::Mask(0.5),
                        false => Alpha::Auto,
                    },
                    ..Material::default()
                }
            }
        }
    }
}

/// From the file's coordinates to metres about the model's own place.
struct Place {
    from: [f64; 3],
    /// Metres to one unit of the first and the second coordinate; whether the first is the
    /// latitude.
    turn: Option<(f64, f64, bool)>,
}

impl Place {
    /// `degrees`: the coordinates are angles, the latitude first.
    fn new(from: [f64; 3], degrees: Option<bool>) -> Place {
        let turn = degrees.map(|first| {
            // The earth's radii of curvature there (GRS 80).
            let lat = (if first { from[0] } else { from[1] }).to_radians();
            let (a, e2) = (6_378_137.0_f64, 0.006_694_380_022_90);
            let w = 1.0 - e2 * lat.sin().powi(2);
            let north = a * (1.0 - e2) / w.powf(1.5);
            let east = a / w.sqrt() * lat.cos();
            let one = 1.0_f64.to_radians();
            match first {
                true => (north * one, east * one, true),
                false => (east * one, north * one, false),
            }
        });
        Place { from, turn }
    }

    fn at(&self, p: [f64; 3]) -> [f64; 3] {
        let d = [p[0] - self.from[0], p[1] - self.from[1]];
        let z = p[2] - self.from[2];
        match self.turn {
            None => [d[0], d[1], z],
            Some((a, b, true)) => [d[1] * b, d[0] * a, z],
            Some((a, b, false)) => [d[0] * a, d[1] * b, z],
        }
    }

    /// Metres to the east, to the north and up, as a step in the file's coordinates.
    fn back(&self, d: [f64; 3]) -> [f64; 3] {
        match self.turn {
            None => d,
            Some((a, b, true)) => [d[1] / a, d[0] / b, d[2]],
            Some((a, b, false)) => [d[0] / a, d[1] / b, d[2]],
        }
    }
}

/// Puts a surface into the mesh.
fn lay(f: &Face, place: &Place, textured: bool, b: &mut Builder) -> Result<()> {
    let Some(outer) = f.rings.first() else {
        return Ok(());
    };
    let rings: Vec<Vec<[f64; 3]>> = (f.rings.iter())
        .map(|r| r.at.iter().map(|p| place.at(*p)).collect())
        .collect();
    let n = newell(&rings[0]);
    let long = len(n);
    if outer.at.len() < 3 || long.is_nan() || long < 1e-12 {
        return Ok(());
    }
    let tris = if rings.len() == 1 && rings[0].len() == 3 {
        vec![[0, 1, 2]]
    } else {
        let (u, v) = plane_basis(n);
        let o = rings[0][0];
        let flat = |r: &Vec<[f64; 3]>| -> Vec<P2> {
            let one = |p: &[f64; 3]| {
                let d = sub(*p, o);
                [dot(d, u), dot(d, v)]
            };
            r.iter().map(one).collect()
        };
        let mut all = rings.iter().map(flat);
        let first = all.next().unwrap_or_default();
        triangulate(&first, &all.collect::<Vec<_>>())
    };
    let normal = n.map(|c| (c / long) as f32);
    let from = b.vertex_count();
    for (r, own) in rings.iter().zip(&f.rings) {
        for (i, p) in r.iter().enumerate() {
            let uv = own.uv.get(i).map(|t| [t[0], 1.0 - t[1]]);
            let uv = if textured {
                uv.or(Some([0.0; 2]))
            } else {
                None
            };
            b.vertex(p.map(|c| c as f32), Some(normal), None, uv)?;
        }
    }
    for t in tris {
        b.triangle(from + t[0], from + t[1], from + t[2])?;
    }
    Ok(())
}

/// Drops the corner that closes a ring, and those that repeat the one before; the texture
/// coordinates go with them.
fn open_ring(mut at: Vec<[f64; 3]>, mut uv: Vec<[f32; 2]>) -> Ring {
    // One pair a corner, the closing one's sometimes left out.
    if uv.len() + 1 == at.len() {
        uv.extend(uv.first().copied());
    }
    if uv.len() != at.len() {
        uv.clear();
    }
    if at.len() > 1 && at.first() == at.last() {
        at.pop();
        uv.pop();
    }
    let mut i = 1;
    while i < at.len() {
        if at[i] == at[i - 1] {
            at.remove(i);
            if !uv.is_empty() {
                uv.remove(i);
            }
        } else {
            i += 1;
        }
    }
    Ring { at, uv }
}
