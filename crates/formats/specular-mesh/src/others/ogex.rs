//! OpenGEX (`.ogex`), the Open Game Engine Exchange format: a text of nested structures with
//! typed lists of numbers (OpenDDL). Nodes with their transforms, meshes of triangles, quads,
//! lines and points, materials with colour and texture, skins, and animated transforms.

use std::collections::HashMap;

use super::{beside, dyed};
use crate::bones::MOST;
use crate::builder::{Affine, Builder};
use crate::motion::{Clip, Hold, Local, Motion, Skin, Track};
use crate::poly::{Attr, Poly, emit};
use crate::scenes::affine_rows;
use crate::soup::Skins;
use crate::{Limits, Mesh, Resolver, Result, Up, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    let d = d.strip_prefix(b"\xef\xbb\xbf").unwrap_or(d);
    let d = d.trim_ascii_start();
    let kind = d.strip_prefix(b"Metric").map(<[u8]>::trim_ascii_start);
    kind.is_some_and(|d| d.starts_with(b"(") || d.starts_with(b"%") || d.starts_with(b"$"))
}

/// The joints that pull at a vertex, and how much.
type Pulls = Vec<(u32, f32)>;

/// A structure with what stands in it.
#[derive(Default)]
struct Item<'a> {
    kind: &'a str,
    name: &'a str,
    props: Vec<(&'a str, String)>,
    kids: Vec<Item<'a>>,
    /// Of a list of numbers.
    numbers: Vec<f64>,
    /// Of a list of strings, references or types.
    words: Vec<String>,
}

impl<'a> Item<'a> {
    fn all(&self, kind: &'a str) -> impl Iterator<Item = &Item<'a>> {
        self.kids.iter().filter(move |k| k.kind == kind)
    }

    fn kid(&self, kind: &str) -> Option<&Item<'a>> {
        self.kids.iter().find(|k| k.kind == kind)
    }

    fn prop(&self, key: &str) -> Option<&str> {
        let own = self.props.iter().find(|p| p.0 == key)?;
        Some(&own.1)
    }

    fn index(&self, key: &str) -> usize {
        self.prop(key).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// The numbers of the first list in it.
    fn list(&self) -> &[f64] {
        let own = self.kids.iter().find(|k| !k.numbers.is_empty());
        own.map_or(&[], |k| &k.numbers)
    }

    fn word(&self) -> Option<&str> {
        let own = self.kids.iter().find(|k| !k.words.is_empty())?;
        own.words.first().map(|w| &**w)
    }

    fn text(&self, kind: &str) -> Option<&str> {
        self.kid(kind)?.word()
    }
}

struct Words<'a> {
    text: &'a str,
    deep: usize,
}

/// What numbers written as bits are.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Whole,
    Half,
    Float,
    Double,
    Text,
}

fn kind_of(name: &str) -> Option<Kind> {
    Some(match name {
        "bool" | "b" | "int8" | "int16" | "int32" | "int64" | "i8" | "i16" | "i32" | "i64"
        | "unsigned_int8" | "unsigned_int16" | "unsigned_int32" | "unsigned_int64" | "uint8"
        | "uint16" | "uint32" | "uint64" | "u8" | "u16" | "u32" | "u64" => Kind::Whole,
        "half" | "float16" | "h" | "f16" => Kind::Half,
        "float" | "float32" | "f" | "f32" => Kind::Float,
        "double" | "float64" | "d" | "f64" => Kind::Double,
        "string" | "ref" | "type" | "base64" | "s" | "r" | "t" | "z" => Kind::Text,
        _ => return None,
    })
}

fn half(v: u16) -> f64 {
    let (e, m) = (i32::from(v >> 10 & 31), f64::from(v & 1023));
    let own = match e {
        0 => m * 2f64.powi(-24),
        31 => 0.0,
        _ => (1.0 + m / 1024.0) * 2f64.powi(e - 15),
    };
    if v & 0x8000 != 0 { -own } else { own }
}

