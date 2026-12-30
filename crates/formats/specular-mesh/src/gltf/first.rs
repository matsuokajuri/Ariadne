//! glTF 1.0, rewritten as 2.0: what 2.0 keeps in arrays is in objects under names there, the
//! stride is the accessor's, a node has several meshes and a material is the values of a
//! shader, of which the diffuse colour or picture is taken. Skins are left out.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

/// The JSON and the body of a binary file of version 1.
pub(super) fn chunks(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let word = |at: usize| Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?) as usize);
    let end = 20usize.checked_add(word(12)?)?;
    // Written as JSON (0), the only way there is.
    (word(16)? == 0).then_some((bytes.get(20..end)?, bytes.get(end..)?))
}

/// The entries of one kind in order, and where each name is.
struct Named<'a> {
    list: Vec<&'a Value>,
    at: HashMap<&'a str, usize>,
}

fn named<'a>(doc: &'a Value, kind: &str) -> Named<'a> {
    let own = doc.get(kind).and_then(Value::as_object);
    let own: Vec<_> = own.into_iter().flatten().collect();
    Named {
        at: (own.iter().enumerate())
            .map(|(i, (k, _))| (k.as_str(), i))
            .collect(),
        list: own.into_iter().map(|e| e.1).collect(),
    }
}

impl Named<'_> {
    fn of(&self, name: &Value) -> Option<usize> {
        self.at.get(name.as_str()?).copied()
    }
}

