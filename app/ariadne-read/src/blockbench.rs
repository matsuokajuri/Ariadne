//! Blockbench 的模型（`.bbmodel`，JSON）：Minecraft 一类游戏里的方块和生物。换成 glTF 交给
//! 模型库显示，骨骼动画也照着动。
//!
//! 骨骼、方块的原点写的都是整个模型里的坐标；转动先绕 X、再绕 Y、最后绕 Z。贴图是像素画，
//! 先成倍放大，免得显示时糊掉。

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use serde_json::{Value, json};
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::pixels::{self, Rgba};

mod words;

type V3 = [f64; 3];

/// 贴图放大到多宽为止。
const SHARP: u32 = 1024;
/// 动画一秒取几次，一段最多取几次。
const RATE: f64 = 30.0;
const MOST: usize = 6_000;
const DEEP: usize = 200;

/// 一面的四个角：左上、右上、右下、左下（从外面看），各取 `from`（0）还是 `to`（1）。
const FACES: [(&str, [[usize; 3]; 4], V3); 6] = [
    (
        "north",
        [[1, 1, 0], [0, 1, 0], [0, 0, 0], [1, 0, 0]],
        [0.0, 0.0, -1.0],
    ),
    (
        "east",
        [[1, 1, 1], [1, 1, 0], [1, 0, 0], [1, 0, 1]],
        [1.0, 0.0, 0.0],
    ),
    (
        "south",
        [[0, 1, 1], [1, 1, 1], [1, 0, 1], [0, 0, 1]],
        [0.0, 0.0, 1.0],
    ),
    (
        "west",
        [[0, 1, 0], [0, 1, 1], [0, 0, 1], [0, 0, 0]],
        [-1.0, 0.0, 0.0],
    ),
    (
        "up",
        [[0, 1, 0], [1, 1, 0], [1, 1, 1], [0, 1, 1]],
        [0.0, 1.0, 0.0],
    ),
    (
        "down",
        [[0, 0, 1], [1, 0, 1], [1, 0, 0], [0, 0, 0]],
        [0.0, -1.0, 0.0],
    ),
];

/// `None`：不是这种文件。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if b.starts_with(b"<lz>") {
        return Some(Err(crate::told(t!("不支持压缩保存的 Blockbench 模型"))));
    }
    let v: Value = serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)).ok()?;
    v.get("elements")?.as_array()?;
    let mut m = Maker::new(&v);
    let made = m.whole(&v);
    if m.shown == 0 {
        return Some(Err(crate::told(t!("文件中没有可显示的物体"))));
    }
    let made = Source::from_vec(source.path().with_extension("glb"), made);
    let made = Arc::new(made);
    let mut told = Vec::new();
    if m.hidden > 0 {
        told.push(tf!("未显示的隐藏物体：{n}", n = m.hidden));
    }
    if m.other > 0 {
        told.push(tf!("未显示的其他类型物体：{n}", n = m.other));
    }
    crate::remarks::put(&made, told);
    Some(crate::registry().open_as(made, Format::Glb))
}

/// 三个数；写成文字的也认。
fn three(v: &Value) -> Option<V3> {
    let a = v.as_array()?;
    let at = |i: usize| -> Option<f64> {
        let v = a.get(i)?;
        let v = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())?;
        v.is_finite().then_some(v)
    };
    Some([at(0)?, at(1)?, at(2)?])
}

fn less(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn yes(v: &Value, name: &str, usual: bool) -> bool {
    v[name].as_bool().unwrap_or(usual)
}

/// 三个角度（度）换成四元数。
fn turned(a: V3) -> [f64; 4] {
    let [x, y, z] = a.map(|a| (a.to_radians() / 2.0).sin_cos());
    let ((sx, cx), (sy, cy), (sz, cz)) = (x, y, z);
    [
        sx * cy * cz - cx * sy * sz,
        cx * sy * cz + sx * cy * sz,
        cx * cy * sz - sx * sy * cz,
        cx * cy * cz + sx * sy * sz,
    ]
}

/// 一张贴图：换成的材质、按多大的格子算 UV、竖着排了几帧。
#[derive(Clone, Copy)]
struct Skin {
    material: usize,
    size: [f64; 2],
    frames: f64,
}

/// 一种材质的三角形。
#[derive(Default)]
struct Pile {
    at: Vec<[f32; 3]>,
    normal: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    index: Vec<u32>,
}

/// 一块骨头在哪个节点，没动的时候在哪里、转了多少。
#[derive(Clone, Copy)]
struct Bone {
    node: usize,
    at: V3,
    turn: V3,
}

struct Maker<'a> {
    /// 第五版以前，动画的横向是反着的。
    old: bool,
    res: [f64; 2],
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    materials: Vec<Value>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
    skins: Vec<(String, String, Skin)>,
    bare: Skin,
    items: HashMap<&'a str, &'a Value>,
    groups: HashMap<&'a str, &'a Value>,
    bones: HashMap<String, Bone>,
    shown: usize,
    hidden: usize,
    other: usize,
    box_uv: bool,
}

