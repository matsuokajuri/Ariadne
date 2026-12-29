//! FreeCAD 的文档（.FCStd）：一个压缩包。`Document.xml` 写有哪些对象、摆在哪里，每个对象的形状
//! 另存一份 BREP；`GuiDocument.xml` 写哪些显示着、什么颜色。

use std::collections::{HashMap, HashSet};

use specular_mesh::curved::mesh::Patch;

use super::geom::{P, Place};
use super::{Colour, Model, Shape, Use, occt};
use crate::office::xml::{El, Package};

const DEEPEST: usize = 40;

/// 一个对象。
#[derive(Default)]
struct Object {
    kind: String,
    label: String,
    /// 自己的位置；没有写的不算有。
    place: Option<Place>,
    shape: Option<String>,
    mesh: Option<String>,
    /// 装在里面的。
    group: Vec<String>,
    /// 用到的别的对象。
    uses: Vec<String>,
    /// 指着另一个对象，照它画。
    link: Option<String>,
    /// 指着别的文件里的。
    away: bool,
}

/// 对象怎样显示。
#[derive(Default)]
struct Look {
    shown: Option<bool>,
    colour: Option<Colour>,
    /// 每个面各自的颜色。
    faces: Vec<Colour>,
    clear: f32,
}

/// 存成一个整数的颜色；透明的那一个字节是反的，这里不用。
fn packed(v: u32) -> Colour {
    let [r, g, b, _] = v.to_be_bytes();
    [r, g, b, 255].map(|c| f32::from(c) / 255.0)
}

fn place(e: &El) -> Option<Place> {
    let n = |k: &str| e.num(k);
    let q = [n("Q0")?, n("Q1")?, n("Q2")?, n("Q3")?];
    let size = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if size < 1e-12 {
        return None;
    }
    let [x, y, z, w] = q.map(|v| v / size);
    Some(Place {
        m: [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y + z * w),
                2.0 * (x * z - y * w),
            ],
            [
                2.0 * (x * y - z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z + x * w),
            ],
            [
                2.0 * (x * z + y * w),
                2.0 * (y * z - x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ],
        t: [n("Px")?, n("Py")?, n("Pz")?],
    })
}

fn objects(doc: &El) -> HashMap<String, Object> {
    let mut all: HashMap<String, Object> = HashMap::new();
    if let Some(list) = doc.kid("Objects") {
        for o in list.all("Object") {
            let name = o.at("name").unwrap_or("").to_owned();
            all.entry(name).or_default().kind = o.at("type").unwrap_or("").to_owned();
        }
    }
    let data = doc.kid("ObjectData").into_iter();
    for o in data.flat_map(|d| d.all("Object")) {
        let Some(own) = o.at("name").and_then(|n| all.get_mut(n)) else {
            continue;
        };
        let props = o.kid("Properties").into_iter();
        for p in props.flat_map(|p| p.all("Property")) {
            let names = |e: &El| {
                let mut found = Vec::new();
                for tag in ["Link", "LinkSub"] {
                    e.find_all(tag, &mut found);
                }
                let named = found.iter().filter_map(|l| l.at("value").or(l.at("name")));
                let named = named.filter(|n| !n.is_empty());
                named.map(str::to_owned).collect::<Vec<_>>()
            };
            match p.at("name").unwrap_or("") {
                "Label" => {
                    let text = p.kid("String").and_then(|s| s.at("value"));
                    own.label = text.unwrap_or("").to_owned();
                }
                // 链接的位置有它自己的名字，两样都写时是一样的。
                "Placement" | "LinkPlacement" => {
                    let at = p.kid("PropertyPlacement").and_then(place);
                    own.place = own.place.or(at);
                }
                "Shape" => {
                    let file = p.kid("Part").and_then(|s| s.at("file"));
                    own.shape = file.filter(|f| !f.is_empty()).map(str::to_owned);
                }
                "Mesh" => {
                    let file = p.kid("Mesh").and_then(|s| s.at("file"));
                    own.mesh = file.filter(|f| !f.is_empty()).map(str::to_owned);
                }
                "Group" => own.group = names(p),
                "LinkedObject" => {
                    let x = p.kid("XLink").or_else(|| p.kid("Link"));
                    let name = x.and_then(|x| x.at("name").or(x.at("value")));
                    own.link = name.filter(|n| !n.is_empty()).map(str::to_owned);
                    own.away = x.and_then(|x| x.at("file")).is_some_and(|f| !f.is_empty());
                }
                _ => own.uses.extend(names(p)),
            }
        }
    }
    all
}