fn number(w: &str, kind: Kind) -> f64 {
    let (minus, own) = match w.strip_prefix('-') {
        Some(w) => (true, w),
        None => (false, w.strip_prefix('+').unwrap_or(w)),
    };
    let plain: String = own.chars().filter(|c| *c != '_').collect();
    let radix = |p: [&str; 2], r| {
        let own = plain.strip_prefix(p[0]).or(plain.strip_prefix(p[1]))?;
        u64::from_str_radix(own, r).ok()
    };
    let bits = radix(["0x", "0X"], 16)
        .or_else(|| radix(["0o", "0O"], 8))
        .or_else(|| radix(["0b", "0B"], 2));
    let v = match bits {
        Some(b) => match kind {
            Kind::Float => f64::from(f32::from_bits(b as u32)),
            Kind::Double => f64::from_bits(b),
            Kind::Half => half(b as u16),
            _ => b as f64,
        },
        None if plain == "true" => 1.0,
        None => plain.parse().unwrap_or(0.0),
    };
    let v = if v.is_finite() { v } else { 0.0 };
    if minus { -v } else { v }
}

impl<'a> Words<'a> {
    fn skip(&mut self) {
        loop {
            self.text = self.text.trim_start_matches(|c: char| c <= ' ');
            if let Some(t) = self.text.strip_prefix("//") {
                self.text = &t[t.find('\n').unwrap_or(t.len())..];
            } else if let Some(t) = self.text.strip_prefix("/*") {
                self.text = &t[t.find("*/").map_or(t.len(), |i| i + 2)..];
            } else {
                return;
            }
        }
    }

    fn mark(&mut self, c: char) -> bool {
        self.skip();
        let own = self.text.strip_prefix(c);
        self.text = own.unwrap_or(self.text);
        own.is_some()
    }

    fn word(&mut self) -> &'a str {
        self.skip();
        let end = |c: char| c <= ' ' || "{}()[],=\"/".contains(c);
        let n = self.text.find(end).unwrap_or(self.text.len());
        let (own, rest) = self.text.split_at(n);
        self.text = rest;
        own
    }

    /// Strings next to each other are one.
    fn string(&mut self) -> Option<String> {
        let mut out = String::new();
        let mut any = false;
        while self.mark('"') {
            any = true;
            let mut chars = self.text.char_indices();
            let mut end = self.text.len();
            while let Some((i, c)) = chars.next() {
                match c {
                    '"' => {
                        end = i + 1;
                        break;
                    }
                    '\\' => match chars.next().map(|c| c.1) {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some('x') => {
                            let two: String = chars.by_ref().take(2).map(|c| c.1).collect();
                            out.extend(u8::from_str_radix(&two, 16).ok().map(char::from));
                        }
                        Some('u') => {
                            let four: String = chars.by_ref().take(4).map(|c| c.1).collect();
                            out.extend(
                                u32::from_str_radix(&four, 16).ok().and_then(char::from_u32),
                            );
                        }
                        Some(c) => out.push(c),
                        None => {}
                    },
                    _ => out.push(c),
                }
            }
            self.text = &self.text[end..];
        }
        any.then_some(out)
    }

    /// What a list holds, with the lists in it.
    fn values(&mut self, kind: Kind, item: &mut Item<'a>) {
        let mut deep = 1;
        while deep > 0 {
            self.skip();
            if self.text.is_empty() {
                return;
            }
            if self.mark('}') {
                deep -= 1;
            } else if self.mark('{') {
                deep += 1;
            } else if self.mark(',') {
            } else if let Some(s) = self.string() {
                item.words.push(s);
            } else {
                let w = self.word();
                match kind {
                    _ if w.is_empty() => {
                        // Something that has no place here.
                        let mut c = self.text.chars();
                        c.next();
                        self.text = c.as_str();
                    }
                    Kind::Text => item.words.push(w.to_owned()),
                    _ => item.numbers.push(number(w, kind)),
                }
            }
        }
    }

    fn items(&mut self, out: &mut Vec<Item<'a>>) -> Result<()> {
        if self.deep > 64 {
            return bad("OpenGEX: too deep");
        }
        loop {
            self.skip();
            if self.text.is_empty() || self.mark('}') {
                return Ok(());
            }
            let kind = self.word();
            if kind.is_empty() {
                return bad("OpenGEX: a structure without a name");
            }
            let mut item = Item {
                kind,
                ..Item::default()
            };
            if self.mark('[') {
                self.word();
                self.mark(']');
                self.mark('*');
            }
            self.skip();
            if self.text.starts_with(['$', '%']) {
                item.name = self.word();
            }
            if self.mark('(') {
                while !self.mark(')') && !self.text.is_empty() {
                    let key = self.word();
                    let value = match self.mark('=') {
                        true => self.string().unwrap_or_else(|| self.word().to_owned()),
                        false => String::new(),
                    };
                    if key.is_empty() && !self.mark(',') {
                        return bad("OpenGEX: properties");
                    }
                    item.props.push((key, value));
                    self.mark(',');
                }
            }
            if !self.mark('{') {
                return bad("OpenGEX: a structure without braces");
            }
            match kind_of(kind) {
                Some(k) => self.values(k, &mut item),
                None => {
                    self.deep += 1;
                    self.items(&mut item.kids)?;
                    self.deep -= 1;
                }
            }
            out.push(item);
        }
    }
}

