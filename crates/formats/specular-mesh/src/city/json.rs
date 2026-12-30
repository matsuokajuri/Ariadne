//! CityJSON: one object of all, or a sequence of them one a line, the first of which holds
//! what they have in common.

use serde_json::Value;

use super::{Face, Gathered, Kind, Look, Object, open_ring};
use crate::{Error, Result};

const DEEPEST: usize = 6;

pub(super) fn read(d: &[u8], out: &mut Gathered) -> Result<()> {
    let all = serde_json::Deserializer::from_slice(d).into_iter::<Value>();
    let mut common: Option<Value> = None;
    for v in all {
        let v = match v {
            Ok(v) => v,
            // The rest of a sequence is cut off.
            Err(_) if common.is_some() => {
                out.torn = true;
                break;
            }
            Err(e) => return Err(Error::Malformed(format!("CityJSON: {e}"))),
        };
        match v["type"].as_str() {
            Some("CityJSON") if common.is_none() => {
                head(&v, out);
                let place = Placed::of(&v, &v);
                place.objects(&v, out);
                common = Some(v);
            }
            Some("CityJSONFeature") => {
                let Some(c) = &common else { continue };
                Placed::of(c, &v).objects(&v, out);
            }
            _ => {}
        }
    }
    match common {
        Some(_) => Ok(()),
        None => Err(Error::Malformed("not a CityJSON file".into())),
    }
}

fn head(v: &Value, out: &mut Gathered) {
    let m = &v["metadata"];
    let system = m["referenceSystem"].as_str().or(m["crs"]["epsg"].as_str());
    out.system = system.map(str::to_owned).or_else(|| {
        let n = m["crs"]["epsg"].as_u64()?;
        Some(format!("EPSG:{n}"))
    });
    let title = m["title"].as_str().or(m["datasetTitle"].as_str());
    out.title = title.map(str::to_owned);
}

fn point(v: &Value) -> Option<[f64; 3]> {
    let v = v.as_array()?;
    let one = |i: usize| v.get(i)?.as_f64();
    Some([one(0)?, one(1)?, one(2)?])
}

/// The corners of a file or a feature, with the pictures and colours they share.
struct Placed<'a> {
    points: Vec<[f64; 3]>,
    /// Texture corners.
    pins: Vec<[f32; 2]>,
    look: &'a Value,
    models: &'a Value,
    model_points: Vec<[f64; 3]>,
}

/// What is known of the geometry being read.
struct Shape<'a> {
    kind: Kind,
    points: &'a [[f64; 3]],
    /// The kinds of its surfaces.
    names: Vec<Option<Kind>>,
    /// In [`Gathered::colours`] and [`Gathered::images`].
    colours: u32,
    images: u32,
}

/// What stands beside a surface: numbers nested as the surfaces are.
#[derive(Clone, Copy)]
struct Beside<'a> {
    kinds: &'a Value,
    colour: &'a Value,
    texture: &'a Value,
}

/// The element of a nested list; a number stands for all below it.
fn part(v: &Value, i: usize) -> &Value {
    match v {
        Value::Array(a) => a.get(i).unwrap_or(&Value::Null),
        v => v,
    }
}

/// What the first theme says of the surfaces.
fn theme(v: &Value) -> &Value {
    match v.as_object().and_then(|o| o.values().next()) {
        Some(t) if t["value"].is_null() => &t["values"],
        Some(t) => &t["value"],
        None => &Value::Null,
    }
}