pub(super) fn upgraded(doc: &Value) -> Value {
    let [accessors, views, buffers, images, textures] =
        ["accessors", "bufferViews", "buffers", "images", "textures"].map(|k| named(doc, k));
    let [materials, meshes, nodes, scenes] =
        ["materials", "meshes", "nodes", "scenes"].map(|k| named(doc, k));
    // As they are first, for the pictures; then one for each accessor with its own stride.
    let view = |v: &Value| {
        let mut out = Map::new();
        out.insert("buffer".into(), json!(buffers.of(&v["buffer"])));
        out.insert(
            "byteOffset".into(),
            json!(v["byteOffset"].as_u64().unwrap_or(0)),
        );
        out.insert(
            "byteLength".into(),
            json!(v["byteLength"].as_u64().unwrap_or(0)),
        );
        out
    };
    let mut all: Vec<Value> = views.list.iter().map(|v| view(v).into()).collect();
    let mut numbers = Vec::new();
    for a in &accessors.list {
        let mut own = (*a).clone();
        if let Some(v) = views.of(&a["bufferView"]) {
            let mut v = view(views.list[v]);
            if let Some(s) = a["byteStride"].as_u64().filter(|s| *s > 0) {
                v.insert("byteStride".into(), json!(s));
            }
            own["bufferView"] = json!(all.len());
            all.push(v.into());
        }
        numbers.push(own);
    }
    // The body of a binary file is the first of its buffers there.
    let sources: Vec<Value> = (buffers.list.iter())
        .map(|b| {
            let mut own = json!({"byteLength": b["byteLength"].as_u64().unwrap_or(0)});
            if let Some(uri) = b["uri"].as_str().filter(|u| *u != "data:,") {
                own["uri"] = json!(uri);
            }
            own
        })
        .collect();
    let pictures: Vec<Value> = (images.list.iter())
        .map(|i| {
            let held = &i["extensions"]["KHR_binary_glTF"];
            match views.of(&held["bufferView"]) {
                Some(v) => json!({"bufferView": v, "mimeType": held["mimeType"]}),
                None => json!({"uri": i["uri"]}),
            }
        })
        .collect();
    let looks: Vec<Value> = (textures.list.iter())
        .map(|t| match images.of(&t["source"]) {
            Some(i) => json!({"source": i}),
            None => json!({}),
        })
        .collect();
    let surfaces: Vec<Value> = (materials.list.iter())
        .map(|m| {
            let common = &m["extensions"]["KHR_materials_common"]["values"];
            let values = if common.is_object() {
                common
            } else {
                &m["values"]
            };
            let diffuse = &values["diffuse"];
            let mut own = json!({"metallicFactor": 0, "roughnessFactor": 1});
            if let Some(t) = textures.of(diffuse) {
                own["baseColorTexture"] = json!({"index": t});
            } else if diffuse.as_array().is_some_and(|c| c.len() >= 3) {
                let mut c = diffuse.as_array().cloned().unwrap_or_default();
                c.resize(4, json!(1.0));
                own["baseColorFactor"] = c.into();
            }
            json!({"name": m["name"], "pbrMetallicRoughness": own})
        })
        .collect();
    let shapes: Vec<Value> = (meshes.list.iter())
        .map(|m| {
            let parts = m["primitives"].as_array().into_iter().flatten().map(|p| {
                let mut names = Map::new();
                for (k, v) in p["attributes"].as_object().into_iter().flatten() {
                    if let Some(a) = accessors.of(v) {
                        let k = if k == "COLOR" { "COLOR_0" } else { k };
                        names.insert(k.to_owned(), json!(a));
                    }
                }
                let mut own = json!({"attributes": names, "mode": p["mode"].as_u64().unwrap_or(4)});
                if let Some(a) = accessors.of(&p["indices"]) {
                    own["indices"] = json!(a);
                }
                if let Some(m) = materials.of(&p["material"]) {
                    own["material"] = json!(m);
                }
                own
            });
            json!({"name": m["name"], "primitives": parts.collect::<Vec<_>>()})
        })
        .collect();
    let mut places: Vec<Value> = Vec::new();
    let mut more: Vec<Value> = Vec::new();
    let list = |v: &Value, of: &Named| -> Vec<usize> {
        let own = v.as_array().into_iter().flatten();
        own.filter_map(|n| of.of(n)).collect()
    };
    for n in &nodes.list {
        let mut own = Map::new();
        for k in ["matrix", "rotation", "translation", "scale", "name"] {
            if let Some(v) = n.get(k) {
                own.insert(k.into(), v.clone());
            }
        }
        let mut below = list(&n["children"], &nodes);
        let held = list(&n["meshes"], &meshes);
        if let Some(m) = held.first() {
            own.insert("mesh".into(), json!(m));
        }
        for m in held.iter().skip(1) {
            below.push(nodes.list.len() + more.len());
            more.push(json!({"mesh": m}));
        }
        if !below.is_empty() {
            own.insert("children".into(), json!(below));
        }
        places.push(own.into());
    }
    places.append(&mut more);
    let stages: Vec<Value> = (scenes.list.iter())
        .map(|s| json!({"nodes": list(&s["nodes"], &nodes)}))
        .collect();
    json!({
        "asset": {"version": "2.0", "generator": doc["asset"]["generator"]},
        "accessors": numbers,
        "bufferViews": all,
        "buffers": sources,
        "images": pictures,
        "textures": looks,
        "materials": surfaces,
        "meshes": shapes,
        "nodes": places,
        "scenes": stages,
        "scene": scenes.of(&doc["scene"]).unwrap_or(0),
        "animations": moves(doc, &accessors, &nodes),
    })
}

/// The inputs and outputs of a sampler are named by way of the animation's parameters.
fn moves(doc: &Value, accessors: &Named, nodes: &Named) -> Vec<Value> {
    let all = named(doc, "animations").list;
    all.into_iter()
        .map(|a| {
            let held = |name: &Value| accessors.of(&a["parameters"][name.as_str()?]);
            let samplers = named(a, "samplers");
            let own = samplers.list.iter().map(|s| {
                json!({
                    "input": held(&s["input"]),
                    "output": held(&s["output"]),
                    "interpolation": "LINEAR",
                })
            });
            let paths = a["channels"].as_array().into_iter().flatten();
            let paths = paths.filter_map(|c| {
                let target = &c["target"];
                let node = nodes.of(&target["id"])?;
                Some(json!({
                    "sampler": samplers.of(&c["sampler"])?,
                    "target": {"node": node, "path": target["path"]},
                }))
            });
            json!({"samplers": own.collect::<Vec<_>>(), "channels": paths.collect::<Vec<_>>()})
        })
        .collect()
}