/// The transform of a `Transform`, `Translation`, `Rotation` or `Scale` with these numbers.
fn step(kind: &str, how: Option<&str>, v: &[f64], angle: f64) -> Option<Affine> {
    let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
    let axis = |k: &str| match k {
        "x" => Some(0),
        "y" => Some(1),
        "z" => Some(2),
        _ => None,
    };
    Some(match kind {
        "Transform" => {
            let m: &[f64; 16] = v.first_chunk()?;
            affine_rows(&m.map(|v| v as f32))
        }
        "Translation" => {
            let mut a = Affine::IDENTITY;
            match axis(how.unwrap_or("xyz")) {
                Some(k) => a.0[k][3] = at(0),
                None => (0..3).for_each(|k| a.0[k][3] = at(k)),
            }
            a
        }
        "Scale" => {
            let mut a = Affine::IDENTITY;
            match axis(how.unwrap_or("xyz")) {
                Some(k) => a.0[k][k] = at(0),
                None => (0..3).for_each(|k| a.0[k][k] = at(k)),
            }
            a
        }
        "Rotation" => {
            let r = match how.unwrap_or("axis") {
                "quaternion" => [at(0), at(1), at(2), at(3)],
                k => {
                    let (s, c) = (at(0) * angle / 2.0).sin_cos();
                    let mut n = [at(1), at(2), at(3)];
                    if let Some(k) = axis(k) {
                        n = [0.0; 3];
                        n[k] = 1.0;
                    }
                    let l = n.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);
                    [n[0] / l * s, n[1] / l * s, n[2] / l * s, c]
                }
            };
            let (t, s) = ([0.0; 3], [1.0; 3]);
            Local::Parts { t, r, s }.affine()
        }
        _ => return None,
    })
}

fn is_step(k: &Item<'_>) -> bool {
    matches!(k.kind, "Transform" | "Translation" | "Rotation" | "Scale")
}

/// The keys of a time or of a value, with what bends the way between them.
struct Curve<'a> {
    how: &'a str,
    /// Numbers in each key.
    wide: usize,
    keys: &'a [f64],
    before: &'a [f64],
    after: &'a [f64],
}

fn curve<'a>(track: &'a Item<'a>, kind: &str, count: Option<usize>) -> Option<Curve<'a>> {
    let own = track.kid(kind)?;
    let of = |name: Option<&str>| {
        let key = own.kids.iter().filter(|k| k.kind == "Key");
        let mut key = key.filter(|k| k.prop("kind").filter(|k| *k != "value") == name);
        key.next().map_or(&[][..], |k| k.list())
    };
    let keys = of(None);
    Some(Curve {
        how: own.prop("curve").unwrap_or("linear"),
        wide: count.map_or(1, |n| keys.len() / n.max(1)).max(1),
        keys,
        before: of(Some("-control")),
        after: of(Some("+control")),
    })
}

impl Curve<'_> {
    /// Number `c` of the value a part `s` of the way from key `i` to the next.
    fn at(&self, i: usize, s: f64, c: usize) -> f64 {
        let v = |l: &[f64], i: usize| l.get(i * self.wide + c).copied();
        let a = v(self.keys, i).unwrap_or(0.0);
        let Some(b) = v(self.keys, i + 1) else {
            return a;
        };
        match self.how {
            "constant" => a,
            "bezier" => {
                let (p, q) = (v(self.after, i), v(self.before, i + 1));
                let (p, q) = (p.unwrap_or(a), q.unwrap_or(b));
                let r = 1.0 - s;
                a * r * r * r + 3.0 * p * r * r * s + 3.0 * q * r * s * s + b * s * s * s
            }
            _ => a + (b - a) * s,
        }
    }
}