impl<'a> Maker<'a> {
    fn new(v: &'a Value) -> Maker<'a> {
        let meta = &v["meta"];
        let version = meta["format_version"].as_str().unwrap_or("4");
        let major = version
            .split('.')
            .next()
            .and_then(|n| n.parse::<u32>().ok());
        let res = |n: &str| v["resolution"][n].as_f64().filter(|n| *n > 0.0);
        let res = [res("width").unwrap_or(16.0), res("height").unwrap_or(16.0)];
        let by = |name: &str| {
            let all = v[name].as_array().into_iter().flatten();
            all.filter_map(|e| Some((e["uuid"].as_str()?, e))).collect()
        };
        let bare = Skin {
            material: 0,
            size: res,
            frames: 1.0,
        };
        let mut m = Maker {
            old: major.unwrap_or(4) < 5,
            res,
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
            images: Vec::new(),
            textures: Vec::new(),
            materials: vec![json!({"name": "", "doubleSided": true,
                "pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.8, 0.82, 1.0], "metallicFactor": 0.0}})],
            meshes: Vec::new(),
            nodes: Vec::new(),
            skins: Vec::new(),
            bare,
            items: by("elements"),
            groups: by("groups"),
            bones: HashMap::new(),
            shown: 0,
            hidden: 0,
            other: 0,
            box_uv: yes(meta, "box_uv", false),
        };
        // 这几种格式不让一张贴图自己定格子，都照整个模型的。
        let kind = meta["model_format"].as_str().unwrap_or("java_block");
        let whole = [
            "bedrock",
            "modded",
            "optifine",
            "skin",
            "java",
            "animated_entity",
        ];
        let whole = whole.iter().any(|k| kind.starts_with(k));
        for t in v["textures"].as_array().into_iter().flatten() {
            let skin = m.texture(t, whole).unwrap_or(m.bare);
            let own = |n: &str| match &t[n] {
                Value::String(s) => s.clone(),
                v => v.to_string(),
            };
            m.skins.push((own("uuid"), own("id"), skin));
        }
        m
    }

    fn texture(&mut self, t: &Value, whole: bool) -> Option<Skin> {
        let (_, own) = t["source"].as_str()?.split_once("base64,")?;
        let own = base64::engine::general_purpose::STANDARD.decode(own.trim());
        let own = pixels::decode_rgba("picture", &own.ok()?)?;
        let (w, h) = (own.w, own.h);
        let size = |n: &str, whole_size: f64| match t[n].as_f64() {
            Some(v) if v > 0.0 && !whole => v,
            _ => whole_size,
        };
        let size = [
            size("uv_width", self.res[0]),
            size("uv_height", self.res[1]),
        ];
        // 会动的贴图，一帧一帧竖着接下去，只显示第一帧。
        let tall = f64::from(h) / f64::from(w.max(1)) * size[0] / size[1];
        let frames = if tall >= 2.0 && tall.fract() == 0.0 {
            tall
        } else {
            1.0
        };
        let k = (SHARP / w.max(h).max(1)).max(1);
        let big = enlarged(&own.data, w, h, k);
        let clear = own
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| !matches!(p[3], 0 | 255));
        let png = crate::office::draw::png(&big)?;
        let view = self.view(&png);
        self.images
            .push(json!({"bufferView": view, "mimeType": "image/png"}));
        self.textures.push(json!({"source": self.images.len() - 1}));
        let mut material = json!({
            "name": t["name"].as_str().unwrap_or_default(),
            "doubleSided": true,
            "alphaMode": if clear { "BLEND" } else { "MASK" },
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": self.textures.len() - 1},
                "metallicFactor": 0.0,
            },
        });
        if !clear {
            material["alphaCutoff"] = json!(0.5);
        }
        self.materials.push(material);
        Some(Skin {
            material: self.materials.len() - 1,
            size,
            frames,
        })
    }

    fn view(&mut self, b: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let at = self.bin.len();
        self.bin.extend(b);
        self.views
            .push(json!({"buffer": 0, "byteOffset": at, "byteLength": b.len()}));
        self.views.len() - 1
    }

    fn numbers<const N: usize>(&mut self, all: &[[f32; N]]) -> usize {
        let b: Vec<u8> = all.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&b);
        let kind = ["SCALAR", "VEC2", "VEC3", "VEC4"][N - 1];
        let ends = |f: fn(f32, f32) -> f32| {
            let one = |i: usize| all.iter().map(|v| v[i]).reduce(f).unwrap_or(0.0);
            (0..N).map(one).collect::<Vec<_>>()
        };
        self.accessors.push(json!({
            "bufferView": view, "componentType": 5126, "count": all.len(), "type": kind,
            "min": ends(f32::min), "max": ends(f32::max),
        }));
        self.accessors.len() - 1
    }

    /// 一面写着用哪张贴图；`None` 是没有这一面。
    fn skin(&self, face: &Value) -> Option<Skin> {
        let own = match &face["texture"] {
            Value::Null => return None,
            Value::Number(n) => n.as_u64().and_then(|n| self.skins.get(n as usize)),
            Value::String(s) => {
                let s = s.trim_start_matches('#');
                self.skins.iter().find(|k| k.0 == s || k.1 == s)
            }
            _ => None,
        };
        Some(own.map_or(self.bare, |s| s.2))
    }

    fn whole(&mut self, v: &'a Value) -> Vec<u8> {
        let mut roots = Vec::new();
        let tree = v["outliner"].as_array().map_or(&[][..], Vec::as_slice);
        for n in tree {
            roots.extend(self.node(n, [0.0; 3], 0));
        }
        // 没有排进大纲的，也放上。
        if tree.is_empty() {
            let mut all: Vec<&Value> = self.items.values().copied().collect();
            all.sort_by_key(|e| e["uuid"].as_str());
            for e in all {
                roots.extend(self.element(e, [0.0; 3]));
            }
        }
        let clips = v["animations"].as_array().into_iter().flatten();
        let clips: Vec<Value> = clips.filter_map(|a| self.clip(a)).collect();
        // 单位是十六分之一个方块。
        self.nodes
            .push(json!({"children": roots, "scale": [0.0625, 0.0625, 0.0625]}));
        let mut own = json!({
            "asset": {"version": "2.0", "generator": "Blockbench"},
            "scene": 0,
            "scenes": [{"nodes": [self.nodes.len() - 1], "name": v["name"].as_str().unwrap_or_default()}],
            "nodes": self.nodes,
            "meshes": self.meshes,
            "materials": self.materials,
            "accessors": self.accessors,
            "bufferViews": self.views,
            "buffers": [{"byteLength": self.bin.len()}],
        });
        let more = [
            ("images", std::mem::take(&mut self.images)),
            ("textures", std::mem::take(&mut self.textures)),
            ("animations", clips),
        ];
        for (name, all) in more {
            if !all.is_empty() {
                own[name] = Value::Array(all);
            }
        }
        glb(own.to_string().into_bytes(), std::mem::take(&mut self.bin))
    }

    /// 大纲里的一项：一块骨头和它下面的，或者一个物体。
    fn node(&mut self, n: &'a Value, up: V3, deep: usize) -> Option<usize> {
        if let Some(id) = n.as_str() {
            let e = *self.items.get(id)?;
            return self.element(e, up);
        }
        if deep > DEEP {
            return None;
        }
        let id = n["uuid"].as_str().unwrap_or_default();
        // 第五版的说明写在另一张表里。
        let own = self.groups.get(id).copied().unwrap_or(n);
        let origin = three(&own["origin"]).unwrap_or([0.0; 3]);
        let turn = three(&own["rotation"]).unwrap_or([0.0; 3]);
        let at = less(origin, up);
        let node = self.nodes.len();
        let name = own["name"].as_str().unwrap_or_default();
        self.nodes
            .push(json!({"name": name, "translation": at, "rotation": turned(turn)}));
        let bone = Bone { node, at, turn };
        self.bones.insert(id.to_owned(), bone);
        self.bones.entry(name.to_owned()).or_insert(bone);
        let kids = n["children"].as_array().into_iter().flatten();
        let kids: Vec<usize> = kids
            .filter_map(|k| self.node(k, origin, deep + 1))
            .collect();
        if !kids.is_empty() {
            self.nodes[node]["children"] = json!(kids);
        }
        Some(node)
    }

    fn element(&mut self, e: &Value, up: V3) -> Option<usize> {
        let mut piles: HashMap<usize, Pile> = HashMap::new();
        let origin = three(&e["origin"]).unwrap_or([0.0; 3]);
        match e["type"].as_str().unwrap_or("cube") {
            "cube" | "mesh" if !yes(e, "visibility", true) => {
                self.hidden += 1;
                return None;
            }
            "cube" => self.cube(e, origin, &mut piles)?,
            "mesh" => self.mesh(e, &mut piles)?,
            "locator" | "null_object" | "bounding_box" => return None,
            _ => {
                self.other += 1;
                return None;
            }
        }
        if piles.is_empty() {
            return None;
        }
        self.shown += 1;
        let mut parts: Vec<_> = piles.into_iter().collect();
        parts.sort_by_key(|p| p.0);
        let mut primitives = Vec::new();
        for (material, p) in parts {
            let (at, normal, uv) = (
                self.numbers(&p.at),
                self.numbers(&p.normal),
                self.numbers(&p.uv),
            );
            let index: Vec<u8> = p.index.iter().flat_map(|v| v.to_le_bytes()).collect();
            let view = self.view(&index);
            self.accessors.push(json!({
                "bufferView": view, "componentType": 5125, "count": p.index.len(), "type": "SCALAR",
            }));
            primitives.push(json!({
                "attributes": {"POSITION": at, "NORMAL": normal, "TEXCOORD_0": uv},
                "indices": self.accessors.len() - 1,
                "material": material,
            }));
        }
        self.meshes.push(json!({"primitives": primitives}));
        let turn = three(&e["rotation"]).unwrap_or([0.0; 3]);
        let mut node = json!({
            "name": e["name"].as_str().unwrap_or_default(),
            "mesh": self.meshes.len() - 1,
            "translation": less(origin, up),
            "rotation": turned(turn),
        });
        if yes(e, "rescale", false) {
            node["scale"] = json!(rescaled(turn));
        }
        self.nodes.push(node);
        Some(self.nodes.len() - 1)
    }

    fn cube(&self, e: &Value, origin: V3, piles: &mut HashMap<usize, Pile>) -> Option<()> {
        let (from, to) = (three(&e["from"])?, three(&e["to"])?);
        let grow = e["inflate"].as_f64().unwrap_or(0.0);
        let stretch = three(&e["stretch"]).unwrap_or([1.0; 3]);
        let mut ends = [[0.0; 3]; 2];
        for i in 0..3 {
            let half = (to[i] - from[i]) / 2.0;
            let far = (half + grow) * stretch[i];
            ends[0][i] = from[i] + half - far - origin[i];
            ends[1][i] = from[i] + half + far - origin[i];
        }
        let boxed = yes(e, "box_uv", self.box_uv);
        let boxed = boxed.then(|| unfolded(e, less(to, from)));
        for (i, (name, corners, normal)) in FACES.iter().enumerate() {
            let face = &e["faces"][*name];
            let skin = match self.skin(face) {
                Some(s) => s,
                // 只写了从哪里展开、没有一面面写的。
                None if boxed.is_some() && face.is_null() => {
                    self.skins.first().map_or(self.bare, |s| s.2)
                }
                None => continue,
            };
            if !yes(face, "enabled", true) {
                continue;
            }
            let uv: Vec<f64> = match &boxed {
                Some(all) => all[i].to_vec(),
                None => {
                    let own = face["uv"].as_array().into_iter().flatten();
                    own.map(|v| v.as_f64().unwrap_or(0.0)).collect()
                }
            };
            let [a, b, c, d] = uv[..] else { continue };
            let mut uv = [[a, b], [c, b], [c, d], [a, d]];
            // 贴图顺时针转。
            let quarter = face["rotation"].as_f64().unwrap_or(0.0) / 90.0;
            uv.rotate_right((quarter as i64).rem_euclid(4) as usize);
            let at = corners.map(|c| [0, 1, 2].map(|k| ends[c[k]][k]));
            // 尺寸写成负数的，里外对调了。
            let inside = (0..3).filter(|k| ends[0][*k] > ends[1][*k]).count() % 2 == 1;
            let normal = if inside { normal.map(|n| -n) } else { *normal };
            put(piles, skin, &at, &uv, normal);
        }
        Some(())
    }

    fn mesh(&self, e: &Value, piles: &mut HashMap<usize, Pile>) -> Option<()> {
        let points: HashMap<&str, V3> = e["vertices"]
            .as_object()?
            .iter()
            .filter_map(|(k, v)| Some((&**k, three(v)?)))
            .collect();
        for face in e["faces"].as_object()?.values() {
            let own = face["vertices"].as_array().into_iter().flatten();
            let own: Vec<(V3, [f64; 2])> = own
                .filter_map(|k| {
                    let k = k.as_str()?;
                    let uv = &face["uv"][k];
                    let uv = [0, 1].map(|i| uv[i].as_f64().unwrap_or(0.0));
                    Some((*points.get(k)?, uv))
                })
                .collect();
            // 两个点的是一条边，不成面。
            if own.len() < 3 {
                continue;
            }
            let own = sorted(own);
            let skin = self.skin(face).unwrap_or(self.bare);
            let (at, uv): (Vec<V3>, Vec<[f64; 2]>) = own.into_iter().unzip();
            let normal = cross(less(at[1], at[0]), less(at[2], at[0]));
            let long = dot(normal, normal).sqrt();
            let normal = if long > 0.0 {
                normal.map(|n| n / long)
            } else {
                [0.0, 1.0, 0.0]
            };
            put(piles, skin, &at, &uv, normal);
        }
        Some(())
    }

    /// 一段动画：每块骨头照三十分之一秒取一次，曲线、算式都先算好。
    fn clip(&mut self, a: &Value) -> Option<Value> {
        let long = a["length"].as_f64().unwrap_or(0.0);
        let mut channels = Vec::new();
        let mut samplers = Vec::new();
        let animators = a["animators"].as_object().or(a["bones"].as_object())?;
        for (id, own) in animators {
            let bone = self.bones.get(id);
            let bone = bone.or_else(|| self.bones.get(own["name"].as_str()?));
            let Some(bone) = bone.copied() else { continue };
            let keys = match own {
                Value::Array(a) => a,
                own => match own["keyframes"].as_array() {
                    Some(a) => a,
                    None => continue,
                },
            };
            for (channel, path) in [
                ("rotation", "rotation"),
                ("position", "translation"),
                ("scale", "scale"),
            ] {
                let keys = words::Keys::new(keys, channel, self.old);
                let Some(end) = keys.end() else { continue };
                let end = end.max(long).min(3600.0);
                // 只有一个时刻的，从头到尾都是它。
                let still = keys.still();
                let n = if still {
                    1
                } else {
                    ((end * RATE).ceil() as usize).clamp(1, MOST)
                };
                let times: Vec<[f32; 1]> = (0..=n)
                    .map(|i| [(end * i as f64 / n as f64) as f32])
                    .collect();
                let values = times.iter().map(|t| keys.at(f64::from(t[0])));
                let output = match channel {
                    "rotation" => {
                        let own = values.map(|v| {
                            let a = [0, 1, 2].map(|i| bone.turn[i] + v[i]);
                            turned(a).map(|v| v as f32)
                        });
                        let own: Vec<[f32; 4]> = own.collect();
                        self.numbers(&own)
                    }
                    "position" => {
                        let own = values.map(|v| [0, 1, 2].map(|i| (bone.at[i] + v[i]) as f32));
                        let own: Vec<[f32; 3]> = own.collect();
                        self.numbers(&own)
                    }
                    _ => {
                        let own: Vec<[f32; 3]> = values.map(|v| v.map(|v| v as f32)).collect();
                        self.numbers(&own)
                    }
                };
                let input = self.numbers(&times);
                samplers.push(json!({"input": input, "output": output, "interpolation": "LINEAR"}));
                channels.push(json!({
                    "sampler": samplers.len() - 1,
                    "target": {"node": bone.node, "path": path},
                }));
            }
        }
        if channels.is_empty() {
            return None;
        }
        let name = a["name"].as_str().unwrap_or_default();
        Some(json!({"name": name, "channels": channels, "samplers": samplers}))
    }
}

/// 转过以后撑回原来那么宽。
fn rescaled(turn: V3) -> V3 {
    let r = turn.map(|a| {
        let a = a.abs().rem_euclid(90.0);
        let a = if a > 45.0 { 90.0 - a } else { a };
        1.0 / a.to_radians().cos()
    });
    [r[1] * r[2], r[0] * r[2], r[0] * r[1]]
}

/// 盒子展开的贴图：每一面占哪一块，次序同 `FACES`。
fn unfolded(e: &Value, size: V3) -> [[f64; 4]; 6] {
    let [x, y, z] = size.map(|v| v.abs().floor());
    let at = [0, 1].map(|i| e["uv_offset"][i].as_f64().unwrap_or(0.0));
    let mut all = [
        [z, z, x, y],
        [0.0, z, z, y],
        [2.0 * z + x, z, x, y],
        [z + x, z, z, y],
        [z + x, z, -x, -z],
        [z + 2.0 * x, 0.0, -x, z],
    ];
    if yes(e, "mirror_uv", false) {
        for f in &mut all {
            f[0] += f[2];
            f[2] = -f[2];
        }
        all.swap(1, 3);
    }
    all.map(|[u, v, w, h]| [at[0] + u, at[1] + v, at[0] + u + w, at[1] + v + h])
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// 四个点的可能没有照一圈写：两条对角线该是相交的。
fn sorted(mut own: Vec<(V3, [f64; 2])>) -> Vec<(V3, [f64; 2])> {
    // `a`、`b` 在 `c`–`d` 这条线的两边。
    let apart = |own: &[(V3, [f64; 2])], [a, b, c, d]: [usize; 4]| {
        let line = less(own[d].0, own[c].0);
        let side = |i: usize| cross(line, less(own[i].0, own[c].0));
        dot(side(a), side(b)) < 0.0
    };
    if own.len() == 4 && !(apart(&own, [0, 2, 1, 3]) && apart(&own, [1, 3, 0, 2])) {
        if apart(&own, [0, 1, 2, 3]) && apart(&own, [2, 3, 0, 1]) {
            own.swap(1, 2);
        } else if apart(&own, [0, 3, 1, 2]) && apart(&own, [1, 2, 0, 3]) {
            own.swap(2, 3);
        }
    }
    own
}

fn put(piles: &mut HashMap<usize, Pile>, skin: Skin, at: &[V3], uv: &[[f64; 2]], normal: V3) {
    let p = piles.entry(skin.material).or_default();
    let base = p.at.len() as u32;
    // 从外面看是顺时针的，和面朝的方向对不上时倒过来。
    let own = cross(less(at[1], at[0]), less(at[2], at[0]));
    let turned = dot(own, normal) < 0.0;
    for (a, t) in at.iter().zip(uv) {
        p.at.push(a.map(|v| v as f32));
        p.normal.push(normal.map(|v| v as f32));
        let v = t[1] / skin.size[1] / skin.frames;
        p.uv.push([(t[0] / skin.size[0]) as f32, v as f32]);
    }
    for i in 1..at.len() as u32 - 1 {
        let (b, c) = if turned { (i + 1, i) } else { (i, i + 1) };
        p.index.extend([base, base + b, base + c]);
    }
}

/// 每个点放大成 `k` × `k` 个。
fn enlarged(data: &[u8], w: u32, h: u32, k: u32) -> Rgba {
    let mut out = Vec::with_capacity(data.len() * (k * k) as usize);
    for row in data.chunks_exact((w * 4) as usize) {
        let wide: Vec<u8> = row
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| std::iter::repeat_n(*p, k as usize))
            .flatten()
            .collect();
        for _ in 0..k {
            out.extend(&wide);
        }
    }
    Rgba {
        w: w * k,
        h: h * k,
        data: out,
    }
}

fn glb(mut text: Vec<u8>, mut bin: Vec<u8>) -> Vec<u8> {
    text.resize(text.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut out = b"glTF\x02\0\0\0".to_vec();
    let size = |n: usize| (n as u32).to_le_bytes();
    out.extend(size(12 + 8 + text.len() + 8 + bin.len()));
    out.extend(size(text.len()));
    out.extend(b"JSON");
    out.extend(text);
    out.extend(size(bin.len()));
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

#[cfg(test)]
mod tests;
