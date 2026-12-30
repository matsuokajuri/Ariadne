//! SVGA：直播间礼物常用的动画。每个元素是一张图片或者几个形状，每一帧都写着在哪里、多透明。
//! 换成 Lottie 的写法交给上游播放：位置照每一帧的原样一格一格跳，不做中间过渡。
//!
//! 新的一整个用 zlib 压缩，里面是 protobuf；旧的是一个 ZIP，里面是 JSON 或者同样的 protobuf。

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;

use ariadne_lang::t;
use base64::Engine as _;
use serde_json::{Value, json};
use specular_core::Source;
use specular_decode::{Format, Result, Session};
use specular_drawpage::kurbo::{BezPath, PathEl, Point};

use crate::office::records::orc::{Item, Proto};
use crate::office::xml::Package;
use crate::remarks;

const MOST: u64 = 256 << 20;

/// 先横着乘 `[a, b]`，再竖着乘 `[c, d]`，最后挪 `[tx, ty]`。
type Matrix = [f64; 6];
const PLAIN: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

#[derive(Clone, Debug, Default, PartialEq)]
struct Style {
    fill: Option<[f64; 4]>,
    line: Option<[f64; 4]>,
    width: f64,
    /// 线头、拐角：Lottie 的写法，从 1 数起。
    cap: u8,
    join: u8,
    dash: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
enum Figure {
    Path(String),
    /// 左、上、宽、高、圆角。
    Rect([f64; 5]),
    /// 圆心、两个半径。
    Ellipse([f64; 4]),
    /// 和前一帧一样。
    Same,
}

#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    figure: Figure,
    style: Style,
    turn: Matrix,
}

#[derive(Clone, Debug)]
struct Frame {
    alpha: f64,
    /// 左、上、宽、高。
    place: [f64; 4],
    turn: Matrix,
    clip: String,
    shapes: Vec<Drawn>,
}

impl Default for Frame {
    fn default() -> Frame {
        Frame {
            alpha: 0.0,
            place: [0.0; 4],
            turn: PLAIN,
            clip: String::new(),
            shapes: Vec::new(),
        }
    }
}

#[derive(Debug, Default)]
struct Sprite {
    /// 用哪张图片。
    key: String,
    /// 只露出另一个元素盖住的地方。
    matte: String,
    frames: Vec<Frame>,
}

#[derive(Debug, Default)]
struct Movie {
    size: [f64; 2],
    rate: f64,
    frames: usize,
    images: HashMap<String, Vec<u8>>,
    sprites: Vec<Sprite>,
    sounds: usize,
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let movie = read(source.bytes()).ok_or_else(crate::broken)?;
    let mut told = Vec::new();
    if movie.sounds > 0 {
        told.push(t!("动画中的声音暂不支持播放").to_owned());
    }
    let own = movie.lottie().to_string().into_bytes();
    let own = Arc::new(Source::from_vec(source.path().with_extension("json"), own));
    remarks::put(&own, told);
    crate::registry().open_as(own, Format::Lottie)
}

fn read(b: &[u8]) -> Option<Movie> {
    let movie = if b.starts_with(b"PK") {
        packed(b)?
    } else {
        let mut own = Vec::new();
        let all = flate2::read::ZlibDecoder::new(b);
        all.take(MOST).read_to_end(&mut own).ok()?;
        binary(&own, &HashMap::new())?
    };
    let [w, h] = movie.size;
    let sound = w >= 1.0 && h >= 1.0 && w <= 16384.0 && h <= 16384.0;
    (sound && movie.rate > 0.0 && movie.frames > 0 && !movie.sprites.is_empty()).then_some(movie)
}

/// 旧的写法：说明和图片各是压缩包里的一个文件。
fn packed(b: &[u8]) -> Option<Movie> {
    let pack = Package::open(b.to_vec())?;
    let names: Vec<&str> = pack.names().collect();
    let files = names
        .iter()
        .filter_map(|n| {
            let short = n.rsplit('/').next()?;
            let short = short.strip_suffix(".png").unwrap_or(short);
            Some((short.to_owned(), pack.read(n)?))
        })
        .collect();
    if let Some(own) = pack.read("movie.binary") {
        return binary(&own, &files);
    }
    let v: Value = serde_json::from_slice(&pack.read("movie.spec")?).ok()?;
    written(&v, files)
}