/// What a track says at a time.
fn told(time: &Curve<'_>, value: &Curve<'_>, at: f64) -> Vec<f64> {
    let n = time.keys.len();
    let i = time.keys.partition_point(|t| *t <= at);
    let (i, s) = match i {
        0 => (0, 0.0),
        i if i >= n => (n - 1, 0.0),
        i => {
            let (mut low, mut high) = (0.0, 1.0);
            let (a, b) = (time.keys[i - 1], time.keys[i]);
            let mut s = (at - a) / (b - a).max(1e-12);
            if time.how == "bezier" {
                for _ in 0..32 {
                    s = (low + high) / 2.0;
                    match time.at(i - 1, s, 0) < at {
                        true => low = s,
                        false => high = s,
                    }
                }
            }
            (i - 1, s)
        }
    };
    (0..value.wide).map(|c| value.at(i, s, c)).collect()
}

struct Reader<'a> {
    b: Builder,
    named: HashMap<&'a str, &'a Item<'a>>,
    looks: HashMap<&'a str, Option<u32>>,
    skins: Skins<'a>,
    /// What an angle of one is, and a time of one.
    angle: f64,
    time: f64,
    rig: Option<Motion>,
    /// Joints of the nodes.
    joints: HashMap<&'a str, u32>,
    clips: Vec<(usize, Vec<Track>)>,
    left: usize,
    /// Meshes to be made once all joints stand.
    meshes: Vec<(&'a Item<'a>, Affine, Option<u32>)>,
}

const NODES: [&str; 5] = [
    "Node",
    "GeometryNode",
    "BoneNode",
    "LightNode",
    "CameraNode",
];

fn holds(k: &Item<'_>, kind: &str) -> bool {
    k.kind == kind || k.kids.iter().any(|k| holds(k, kind))
}

pub(crate) fn read(bytes: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let text = crate::text::whole(bytes);
    let mut top = Vec::new();
    let mut words = Words {
        text: &text,
        deep: 0,
    };
    words.items(&mut top)?;
    let mut r = Reader {
        b: Builder::new(limits),
        named: HashMap::new(),
        looks: HashMap::new(),
        skins: Skins::new(resolver),
        angle: 1.0,
        time: 1.0,
        rig: None,
        joints: HashMap::new(),
        clips: Vec::new(),
        left: MOST,
        meshes: Vec::new(),
    };
    for k in &top {
        if k.kind == "Metric" {
            let v = k.list().first().copied().filter(|v| *v > 0.0);
            match k.prop("key") {
                Some("angle") => r.angle = v.unwrap_or(1.0),
                Some("time") => r.time = v.unwrap_or(1.0),
                Some("up") if k.word() == Some("y") => r.b.up = Up::Y,
                _ => {}
            }
        } else if !k.name.is_empty() {
            r.named.insert(k.name, k);
        }
    }
    let moving = (top.iter()).any(|k| holds(k, "Animation") || holds(k, "Skin"));
    r.rig = moving.then(Motion::default);
    for k in top.iter().filter(|k| NODES.contains(&k.kind)) {
        r.node(k, None, Affine::IDENTITY, 0)?;
    }
    for (n, at, joint) in std::mem::take(&mut r.meshes) {
        r.geometry(n, &at, joint)?;
    }
    if let Some(mut rig) = r.rig.take() {
        r.clips.sort_by_key(|c| c.0);
        let name = |i: usize| {
            let mut own = top.iter().filter(|k| k.kind == "Clip");
            let own = own.find(|k| k.index("index") == i);
            own.and_then(|k| k.text("Name")).unwrap_or_default()
        };
        for (i, tracks) in std::mem::take(&mut r.clips) {
            rig.clips.push(Clip::new(name(i), tracks));
        }
        r.b.animated = !rig.clips.is_empty();
        if let Some(held) = r.b.motion.take() {
            rig.pieces = held.pieces;
            r.b.motion = Some(rig);
        }
    }
    r.b.finish()
}