impl<'a> Placed<'a> {
    fn of(common: &'a Value, own: &'a Value) -> Placed<'a> {
        let t = &common["transform"];
        let scale = point(&t["scale"]).unwrap_or([1.0; 3]);
        let to = point(&t["translate"]).unwrap_or([0.0; 3]);
        let list = |v: &'a Value| v.as_array().map_or(&[][..], |a| a);
        let look = match &own["appearance"] {
            Value::Null => &common["appearance"],
            v => v,
        };
        let models = &common["geometry-templates"];
        Placed {
            points: (list(&own["vertices"]).iter())
                .map(|p| {
                    let p = point(p).unwrap_or([f64::NAN; 3]);
                    [0, 1, 2].map(|i| p[i] * scale[i] + to[i])
                })
                .collect(),
            pins: (list(&look["vertices-texture"]).iter())
                .map(|p| [0, 1].map(|i| p[i].as_f64().unwrap_or(0.0) as f32))
                .collect(),
            look,
            models: &models["templates"],
            model_points: (list(&models["vertices-templates"]).iter())
                .map(|p| point(p).unwrap_or([f64::NAN; 3]))
                .collect(),
        }
    }

    fn objects(&self, v: &Value, out: &mut Gathered) {
        let Some(all) = v["CityObjects"].as_object() else {
            return;
        };
        let colours = out.colours.len() as u32;
        for m in self.look["materials"].as_array().into_iter().flatten() {
            let rgb = point(&m["diffuseColor"]).unwrap_or([0.8; 3]);
            let [r, g, b] = rgb.map(|v| (v.clamp(0.0, 1.0) as f32).powf(2.2));
            let gone = m["transparency"].as_f64().unwrap_or(0.0);
            let name = m["name"].as_str().unwrap_or_default().to_owned();
            let opaque = (1.0 - gone.clamp(0.0, 1.0)) as f32;
            out.colours.push((name, [r, g, b, opaque]));
        }
        let images = out.images.len() as u32;
        for t in self.look["textures"].as_array().into_iter().flatten() {
            out.images
                .push(t["image"].as_str().unwrap_or_default().to_owned());
        }
        let first = out.units.len();
        let place: std::collections::HashMap<&str, usize> = (all.keys().enumerate())
            .map(|(i, k)| (k.as_str(), first + i))
            .collect();
        for (id, o) in all {
            let name = o["type"].as_str().unwrap_or_default();
            // Of an extension: `+Shed`.
            let name = name.trim_start_matches('+');
            let parent = o["parents"][0].as_str().and_then(|p| place.get(p)).copied();
            if parent.is_none() {
                *out.objects.entry(name.to_owned()).or_default() += 1;
            }
            out.units.push(Object {
                parent: parent.filter(|p| *p != place[id.as_str()]),
                ..Object::default()
            });
            let unit = out.units.len() - 1;
            let mut shape = Shape {
                kind: Kind::of(name).unwrap_or_default(),
                points: &self.points,
                names: Vec::new(),
                colours,
                images,
            };
            for g in o["geometry"].as_array().into_iter().flatten() {
                if g["type"] == "GeometryInstance" {
                    self.copy(g, &shape, unit, out);
                    continue;
                }
                let mut faces = Vec::new();
                self.geometry(g, &mut shape, &mut faces);
                let to = out.units[unit].faces.entry(level(g)).or_default();
                to.extend(faces);
            }
        }
    }

    /// A template put somewhere.
    fn copy(&self, g: &Value, at: &Shape, unit: usize, out: &mut Gathered) {
        let model = g["template"]
            .as_u64()
            .and_then(|t| self.models.get(t as usize));
        let to = g["boundaries"][0].as_u64();
        let to = to.and_then(|t| self.points.get(t as usize));
        let (Some(model), Some(to)) = (model, to) else {
            return;
        };
        let m: Vec<f64> = (g["transformationMatrix"].as_array().into_iter().flatten())
            .filter_map(Value::as_f64)
            .collect();
        let points: Vec<[f64; 3]> = (self.model_points.iter())
            .map(|p| {
                let one = |k: usize| match m.get(k..k + 4) {
                    Some(r) => r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3],
                    None => p[k / 4],
                };
                [one(0) + to[0], one(4) + to[1], one(8) + to[2]]
            })
            .collect();
        let mut shape = Shape {
            points: &points,
            names: Vec::new(),
            ..*at
        };
        let mut faces = Vec::new();
        self.geometry(model, &mut shape, &mut faces);
        let own = out.units[unit].faces.entry(level(model)).or_default();
        own.extend(faces);
    }

    fn geometry(&self, g: &Value, shape: &mut Shape, out: &mut Vec<Face>) {
        // How deep the surfaces are nested.
        let depth = match g["type"].as_str() {
            Some("MultiSurface" | "CompositeSurface") => 1,
            Some("Solid") => 2,
            Some("MultiSolid" | "CompositeSolid") => 3,
            _ => return,
        };
        shape.names = (g["semantics"]["surfaces"].as_array().into_iter().flatten())
            .map(|s| match s["type"].as_str()? {
                // Not there in the world.
                "ClosureSurface" | "WaterClosureSurface" => None,
                n => Some(Kind::of(n.trim_start_matches('+')).unwrap_or(shape.kind)),
            })
            .collect();
        let beside = Beside {
            kinds: &g["semantics"]["values"],
            colour: theme(&g["material"]),
            texture: theme(&g["texture"]),
        };
        self.nested(&g["boundaries"], depth, beside, shape, out);
    }

    fn nested(&self, v: &Value, depth: usize, by: Beside, shape: &Shape, out: &mut Vec<Face>) {
        if depth == 0 {
            out.extend(self.surface(v, by, shape));
            return;
        }
        debug_assert!(depth < DEEPEST);
        for (i, v) in v.as_array().into_iter().flatten().enumerate() {
            let by = Beside {
                kinds: part(by.kinds, i),
                colour: part(by.colour, i),
                texture: part(by.texture, i),
            };
            self.nested(v, depth - 1, by, shape, out);
        }
    }

    fn surface(&self, v: &Value, by: Beside, shape: &Shape) -> Option<Face> {
        let kind = match by.kinds.as_u64().and_then(|k| shape.names.get(k as usize)) {
            Some(k) => (*k)?,
            None => shape.kind,
        };
        let mut image = None;
        let mut rings = Vec::new();
        for (i, r) in v.as_array()?.iter().enumerate() {
            let at: Option<Vec<[f64; 3]>> = (r.as_array()?.iter())
                .map(|n| shape.points.get(n.as_u64()? as usize).copied())
                .collect();
            let at = at.filter(|a| a.iter().flatten().all(|v| v.is_finite()))?;
            // The picture, then a corner of it for each of the ring's.
            let mut uv = Vec::new();
            if let Some([first, rest @ ..]) = part(by.texture, i).as_array().map(Vec::as_slice)
                && let Some(n) = first.as_u64()
            {
                image = Some(shape.images + n as u32);
                uv.extend(
                    rest.iter()
                        .filter_map(|k| self.pins.get(k.as_u64()? as usize).copied()),
                );
            }
            rings.push(open_ring(at, uv));
        }
        let own =
            |list: &str, n: u64| (n as usize) < self.look[list].as_array().map_or(0, Vec::len);
        let colour = by.colour.as_u64().filter(|n| own("materials", *n));
        let image = image.filter(|i| own("textures", u64::from(i - shape.images)));
        let look = match image {
            Some(i) if !rings.first()?.uv.is_empty() => Some(Look::Image(i)),
            _ => colour.map(|c| Look::Own(shape.colours + c as u32)),
        };
        Some(Face { rings, kind, look })
    }
}

/// `"2.2"`, or the number 2 in older files.
fn level(g: &Value) -> Option<u16> {
    let l = &g["lod"];
    let l = l.as_f64().or_else(|| l.as_str()?.parse().ok())?;
    (0.0..100.0)
        .contains(&l)
        .then_some((l * 10.0).round() as u16)
}