fn looks(pack: &Package) -> HashMap<String, Look> {
    let mut all = HashMap::new();
    let Some(doc) = pack.xml("GuiDocument.xml") else {
        return all;
    };
    let data = doc.kid("ViewProviderData").into_iter();
    for v in data.flat_map(|d| d.all("ViewProvider")) {
        let mut l = Look::default();
        let props = v.kid("Properties").into_iter();
        for p in props.flat_map(|p| p.all("Property")) {
            let value = |tag: &str| p.kid(tag).and_then(|e| e.at("value"));
            let file = |tag: &str| pack.read(p.kid(tag)?.at("file").filter(|f| !f.is_empty())?);
            let word = |b: &[u8], at: usize| {
                let v = b.get(at..at + 4)?;
                Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
            };
            match p.at("name").unwrap_or("") {
                "Visibility" => l.shown = value("Bool").map(|v| v == "true"),
                "ShapeColor" => {
                    let v = value("PropertyColor").and_then(|v| v.parse().ok());
                    l.colour = l.colour.or(v.map(packed));
                }
                "Transparency" => {
                    let v = value("Integer").and_then(|v| v.parse::<f32>().ok());
                    l.clear = v.unwrap_or(0.0) / 100.0;
                }
                "DiffuseColor" => {
                    let b = file("ColorList").unwrap_or_default();
                    let all = b.get(4..).unwrap_or_default().chunks_exact(4);
                    l.faces = all.filter_map(|c| word(c, 0)).map(packed).collect();
                }
                // 1.0 以后：每种材料六个数，第二个是颜色，最后一个是透明的程度。
                "ShapeAppearance" => {
                    let b = file("MaterialList").unwrap_or_default();
                    let n = word(&b, 0).unwrap_or(0) as usize;
                    let one = |i: usize| word(&b, 4 + 24 * i + 4).map(packed);
                    if n > 0 && b.len() >= 4 + 24 * n {
                        l.colour = one(0);
                        l.clear = word(&b, 24).map_or(0.0, f32::from_bits).clamp(0.0, 1.0);
                        if n > 1 {
                            l.faces = (0..n).filter_map(one).collect();
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(n) = v.at("name") {
            all.insert(n.to_owned(), l);
        }
    }
    all
}

struct Reader<'a> {
    pack: &'a Package,
    all: HashMap<String, Object>,
    looks: HashMap<String, Look>,
    /// 读过的形状：里面有哪些、各放在哪里。
    known: HashMap<String, Vec<(usize, Place)>>,
    out: Model,
    away: usize,
}

/// `None`：不是 FreeCAD 的文档；里面的 `None`：读不出来。
pub fn read(b: &[u8]) -> Option<Option<Model>> {
    let pack = Package::open(b.to_vec())?;
    let doc = pack.xml("Document.xml")?;
    doc.kid("ObjectData")?;
    let props = doc.kid("Properties").into_iter();
    let title = props.flat_map(|p| p.all("Property"));
    let title = title.filter(|p| p.at("name") == Some("Label"));
    let title = title.filter_map(|p| p.kid("String")?.at("value")).next();
    let mut r = Reader {
        looks: looks(&pack),
        all: objects(&doc),
        pack: &pack,
        known: HashMap::new(),
        out: Model {
            title: title.filter(|t| !t.is_empty()).map(str::to_owned),
            system: Some(match doc.at("ProgramVersion") {
                Some(v) => format!("FreeCAD {v}"),
                None => "FreeCAD".to_owned(),
            }),
            ..Model::default()
        },
        away: 0,
    };
    // 装在别的里面的，由外面那个带着画。
    let inside: HashSet<String> = r.all.values().flat_map(|o| o.group.clone()).collect();
    // 没有存怎样显示的：只画没有被别的用到的。
    let used: HashSet<String> = r.all.values().flat_map(|o| o.uses.clone()).collect();
    let bare = r.looks.is_empty();
    let mut roots: Vec<String> = r
        .all
        .keys()
        .filter(|n| !inside.contains(*n))
        .cloned()
        .collect();
    roots.retain(|n| !bare || !used.contains(n));
    roots.sort();
    for n in roots {
        r.object(&n, &Place::SAME, None, 0);
    }
    let sheets = r.all.values().filter(|o| o.kind == "TechDraw::DrawPage");
    let sheets = sheets.count();
    if sheets > 0 {
        let told = tf!("{n} 张工程图纸未显示", n = sheets);
        r.out.notes.push(crate::partial::own(told));
    }
    if r.away > 0 {
        let told = tf!("{n} 个对象链接到其他文件，未显示", n = r.away);
        r.out.notes.push(crate::partial::own(told));
    }
    Some(Some(r.out))
}

impl Reader<'_> {
    /// `named`：从链接过来的，用链接的名字，也不管它自己显不显示。
    fn object(&mut self, name: &str, up: &Place, named: Option<&str>, depth: usize) {
        let Some(o) = self.all.get(name).filter(|_| depth < DEEPEST) else {
            return;
        };
        let look = self.looks.get(name);
        if named.is_none() && look.is_some_and(|l| l.shown == Some(false)) {
            return;
        }
        // 零件里的一步步做法和参考的坐标：画做好的那个就够了。
        let kind = o.kind.as_str();
        if kind.starts_with("App::Origin") || kind.starts_with("App::Line") {
            return;
        }
        let own = o.place.unwrap_or(Place::SAME);
        let there = up.after(&own);
        let label = if o.label.is_empty() { name } else { &o.label };
        let label = named.unwrap_or(label).to_owned();
        if o.away {
            self.away += 1;
            return;
        }
        if let Some(to) = o.link.clone() {
            // 被指着的那个自己的位置不算，用链接的。
            let back = self.all.get(&to).and_then(|o| o.place);
            let back = back.and_then(|p| occt::inverse(&p));
            let at = back.map_or(there, |b| there.after(&b));
            self.object(&to, &at, Some(&label), depth + 1);
            return;
        }
        let colour = look.and_then(|l| {
            let mut c = l.colour?;
            c[3] = 1.0 - l.clear;
            Some(c)
        });
        let faces: Vec<Colour> = look.map_or_else(Vec::new, |l| l.faces.clone());
        let clear = look.map_or(1.0, |l| 1.0 - l.clear);
        let group = o.group.clone();
        let is_body = kind == "PartDesign::Body";
        let mut drawn = false;
        if let Some(file) = o.shape.clone() {
            drawn = self.shape(&file, up, own, colour, &faces, clear, &label);
        } else if let Some(file) = o.mesh.clone() {
            drawn = self.mesh(&file, &there, colour, &label);
        }
        // 里面的是一步步怎么做的，外面已经是做好的样子。
        if is_body && drawn {
            return;
        }
        for k in group {
            self.object(&k, &there, None, depth + 1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shape(
        &mut self,
        file: &str,
        up: &Place,
        own: Place,
        colour: Option<Colour>,
        faces: &[Colour],
        clear: f32,
        label: &str,
    ) -> bool {
        // 每个面颜色不同的，不能和别的共用一份。
        if !self.known.contains_key(file) {
            let Some(b) = self.pack.read(file) else {
                return false;
            };
            // 空的形状，存出来就是空文件。
            if b.iter().all(u8::is_ascii_whitespace) {
                return false;
            }
            let Some(m) = occt::read(&b) else {
                self.out.missed += 1;
                return false;
            };
            self.out.missed += m.missed;
            let base = self.out.shapes.len();
            let uses = m.uses.iter().map(|u| (base + u.shape, u.place));
            self.known.insert(file.to_owned(), uses.collect());
            self.out.shapes.extend(m.shapes);
        }
        let parts = self.known[file].clone();
        let count: usize = parts.iter().map(|p| self.out.shapes[p.0].faces.len()).sum();
        if faces.len() > 1 && faces.len() == count {
            let mut next = faces.iter();
            for (i, _) in &parts {
                for f in &mut self.out.shapes[*i].faces {
                    f.1 = next.next().map(|c| [c[0], c[1], c[2], clear]);
                }
            }
        }
        // 形状里多半已经带着位置；没有带的，补上对象自己的。
        let moved = parts.iter().any(|p| !same(&p.1, &Place::SAME));
        let place = if moved { *up } else { up.after(&own) };
        for (shape, at) in &parts {
            self.out.uses.push(Use {
                shape: *shape,
                place: place.after(at),
                colour,
                name: Some(label.to_owned()),
            });
        }
        !parts.is_empty()
    }

    fn mesh(&mut self, file: &str, at: &Place, colour: Option<Colour>, label: &str) -> bool {
        let Some(p) = self.pack.read(file).and_then(|b| net(&b)) else {
            self.out.missed += 1;
            return false;
        };
        self.out.shapes.push(Shape {
            ready: vec![(p, None)],
            ..Shape::default()
        });
        self.out.uses.push(Use {
            shape: self.out.shapes.len() - 1,
            place: *at,
            colour,
            name: Some(label.to_owned()),
        });
        true
    }
}

fn same(a: &Place, b: &Place) -> bool {
    let all = |p: &Place| [p.m[0], p.m[1], p.m[2], p.t];
    let pairs = all(a)
        .into_iter()
        .flatten()
        .zip(all(b).into_iter().flatten());
    pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-9)
}

/// 三角网格（.bms）。
fn net(b: &[u8]) -> Option<Patch> {
    let word = |at: usize| <[u8; 4]>::try_from(b.get(at..at + 4)?).ok();
    // 开头的数反过来的，是另一种次序存的。
    let swap = match u32::from_le_bytes(word(0)?) {
        0xA0B0_C0D0 => false,
        0xD0C0_B0A0 => true,
        _ => return None,
    };
    let int = |at: usize| {
        let v = word(at)?;
        Some(if swap {
            u32::from_be_bytes(v)
        } else {
            u32::from_le_bytes(v)
        })
    };
    let at = 8 + 256;
    let (points, faces) = (int(at)? as usize, int(at + 4)? as usize);
    let from = at + 8;
    let end = points
        .checked_mul(12)?
        .checked_add(faces.checked_mul(24)?)?;
    if from.checked_add(end)? > b.len() {
        return None;
    }
    let mut p = Patch::default();
    for i in 0..points {
        let v = |k: usize| Some(f64::from(f32::from_bits(int(from + 12 * i + 4 * k)?)));
        p.at.push([v(0)?, v(1)?, v(2)?]);
    }
    let from = from + 12 * points;
    for i in 0..faces {
        let v = |k: usize| int(from + 24 * i + 4 * k).filter(|v| (*v as usize) < points);
        p.tri.push([v(0)?, v(1)?, v(2)?]);
    }
    // 棱角分明：每个三角形用自己的点。
    let at: Vec<P> = p.tri.iter().flatten().map(|i| p.at[*i as usize]).collect();
    let tri: Vec<[u32; 3]> = (0..faces as u32)
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    let normal = occt::smooth(&at, &tri);
    Some(Patch { at, normal, tri })
}