fn float(i: Item<'_>) -> f64 {
    match i {
        Item::Bytes(b) => b
            .first_chunk()
            .map_or(0.0, |b| f64::from(f32::from_le_bytes(*b))),
        Item::Int(v) => v as f64,
    }
}

fn whole(i: Item<'_>) -> usize {
    match i {
        Item::Int(v) => usize::try_from(v).unwrap_or(0),
        Item::Bytes(_) => 0,
    }
}

fn text(i: Item<'_>) -> String {
    match i {
        Item::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
        Item::Int(_) => String::new(),
    }
}

fn inner(i: Item<'_>) -> Proto<'_> {
    match i {
        Item::Bytes(b) => Proto(b),
        Item::Int(_) => Proto(&[]),
    }
}

/// 从 1 数起的几个小数；没写的是零。
fn floats<const N: usize>(i: Item<'_>) -> [f64; N] {
    let mut own = [0.0; N];
    for (n, v) in inner(i) {
        if let Some(to) = usize::try_from(n).ok().and_then(|n| own.get_mut(n - 1)) {
            *to = float(v);
        }
    }
    own
}

fn binary(b: &[u8], files: &HashMap<String, Vec<u8>>) -> Option<Movie> {
    let mut m = Movie::default();
    for (n, v) in Proto(b) {
        match n {
            2 => {
                for (n, v) in inner(v) {
                    match n {
                        1 => m.size[0] = float(v),
                        2 => m.size[1] = float(v),
                        3 => m.rate = whole(v) as f64,
                        4 => m.frames = whole(v),
                        _ => {}
                    }
                }
            }
            3 => {
                let (mut key, mut own) = (String::new(), &[][..]);
                for (n, v) in inner(v) {
                    match (n, v) {
                        (1, v) => key = text(v),
                        (2, Item::Bytes(b)) => own = b,
                        _ => {}
                    }
                }
                // 旧的只写着文件名。
                let named = std::str::from_utf8(own).ok().and_then(|n| files.get(n));
                m.images
                    .insert(key, named.map_or_else(|| own.to_vec(), Vec::clone));
            }
            4 => {
                let mut s = Sprite::default();
                for (n, v) in inner(v) {
                    match n {
                        1 => s.key = text(v),
                        2 => s.frames.push(frame(v)),
                        3 => s.matte = text(v),
                        _ => {}
                    }
                }
                m.sprites.push(s);
            }
            5 => m.sounds += 1,
            _ => {}
        }
    }
    Some(m)
}

fn frame(i: Item<'_>) -> Frame {
    let mut f = Frame::default();
    for (n, v) in inner(i) {
        match n {
            1 => f.alpha = float(v),
            2 => f.place = floats(v),
            3 => f.turn = floats(v),
            4 => f.clip = text(v),
            5 => f.shapes.push(drawn(v)),
            _ => {}
        }
    }
    f
}

fn drawn(i: Item<'_>) -> Drawn {
    let mut kind = 0;
    let mut own = Drawn {
        figure: Figure::Path(String::new()),
        style: Style::default(),
        turn: PLAIN,
    };
    for (n, v) in inner(i) {
        match n {
            1 => kind = whole(v),
            2 => {
                let d = inner(v).find(|i| i.0 == 1);
                own.figure = Figure::Path(d.map(|d| text(d.1)).unwrap_or_default());
            }
            3 => own.figure = Figure::Rect(floats(v)),
            4 => own.figure = Figure::Ellipse(floats(v)),
            10 => {
                let s = &mut own.style;
                for (n, v) in inner(v) {
                    match n {
                        1 => s.fill = Some(floats(v)),
                        2 => s.line = Some(floats(v)),
                        3 => s.width = float(v),
                        4 => s.cap = whole(v).min(2) as u8,
                        5 => s.join = whole(v).min(2) as u8,
                        7..=9 => s.dash[n as usize - 7] = float(v),
                        _ => {}
                    }
                }
                s.cap += 1;
                s.join += 1;
            }
            11 => own.turn = floats(v),
            _ => {}
        }
    }
    if kind == 3 {
        own.figure = Figure::Same;
    }
    own
}

fn number(v: &Value, name: &str) -> f64 {
    v.get(name).and_then(Value::as_f64).unwrap_or(0.0)
}

fn matrix(v: Option<&Value>) -> Matrix {
    v.filter(|v| v.is_object()).map_or(PLAIN, |v| {
        ["a", "b", "c", "d", "tx", "ty"].map(|k| number(v, k))
    })
}

/// 用 JSON 写的。
fn written(v: &Value, images: HashMap<String, Vec<u8>>) -> Option<Movie> {
    let movie = v.get("movie")?;
    let view = movie.get("viewBox")?;
    let mut m = Movie {
        size: [number(view, "width"), number(view, "height")],
        rate: number(movie, "fps"),
        frames: number(movie, "frames") as usize,
        ..Movie::default()
    };
    for (key, file) in v.get("images").and_then(Value::as_object)? {
        let file = file.as_str().unwrap_or(key);
        if let Some(own) = images.get(file).or_else(|| images.get(key)) {
            m.images.insert(key.clone(), own.clone());
        }
    }
    let word = |v: &Value, name: &str| {
        let own = v.get(name).and_then(Value::as_str);
        own.unwrap_or_default().to_owned()
    };
    let list = |v: &Value, name: &str| -> Vec<Value> {
        let own = v.get(name).and_then(Value::as_array);
        own.cloned().unwrap_or_default()
    };
    for s in list(v, "sprites") {
        let frames = list(&s, "frames");
        m.sprites.push(Sprite {
            key: word(&s, "imageKey"),
            matte: word(&s, "matteKey"),
            frames: frames
                .iter()
                .map(|f| Frame {
                    alpha: number(f, "alpha"),
                    place: f.get("layout").map_or([0.0; 4], |l| {
                        ["x", "y", "width", "height"].map(|k| number(l, k))
                    }),
                    turn: matrix(f.get("transform")),
                    clip: word(f, "clipPath"),
                    shapes: list(f, "shapes").iter().map(shape).collect(),
                })
                .collect(),
        });
    }
    m.sounds = list(v, "audios").len();
    Some(m)
}

fn shape(v: &Value) -> Drawn {
    let none = Value::Null;
    let args = v.get("args").unwrap_or(&none);
    let style = v.get("styles").unwrap_or(&none);
    let get = |k: &str| number(args, k);
    let colour = |k: &str| {
        let own = style.get(k)?.as_array()?;
        let at = |i: usize| own.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        Some([at(0), at(1), at(2), at(3)])
    };
    let one_of = |k: &str, all: [&str; 3]| {
        let own = style.get(k).and_then(Value::as_str).unwrap_or_default();
        all.iter().position(|a| *a == own).unwrap_or(0) as u8 + 1
    };
    let dash = |i: usize| {
        let own = style.get("lineDash").and_then(|d| d.get(i));
        own.and_then(Value::as_f64).unwrap_or(0.0)
    };
    let figure = match v.get("type").and_then(Value::as_str).unwrap_or_default() {
        "rect" => Figure::Rect(["x", "y", "width", "height", "cornerRadius"].map(get)),
        "ellipse" => Figure::Ellipse(["x", "y", "radiusX", "radiusY"].map(get)),
        "keep" => Figure::Same,
        _ => {
            let d = args.get("d").and_then(Value::as_str);
            Figure::Path(d.unwrap_or_default().to_owned())
        }
    };
    Drawn {
        figure,
        style: Style {
            fill: colour("fill"),
            line: colour("stroke"),
            width: number(style, "strokeWidth"),
            cap: one_of("lineCap", ["butt", "round", "square"]),
            join: one_of("lineJoin", ["miter", "round", "bevel"]),
            dash: [dash(0), dash(1), dash(2)],
        },
        turn: matrix(v.get("transform")),
    }
}

/// 拆成位置、大小（百分数）、转了几度、斜了几度。
fn taken_apart([a, b, c, d, x, y]: Matrix) -> ([f64; 2], [f64; 2], f64, f64) {
    let wide = a.hypot(b);
    if wide < 1e-9 {
        // 横着压没了的，只剩一条线。
        return ([x, y], [0.0, c.hypot(d) * 100.0], 0.0, 0.0);
    }
    let (cos, sin) = (a / wide, b / wide);
    let high = cos * d - sin * c;
    let lean = cos * c + sin * d;
    let skew = if high.abs() < 1e-9 {
        0.0
    } else {
        -(lean / high).atan()
    };
    (
        [x, y],
        [wide * 100.0, high * 100.0],
        sin.atan2(cos).to_degrees(),
        skew.to_degrees(),
    )
}

/// 一格一格跳的值；从头到尾不变的只写一次。
fn stepped(from: usize, all: &[Vec<f64>]) -> Value {
    let mut keys: Vec<Value> = Vec::new();
    for (i, v) in all.iter().enumerate() {
        if i == 0 || all[i - 1] != *v {
            keys.push(json!({"t": from + i, "s": v, "h": 1}));
        }
    }
    if keys.len() < 2 {
        return json!({"a": 0, "k": all.first()});
    }
    json!({"a": 1, "k": keys})
}

fn still(m: Matrix) -> Value {
    let (p, s, r, sk) = taken_apart(m);
    json!({"ty": "tr", "p": {"a": 0, "k": p}, "s": {"a": 0, "k": s}, "r": {"a": 0, "k": r},
        "sk": {"a": 0, "k": sk}, "sa": {"a": 0, "k": 0}, "a": {"a": 0, "k": [0, 0]},
        "o": {"a": 0, "k": 100}})
}

/// 每一段一条线；`k` 是横竖各放大多少。
fn paths(d: &str, k: [f64; 2]) -> Vec<Value> {
    let Ok(path) = BezPath::from_svg(d) else {
        return Vec::new();
    };
    let at = |p: Point| [p.x * k[0], p.y * k[1]];
    let less = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
    let mut out = Vec::new();
    // 点、进来的方向、出去的方向。
    let (mut v, mut i, mut o) = (Vec::new(), Vec::new(), Vec::new());
    let mut end = |v: &mut Vec<[f64; 2]>, i: &mut Vec<_>, o: &mut Vec<_>, closed: bool| {
        if v.len() > 1 {
            out.push(json!({"c": closed, "v": v, "i": i, "o": o}));
        }
        v.clear();
        i.clear();
        o.clear();
    };
    let mut last = [0.0; 2];
    for e in path.elements() {
        // 两个控制点和终点。
        let (a, b, p) = match *e {
            PathEl::MoveTo(p) => {
                end(&mut v, &mut i, &mut o, false);
                last = at(p);
                v.push(last);
                i.push([0.0; 2]);
                o.push([0.0; 2]);
                continue;
            }
            PathEl::LineTo(p) => (last, at(p), at(p)),
            PathEl::QuadTo(c, p) => {
                let (c, p) = (at(c), at(p));
                let near = |q: [f64; 2]| [0, 1].map(|k| q[k] + (c[k] - q[k]) * 2.0 / 3.0);
                (near(last), near(p), p)
            }
            PathEl::CurveTo(a, b, p) => (at(a), at(b), at(p)),
            PathEl::ClosePath => {
                let first = v.first().copied();
                end(&mut v, &mut i, &mut o, true);
                // 接着画的从起点开始。
                if let Some(p) = first {
                    v.push(p);
                    i.push([0.0; 2]);
                    o.push([0.0; 2]);
                    last = p;
                }
                continue;
            }
        };
        if let Some(o) = o.last_mut() {
            *o = less(a, last);
        }
        v.push(p);
        i.push(less(b, p));
        o.push([0.0; 2]);
        last = p;
    }
    end(&mut v, &mut i, &mut o, false);
    out
}

/// 颜色和多不透明；有的把颜色写到 255。
fn ink(c: [f64; 4]) -> (Value, f64) {
    let k = if c[..3].iter().any(|v| *v > 1.0) {
        255.0
    } else {
        1.0
    };
    (
        json!({"a": 0, "k": [c[0] / k, c[1] / k, c[2] / k, 1.0]}),
        c[3].clamp(0.0, 1.0) * 100.0,
    )
}

fn group(s: &Drawn) -> Option<Value> {
    let mut items = match &s.figure {
        Figure::Path(d) => paths(d, [1.0; 2])
            .into_iter()
            .map(|p| json!({"ty": "sh", "ks": {"a": 0, "k": p}}))
            .collect(),
        Figure::Rect([x, y, w, h, r]) => vec![json!({"ty": "rc",
            "p": {"a": 0, "k": [x + w / 2.0, y + h / 2.0]}, "s": {"a": 0, "k": [w, h]},
            "r": {"a": 0, "k": r}})],
        Figure::Ellipse([x, y, a, b]) => vec![json!({"ty": "el",
            "p": {"a": 0, "k": [x, y]}, "s": {"a": 0, "k": [a * 2.0, b * 2.0]}})],
        Figure::Same => return None,
    };
    if let Some(c) = s.style.line
        && s.style.width > 0.0
    {
        let (c, o) = ink(c);
        let [on, off, skip] = s.style.dash;
        let dash = if on > 0.0 || off > 0.0 {
            json!([{"n": "d", "v": {"k": on.max(0.1)}}, {"n": "g", "v": {"k": off}},
                {"n": "o", "v": {"k": skip}}])
        } else {
            json!([])
        };
        items.push(json!({"ty": "st", "c": c, "o": {"a": 0, "k": o},
            "w": {"a": 0, "k": s.style.width}, "lc": s.style.cap.max(1),
            "lj": s.style.join.max(1), "d": dash}));
    }
    if let Some(c) = s.style.fill {
        let (c, o) = ink(c);
        items.push(json!({"ty": "fl", "c": c, "o": {"a": 0, "k": o}, "r": 1}));
    }
    items.push(still(s.turn));
    Some(json!({"ty": "gr", "it": items}))
}

/// 遮住别人的那种元素，名字后面跟着这个；图片的名字没有。
const MATTE: &str = ".matte";

impl Movie {
    fn lottie(&self) -> Value {
        let mut sizes = HashMap::new();
        let mut assets = Vec::new();
        for (key, own) in &self.images {
            let source = Source::from_vec("a.png", own.clone());
            // 声音也放在图片里。
            let Ok(s) = crate::registry().open(Arc::new(source)) else {
                continue;
            };
            let i = s.info();
            sizes.insert(&**key, [f64::from(i.width), f64::from(i.height)]);
            let data = base64::engine::general_purpose::STANDARD.encode(own);
            assets.push(
                json!({"id": key, "w": i.width, "h": i.height, "u": "", "e": 1,
                "p": format!("data:image/png;base64,{data}")}),
            );
        }
        let mut mattes = Vec::new();
        for s in self.sprites.iter().filter(|s| !s.matte.is_empty()) {
            if !mattes.contains(&&*s.matte) {
                mattes.push(&*s.matte);
            }
        }
        for name in &mattes {
            if let Some(s) = self.sprites.iter().find(|s| s.key == *name) {
                let layers = self.layers(s, &sizes);
                assets.push(json!({"id": format!("matte:{name}"), "layers": layers}));
            }
        }
        let mut layers = Vec::new();
        // 后面的盖住前面的；Lottie 正好反过来。
        for s in self.sprites.iter().rev() {
            if s.key.ends_with(MATTE) || mattes.contains(&&*s.key) {
                continue;
            }
            for mut l in self.layers(s, &sizes) {
                if !s.matte.is_empty() {
                    l["tt"] = json!(1);
                    layers.push(
                        json!({"ty": 0, "td": 1, "refId": format!("matte:{}", s.matte),
                        "w": self.size[0], "h": self.size[1], "ip": 0, "op": self.frames, "st": 0,
                        "ks": {}}),
                    );
                }
                layers.push(l);
            }
        }
        json!({"v": "5.7.0", "fr": self.rate, "ip": 0, "op": self.frames,
            "w": self.size[0], "h": self.size[1], "nm": "", "ddd": 0,
            "assets": assets, "layers": layers})
    }

    /// 一个元素：露面的每一段是一层，形状或者裁的地方变了就另起一层。
    fn layers(&self, s: &Sprite, sizes: &HashMap<&str, [f64; 2]>) -> Vec<Value> {
        let key = s.key.strip_suffix(MATTE).unwrap_or(&s.key);
        let image = sizes.get(key).copied();
        // 照抄前一帧形状的，找到写了的那一帧。
        let mut held = 0;
        let mut from = Vec::with_capacity(s.frames.len());
        for (i, f) in s.frames.iter().enumerate() {
            if !f.shapes.iter().any(|s| s.figure == Figure::Same) {
                held = i;
            }
            from.push(held);
        }
        let count = s.frames.len().min(self.frames);
        let shown = |i: usize| s.frames[i].alpha > 0.0;
        let mut out = Vec::new();
        let mut a = 0;
        while a < count {
            if !shown(a) {
                a += 1;
                continue;
            }
            let mut b = a + 1;
            while b < count && shown(b) {
                let (x, y) = (&s.frames[a], &s.frames[b]);
                let shapes = |i: usize| &s.frames[from[i]].shapes;
                if x.clip != y.clip || (from[a] != from[b] && shapes(a) != shapes(b)) {
                    break;
                }
                b += 1;
            }
            let shapes = &s.frames[from[a]].shapes;
            // 形状画在图片上面。
            let groups: Vec<Value> = shapes.iter().rev().filter_map(group).collect();
            if !groups.is_empty() {
                let mut l = self.layer(s, a..b, [1.0; 2]);
                l["ty"] = json!(4);
                l["shapes"] = json!(groups);
                out.push(l);
            }
            if let Some(size) = image {
                let mut l = self.layer(s, a..b, size);
                l["ty"] = json!(2);
                l["refId"] = json!(key);
                out.push(l);
            }
            a = b;
        }
        out
    }

    /// `size` 是里面的东西原来多大，要撑满写明的宽高。
    fn layer(&self, s: &Sprite, r: std::ops::Range<usize>, size: [f64; 2]) -> Value {
        let own = &s.frames[r.clone()];
        let shape = size == [1.0; 2];
        let grow = |f: &Frame| {
            [0, 1].map(|k| match f.place[2 + k] {
                v if v > 0.0 && !shape => v / size[k].max(1.0),
                _ => 1.0,
            })
        };
        let (mut at, mut big, mut turn, mut skew, mut clear) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for f in own {
            let [a, b, c, d, tx, ty] = f.turn;
            let [x, y, ..] = f.place;
            let [kx, ky] = grow(f);
            let m = [
                a * kx,
                b * kx,
                c * ky,
                d * ky,
                a * x + c * y + tx,
                b * x + d * y + ty,
            ];
            let (p, s, r, k) = taken_apart(m);
            at.push(p.to_vec());
            big.push(s.to_vec());
            turn.push(vec![r]);
            skew.push(vec![k]);
            clear.push(vec![f.alpha.clamp(0.0, 1.0) * 100.0]);
        }
        let mut l = json!({"ip": r.start, "op": r.end, "st": 0, "sr": 1, "ks": {
            "p": stepped(r.start, &at), "s": stepped(r.start, &big), "r": stepped(r.start, &turn),
            "sk": stepped(r.start, &skew), "sa": {"a": 0, "k": 0}, "a": {"a": 0, "k": [0, 0]},
            "o": stepped(r.start, &clear)}});
        let first = &own[0];
        if !first.clip.is_empty() {
            let back = grow(first).map(|k| 1.0 / k);
            let masks: Vec<Value> = paths(&first.clip, back)
                .into_iter()
                .map(|p| json!({"mode": "a", "inv": false, "pt": {"a": 0, "k": p}, "o": {"a": 0, "k": 100}}))
                .collect();
            if !masks.is_empty() {
                l["masksProperties"] = json!(masks);
            }
        }
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// protobuf 的一项。
    fn part(n: u8, b: &[u8]) -> Vec<u8> {
        let mut own = vec![n << 3 | 2];
        let mut size = b.len();
        while size > 127 {
            own.push(size as u8 | 0x80);
            size >>= 7;
        }
        own.push(size as u8);
        own.extend(b);
        own
    }

    fn floats(all: &[f32]) -> Vec<u8> {
        let all = all.iter().enumerate();
        all.flat_map(|(i, v)| {
            let mut own = vec![(i as u8 + 1) << 3 | 5];
            own.extend(v.to_le_bytes());
            own
        })
        .collect()
    }

    fn red() -> Vec<u8> {
        let mut own = Vec::new();
        let mut e = png::Encoder::new(&mut own, 4, 4);
        e.set_color(png::ColorType::Rgba);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[255, 0, 0, 255].repeat(16)).unwrap();
        w.finish().unwrap();
        own
    }

    fn movie() -> Vec<u8> {
        let mut own = part(1, b"2.0.0");
        let mut params = floats(&[100.0, 80.0]);
        params.extend([3 << 3, 10, 4 << 3, 3]);
        own.extend(part(2, &params));
        own.extend(part(3, &[part(1, b"a"), part(2, &red())].concat()));
        let frame = |alpha: f32, turn: [f32; 6], more: &[u8]| {
            let mut own = floats(&[alpha]);
            own.extend(part(2, &floats(&[0.0, 0.0, 20.0, 20.0])));
            own.extend(part(3, &floats(&turn)));
            own.extend(more);
            part(2, &own)
        };
        // 一张图：第一帧在左上角，第二帧转了九十度挪到中间、只露左边一半，第三帧看不见。
        let mut s = part(1, b"a");
        s.extend(frame(1.0, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &[]));
        let clip = part(4, b"M0 0 L10 0 L10 20 L0 20 Z");
        s.extend(frame(1.0, [0.0, 1.0, -1.0, 0.0, 60.0, 40.0], &clip));
        s.extend(frame(0.0, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &[]));
        own.extend(part(4, &s));
        // 一个绿方块，后两帧照旧。
        let mut style = part(1, &floats(&[0.0, 1.0, 0.0, 1.0]));
        style.extend([3 << 3 | 5, 0, 0, 0, 0]);
        let mut rect = vec![1 << 3, 1];
        rect.extend(part(3, &floats(&[70.0, 50.0, 20.0, 20.0])));
        rect.extend(part(10, &style));
        let mut s = part(1, b"b.vector");
        s.extend(frame(1.0, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &part(5, &rect)));
        for _ in 0..2 {
            let same = part(5, &[1 << 3, 3]);
            s.extend(frame(1.0, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &same));
        }
        own.extend(part(4, &s));
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut z, &own).unwrap();
        z.finish().unwrap()
    }

    #[test]
    fn turns_come_apart_and_back() {
        for m in [
            [2.0, 1.0, -0.5, 1.5, 3.0, 4.0],
            [-1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            [0.3, -0.7, 0.9, 0.2, 0.0, 0.0],
        ] {
            let (p, s, r, k) = taken_apart(m);
            let (sin, cos) = r.to_radians().sin_cos();
            let lean = (-k.to_radians()).tan();
            let (w, h) = (s[0] / 100.0, s[1] / 100.0);
            let back = [
                cos * w,
                sin * w,
                (cos * lean - sin) * h,
                (sin * lean + cos) * h,
                p[0],
                p[1],
            ];
            for (a, b) in m.iter().zip(back) {
                assert!((a - b).abs() < 1e-9, "{m:?} {back:?}");
            }
        }
    }

    #[test]
    fn plays_frame_by_frame() {
        let b = movie();
        assert!(read(&b).is_some());
        let source = Arc::new(Source::from_vec("礼物.svga", b.clone()));
        let s = open(&source).unwrap();
        assert_eq!((s.info().width, s.info().height), (100, 80));
        let frames = s.animation().unwrap();
        assert_eq!(frames.frame_count, Some(3));
        let mut all = s.frames(1).unwrap();
        let mut dot = |n: usize, at: &[(usize, usize)]| {
            let mut last = None;
            for _ in 0..n {
                last = all.next_frame(&Default::default()).unwrap().ok();
            }
            let r = last.unwrap().raster;
            let p = &r.planes[0];
            at.iter()
                .map(|(x, y)| p.data[y * p.stride + x * 4..][..4].to_vec())
                .collect::<Vec<_>>()
        };
        // 空的地方是透明的。
        let (red, clear, green) = ([255, 0, 0, 255], [0; 4], [0, 255, 0, 255]);
        assert_eq!(dot(1, &[(10, 10), (30, 10), (80, 60)]), [red, clear, green]);
        // 转过以后占 40–60 × 40–60，只露上面一半。
        assert_eq!(
            dot(1, &[(50, 45), (50, 56), (10, 10), (80, 60)]),
            [red, clear, clear, green]
        );
        assert_eq!(dot(1, &[(50, 45), (80, 60)]), [clear, green]);
        for i in 0..b.len().min(400) {
            let mut b = b.clone();
            b[i] ^= 0x55;
            read(&b);
        }
    }

    #[test]
    fn the_old_kind_is_json() {
        let spec = r#"{"ver":"1.1.0","movie":{"viewBox":{"width":50,"height":50},"fps":20,"frames":1},
            "images":{"a":"a"},"sprites":[{"imageKey":"a","frames":[{"alpha":1,
            "layout":{"x":0,"y":0,"width":10,"height":10},"transform":{"a":1,"b":0,"c":0,"d":1,"tx":5,"ty":5},
            "shapes":[{"type":"ellipse","args":{"x":5,"y":5,"radiusX":2,"radiusY":2},
            "styles":{"fill":[0,0,1,1],"lineCap":"round"}}]}]}]}"#;
        let red = red();
        let own =
            specular_office::fixture::zip(&[("movie.spec", spec.as_bytes()), ("a.png", &red)]);
        let m = read(&own).unwrap();
        assert_eq!((m.size, m.images.len()), ([50.0; 2], 1));
        assert_eq!(m.sprites[0].frames[0].shapes[0].style.cap, 2);
        assert_eq!(m.lottie()["layers"].as_array().unwrap().len(), 2);
    }
}