impl<'a> Reader<'a> {
    fn node(&mut self, n: &'a Item<'a>, up: Option<u32>, over: Affine, deep: usize) -> Result<()> {
        if deep > 60 {
            return bad("OpenGEX: too deep");
        }
        let mut own = Affine::IDENTITY;
        let mut object = Affine::IDENTITY;
        for k in n.kids.iter().filter(|k| is_step(k)) {
            let Some(s) = step(k.kind, k.prop("kind"), k.list(), self.angle) else {
                continue;
            };
            let to = match k.prop("object") {
                Some("true") => &mut object,
                _ => &mut own,
            };
            *to = to.then_after(&s);
        }
        let at = over.then_after(&own);
        let joint = self.rig.as_mut().map(|m| m.joint(up, Local::Whole(own)));
        if let Some(j) = joint {
            self.joints.insert(n.name, j);
            for a in n.all("Animation") {
                self.animate(n, a, j);
            }
        }
        if n.kind == "GeometryNode" && n.prop("visible") != Some("false") {
            self.meshes.push((n, at.then_after(&object), joint));
        }
        for k in n.kids.iter().filter(|k| NODES.contains(&k.kind)) {
            self.node(k, joint, at, deep + 1)?;
        }
        Ok(())
    }

    /// A node's whole transform while the parts of it that an animation names change.
    fn animate(&mut self, n: &'a Item<'a>, a: &'a Item<'a>, joint: u32) {
        let mut tracks = Vec::new();
        for t in a.all("Track") {
            let Some(target) = t.prop("target") else {
                continue;
            };
            let part = n.kids.iter().position(|k| is_step(k) && k.name == target);
            let time = curve(t, "Time", None);
            let count = time.as_ref().map(|t| t.keys.len()).filter(|n| *n > 0);
            let value = curve(t, "Value", count);
            match (part, time, value, count) {
                (Some(p), Some(t), Some(v), Some(_)) => tracks.push((p, t, v)),
                // How much of a shape a mesh takes.
                _ => self.b.note_once(crate::PARTLY),
            }
        }
        let end = (tracks.iter()).filter_map(|t| t.1.keys.last().copied());
        let end = end.fold(0.0, f64::max) * self.time;
        if tracks.is_empty() || end <= 0.0 {
            return;
        }
        let steps = ((end * 60.0).ceil() as usize).clamp(1, 20_000);
        if steps + 1 > self.left {
            self.b.note_once(crate::PARTLY);
            return;
        }
        self.left -= steps + 1;
        let rate = steps as f64 / end;
        let frame = |i: usize| {
            let at = i as f64 / rate / self.time;
            let mut own = Affine::IDENTITY;
            for (p, k) in n.kids.iter().enumerate() {
                if !is_step(k) || k.prop("object") == Some("true") {
                    continue;
                }
                let told = (tracks.iter().find(|t| t.0 == p)).map(|(_, t, v)| told(t, v, at));
                let v = told.as_deref().unwrap_or(k.list());
                if let Some(s) = step(k.kind, k.prop("kind"), v, self.angle) {
                    own = own.then_after(&s);
                }
            }
            let mut out = [0.0; 12];
            for (o, v) in out.iter_mut().zip(own.0.iter().flatten()) {
                *o = *v as f32;
            }
            out
        };
        let at: Vec<[f32; 12]> = (0..=steps).map(frame).collect();
        let clip = a.index("clip");
        let own = Track::Baked {
            joint,
            rate: rate as f32,
            at,
        };
        match self.clips.iter_mut().find(|c| c.0 == clip) {
            Some(c) => c.1.push(own),
            None => self.clips.push((clip, vec![own])),
        }
    }

    fn look(&mut self, name: &'a str) -> Option<u32> {
        if let Some(m) = self.looks.get(name) {
            return *m;
        }
        let made = self.named.get(name).map(|m| {
            let of = |kind: &str, what: &str| {
                let mut own = m.kids.iter().filter(|k| k.kind == kind);
                own.find(|k| k.prop("attrib") == Some(what))
            };
            let colour = of("Color", "diffuse").map(Item::list);
            let at = |l: &[f64], i: usize| l.get(i).map_or(0.6, |v| *v as f32);
            let c = colour.map_or([0.6; 3], |l| [at(l, 0), at(l, 1), at(l, 2)]);
            let alpha = of("Param", "opacity").and_then(|k| k.list().first().copied());
            let alpha = alpha.map_or(1.0, |a| a as f32);
            let file = of("Texture", "diffuse").and_then(Item::word).unwrap_or("");
            // A letter for the disk may stand before the path: `//C/textures/x.png`.
            let file = match file.strip_prefix("//") {
                Some(_) => file.rsplit('/').next().unwrap_or(file),
                None => beside(file),
            };
            let name = m.text("Name").unwrap_or_default();
            dyed(&mut self.b, &mut self.skins, name, (c, alpha), file)
        });
        self.looks.insert(name, made);
        made
    }

    fn geometry(&mut self, n: &'a Item<'a>, at: &Affine, joint: Option<u32>) -> Result<()> {
        let named = n.text("ObjectRef").and_then(|r| self.named.get(r).copied());
        let Some(object) = named else {
            return Ok(());
        };
        let mut looks: Vec<(usize, Option<u32>)> = Vec::new();
        for m in n.all("MaterialRef") {
            let of = m.kids.iter().flat_map(|k| &k.words).next();
            looks.push((m.index("index"), of.and_then(|w| self.look(w))));
        }
        let finest = object.all("Mesh").map(|m| m.index("lod")).min();
        for m in object
            .all("Mesh")
            .filter(|m| Some(m.index("lod")) == finest)
        {
            self.mesh(m, &looks, at, joint)?;
        }
        Ok(())
    }

    fn mesh(
        &mut self,
        m: &'a Item<'a>,
        looks: &[(usize, Option<u32>)],
        at: &Affine,
        joint: Option<u32>,
    ) -> Result<()> {
        let array = |name: &str| {
            let own = m.kids.iter().filter(|k| k.kind == "VertexArray");
            let mut own = own.filter(|k| k.index("morph") == 0);
            let own = own.find(|k| {
                let a = k.prop("attrib").unwrap_or("");
                a == name || a.strip_suffix("[0]") == Some(name)
            });
            own.map(Item::list)
        };
        let positions: Vec<[f32; 3]> = (array("position").unwrap_or_default().as_chunks::<3>().0)
            .iter()
            .map(|p| p.map(|v| v as f32))
            .collect();
        let normals: Vec<[f32; 3]> = (array("normal").unwrap_or_default().as_chunks::<3>().0)
            .iter()
            .map(|p| p.map(|v| v as f32))
            .collect();
        let uvs: Vec<[f32; 2]> = (array("texcoord").unwrap_or_default().as_chunks::<2>().0)
            .iter()
            .map(|p| [p[0] as f32, 1.0 - p[1] as f32])
            .collect();
        let colors: Vec<[u8; 4]> = {
            let own = array("color").unwrap_or_default();
            let wide = own.len().checked_div(positions.len()).unwrap_or(0);
            let of = |p: &[f64]| {
                let c = |k: usize| p.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
                [0, 1, 2, 3].map(|k| (c(k) * 255.0).round() as u8)
            };
            match wide {
                3 | 4 => own.chunks(wide).map(of).collect(),
                _ => Vec::new(),
            }
        };
        let skin = m.kid("Skin").and_then(|s| self.skin(s, positions.len()));
        if (m.kids.iter()).any(|k| k.kind == "VertexArray" && k.index("morph") > 0) {
            self.b.note_once(crate::PARTLY);
        }
        let kind = m.prop("primitive").unwrap_or("triangles");
        let mut lists: Vec<(usize, Vec<u32>)> = (m.all("IndexArray"))
            .map(|i| {
                let own = i.list().iter().map(|v| *v as u32).collect();
                (i.index("material"), own)
            })
            .collect();
        if lists.is_empty() {
            lists.push((0, (0..positions.len() as u32).collect()));
        }
        for (part, list) in lists {
            let look = looks.iter().find(|l| l.0 == part).and_then(|l| l.1);
            let (n, indices) = match kind {
                "quads" => (4, list),
                "triangle_strip" => {
                    let own = list.windows(3).enumerate();
                    let turn = |(i, w): (usize, &[u32])| match i % 2 {
                        0 => [w[0], w[1], w[2]],
                        _ => [w[1], w[0], w[2]],
                    };
                    (3, own.flat_map(turn).collect())
                }
                "triangle_fan" => {
                    let own = list.get(1..).unwrap_or_default().windows(2);
                    (3, own.flat_map(|w| [list[0], w[0], w[1]]).collect())
                }
                "points" | "lines" | "line_strip" | "line_loop" => {
                    self.strokes(kind, &positions, &colors, &list, look, at);
                    continue;
                }
                _ => (3, list),
            };
            let counts = vec![n as u32; indices.len() / n];
            let mut p = Poly::new(&positions, &counts, &indices);
            let whole = |l: usize| l == positions.len();
            if whole(normals.len()) {
                p.normals = Attr::Vertex(&normals);
            }
            if whole(uvs.len()) {
                p.uvs = Attr::Vertex(&uvs);
            }
            if whole(colors.len()) {
                p.colors = Attr::Vertex(&colors);
            }
            p.material = look;
            let Some(joint) = joint else {
                emit(&mut self.b, &p, at)?;
                continue;
            };
            let first = self.b.vertex_count();
            self.b.own = Some(Default::default());
            emit(&mut self.b, &p, at)?;
            let none = (&[][..], Vec::new());
            let b = &mut self.b;
            b.hold(first, &positions, joint, none, |from| match &skin {
                Some((skin, links)) => {
                    let of = |v: &u32| links.get(*v as usize).cloned().unwrap_or_default();
                    Hold::skin(*skin, from.iter().map(of))
                }
                None => Hold::Joint(joint),
            });
        }
        Ok(())
    }

    fn strokes(
        &mut self,
        kind: &str,
        positions: &[[f32; 3]],
        colors: &[[u8; 4]],
        list: &[u32],
        look: Option<u32>,
        at: &Affine,
    ) {
        let own: Vec<[f32; 3]> = positions
            .iter()
            .map(|p| self.b.near.place(at.exact(p.map(f64::from))))
            .collect();
        let look = look.and_then(|m| self.b.materials.get(m as usize));
        let base = look.map_or(crate::strokes::PLAIN, |m| m.base_color);
        let colors = (colors.len() == own.len()).then_some(colors);
        let s = &mut self.b.strokes;
        match kind {
            "points" => {
                let own = list.iter().filter_map(|i| own.get(*i as usize).copied());
                s.dots(own.collect(), Vec::new(), base);
            }
            "lines" => {
                for pair in list.chunks(2) {
                    s.indexed(pair, &own, colors, base);
                }
            }
            _ => {
                let mut list = list.to_vec();
                if kind == "line_loop" {
                    list.extend(list.first().copied());
                }
                s.indexed(&list, &own, colors, base);
            }
        }
    }

    /// The skin of a mesh, and which of its joints pull at each vertex.
    fn skin(&mut self, s: &'a Item<'a>, count: usize) -> Option<(u32, Vec<Pulls>)> {
        let place = |k: &Item<'_>| step("Transform", None, k.list(), 1.0);
        let whole = s
            .kid("Transform")
            .and_then(place)
            .unwrap_or(Affine::IDENTITY);
        let bones = s.kid("Skeleton")?;
        let refs = bones.kid("BoneRefArray")?.kids.first()?;
        let binds = bones.kid("Transform")?.list().as_chunks::<16>().0;
        let mut skin = Skin::default();
        for (i, r) in refs.words.iter().enumerate() {
            let back = binds
                .get(i)
                .and_then(|m| affine_rows(&m.map(|v| v as f32)).inverse());
            skin.joints
                .push(self.joints.get(&**r).copied().unwrap_or(0));
            let back = back.unwrap_or(Affine::IDENTITY);
            skin.inverse.push(back.then_after(&whole));
        }
        let most = skin.joints.len() as u32;
        let list = |k: &str| s.kid(k).map(Item::list);
        let counts = list("BoneCountArray")?;
        let mut each = list("BoneIndexArray")?.iter().zip(list("BoneWeightArray")?);
        let mut links = Vec::with_capacity(count);
        for n in counts.iter().take(count) {
            let own = each.by_ref().take((*n as usize).min(1024));
            let own = own.map(|(j, w)| (*j as u32, *w as f32));
            links.push(own.filter(|l| l.0 < most).collect());
        }
        let rig = self.rig.as_mut()?;
        rig.skins.push(skin);
        Some((rig.skins.len() as u32 - 1, links))
    }
}
