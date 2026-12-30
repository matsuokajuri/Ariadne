//! Tiled：地图是 XML（`.tmx`）或 JSON（`.tmj`），图块集常常另存一个文件（`.tsx`、`.tsj`）。
//! 正交、斜视、交错和六角的都按编辑器的先后画。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ariadne_lang::t;
use base64::Engine as _;
use serde_json::Value;
use specular_core::Source;
use specular_drawpage::kurbo::{Affine, BezPath, Circle, Ellipse, Point, Rect, Shape};

use super::{
    ACROSS, DOWN, Level, Maps, TURN, Thing, Tile, bytes, color, count, label, near, shape,
};

/// 解开以后最多多少格。
const MOST: usize = 64 << 20;

/// XML 和 JSON 换成同一种样子：名字、属性、里面的东西、文字。
#[derive(Clone, Debug, Default)]
struct Bag {
    name: String,
    words: HashMap<String, String>,
    kids: Vec<Bag>,
    text: String,
}

impl Bag {
    fn get(&self, key: &str) -> Option<&str> {
        self.words.get(key).map(String::as_str)
    }

    fn num(&self, key: &str) -> f64 {
        self.get(key)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0.0)
    }

    fn or(&self, key: &str, or: f64) -> f64 {
        let own = self.get(key).and_then(|v| v.trim().parse().ok());
        own.unwrap_or(or)
    }

    fn shown(&self) -> bool {
        !matches!(self.get("visible"), Some("0" | "false"))
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Bag> {
        self.kids.iter().filter(move |k| k.name == name)
    }

    fn kid(&self, name: &str) -> Option<&Bag> {
        self.kids.iter().find(|k| k.name == name)
    }
}

fn from_xml(n: roxmltree::Node<'_, '_>) -> Bag {
    let kids = n.children().filter(roxmltree::Node::is_element);
    Bag {
        name: n.tag_name().name().to_owned(),
        words: (n.attributes())
            .map(|a| (a.name().to_owned(), a.value().to_owned()))
            .collect(),
        kids: kids.map(from_xml).collect(),
        text: n.text().unwrap_or_default().to_owned(),
    }
}

/// JSON 里的名字和 XML 里的不全一样，换成 XML 的。
fn from_json(name: &str, v: &Value) -> Bag {
    let mut out = Bag {
        name: name.to_owned(),
        ..Bag::default()
    };
    let points = |v: &Value| {
        let own = v.as_array().into_iter().flatten();
        let own = own.map(|p| format!("{},{}", p["x"], p["y"]));
        own.collect::<Vec<_>>().join(" ")
    };
    let mut picture = Bag {
        name: "image".to_owned(),
        ..Bag::default()
    };
    for (k, v) in v.as_object().into_iter().flatten() {
        let word = match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(_) | Value::Bool(_) => Some(v.to_string()),
            _ => None,
        };
        match (&**k, word) {
            ("image", Some(s)) => _ = picture.words.insert("source".to_owned(), s),
            ("imagewidth", Some(s)) => _ = picture.words.insert("width".to_owned(), s),
            ("imageheight", Some(s)) => _ = picture.words.insert("height".to_owned(), s),
            ("transparentcolor", Some(s)) => _ = picture.words.insert("trans".to_owned(), s),
            ("data", Some(s)) => out.text = s,
            ("ellipse" | "point", Some(_)) => out.kids.push(from_json(k, &Value::Null)),
            (_, Some(s)) => _ = out.words.insert(k.clone(), s),
            ("data", None) => {
                let own = v.as_array().into_iter().flatten();
                let own = own.map(|v| v.to_string());
                out.text = own.collect::<Vec<_>>().join(",");
                out.words.insert("encoding".to_owned(), "csv".to_owned());
            }
            ("polygon" | "polyline", None) => {
                let mut own = from_json(k, &Value::Null);
                own.words.insert("points".to_owned(), points(v));
                out.kids.push(own);
            }
            ("text", None) => {
                let mut own = from_json("text", v);
                own.text = v["text"].as_str().unwrap_or_default().to_owned();
                out.kids.push(own);
            }
            ("tileoffset", None) => out.kids.push(from_json(k, v)),
            ("layers" | "tilesets" | "chunks" | "objects" | "tiles", None) => {
                for v in v.as_array().into_iter().flatten() {
                    let name = match (&**k, v["type"].as_str()) {
                        ("layers", Some("objectgroup")) => "objectgroup",
                        ("layers", Some("imagelayer")) => "imagelayer",
                        ("layers", Some("group")) => "group",
                        ("layers", _) => "layer",
                        ("tilesets", _) => "tileset",
                        ("chunks", _) => "chunk",
                        ("objects", _) => "object",
                        _ => "tile",
                    };
                    out.kids.push(from_json(name, v));
                }
            }
            _ => {}
        }
    }
    if picture.words.contains_key("source") {
        out.kids.push(picture);
    }
    out
}

pub fn sniff(b: &[u8]) -> bool {
    let head = &b[..b.len().min(1 << 12)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('{') {
        return text.contains("\"tilewidth\"")
            || b.len() < 1 << 26
                && memchr::memmem::find(b, b"\"tiledversion\"").is_some()
                && memchr::memmem::find(b, b"\"tilewidth\"").is_some();
    }
    text.starts_with('<') && text.contains("<map ") && text.contains("tilewidth=")
}

fn parse(b: &[u8], name: &str) -> Option<Bag> {
    let text = String::from_utf8_lossy(b);
    let text = text.trim_start_matches('\u{feff}');
    if text.trim_start().starts_with('{') {
        return Some(from_json(name, &serde_json::from_str(text).ok()?));
    }
    let set = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: u32::MAX,
        ..Default::default()
    };
    let own = roxmltree::Document::parse_with_options(text, set).ok()?;
    let own = from_xml(own.root_element());
    (own.name == name).then_some(own)
}

/// 一个图块集：从哪个编号起，图块怎么从大图里剪。
struct Set {
    first: u32,
    size: (f64, f64),
    offset: (f64, f64),
    /// 一整张大图：哪张、一行几个、边上和中间空多少。
    sheet: Option<(usize, usize, f64, f64)>,
    /// 每个图块自己一张图的：编号、哪张、哪一块。
    own: HashMap<u32, (usize, [i32; 4])>,
    /// 图块按格子的大小画。
    grid: bool,
    align: String,
}

/// 一个图块：哪张图的哪一块。
struct Found<'a> {
    set: &'a Set,
    picture: usize,
    from: [i32; 4],
}

struct Map {
    kind: Kind,
    tile: (f64, f64),
    /// 六角形直边的长度。
    side: f64,
    /// 交错的是横排还是竖列、单数还是双数的往后挪。
    by_row: bool,
    odd: bool,
    /// 左上角那一格是第几列第几行，一共几列几行。
    from: (i64, i64),
    cells: (i64, i64),
    sets: Vec<Set>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Straight,
    Slant,
    Staggered,
}

impl Map {
    fn find(&self, id: u32) -> Option<Found<'_>> {
        let n = self.sets.partition_point(|s| s.first <= id);
        let set = &self.sets[n.checked_sub(1)?];
        let id = id - set.first;
        if let Some((picture, from)) = set.own.get(&id) {
            return Some(Found {
                set,
                picture: *picture,
                from: *from,
            });
        }
        let (picture, columns, edge, gap) = set.sheet?;
        let (c, r) = (id as usize % columns, id as usize / columns);
        let at = |n: usize, long: f64| edge + n as f64 * (long + gap);
        let from = [at(c, set.size.0), at(r, set.size.1), set.size.0, set.size.1];
        Some(Found {
            set,
            picture,
            from: from.map(|v| v as i32),
        })
    }

    /// 第几列第几行的一格，它的左上角在哪。
    fn cell(&self, c: i64, r: i64) -> (f64, f64) {
        let (tw, th) = self.tile;
        let (x, y) = ((c - self.from.0) as f64, (r - self.from.1) as f64);
        let moved = |n: i64| {
            if (n.rem_euclid(2) == 1) == self.odd {
                0.5
            } else {
                0.0
            }
        };
        match self.kind {
            Kind::Straight => (x * tw, y * th),
            Kind::Slant => (
                (x - y + self.cells.1 as f64 - 1.0) * tw / 2.0,
                (x + y) * th / 2.0,
            ),
            Kind::Staggered if self.by_row => ((x + moved(r)) * tw, y * (th + self.side) / 2.0),
            Kind::Staggered => (x * (tw + self.side) / 2.0, (y + moved(c)) * th),
        }
    }

    fn size(&self) -> (f64, f64) {
        let (tw, th) = self.tile;
        let (c, r) = (self.cells.0 as f64, self.cells.1 as f64);
        match self.kind {
            Kind::Straight => (c * tw, r * th),
            Kind::Slant => ((c + r) * tw / 2.0, (c + r) * th / 2.0),
            Kind::Staggered if self.by_row => (
                (c + if r > 1.0 { 0.5 } else { 0.0 }) * tw,
                (r - 1.0) * (th + self.side) / 2.0 + th,
            ),
            Kind::Staggered => (
                (c - 1.0) * (tw + self.side) / 2.0 + tw,
                (r + if c > 1.0 { 0.5 } else { 0.0 }) * th,
            ),
        }
    }

    /// 图形的坐标在画面上的哪里。
    fn point(&self, x: f64, y: f64) -> Point {
        let (tw, th) = self.tile;
        match self.kind {
            Kind::Slant => {
                let (x, y) = (x / th - self.from.0 as f64, y / th - self.from.1 as f64);
                let long = self.cells.1 as f64;
                Point::new((x - y + long) * tw / 2.0, (x + y) * th / 2.0)
            }
            _ => Point::new(x - self.from.0 as f64 * tw, y - self.from.1 as f64 * th),
        }
    }
}

pub fn read(source: &Arc<Source>) -> Option<Maps> {
    let bag = parse(source.bytes(), "map")?;
    let mut out = Maps::default();
    let tile = (bag.num("tilewidth"), bag.num("tileheight"));
    if !(tile.0 > 0.0 && tile.1 > 0.0) {
        return None;
    }
    let mut map = Map {
        kind: match bag.get("orientation") {
            Some("isometric") => Kind::Slant,
            Some("staggered" | "hexagonal") => Kind::Staggered,
            _ => Kind::Straight,
        },
        tile,
        side: bag.num("hexsidelength"),
        by_row: bag.get("staggeraxis") != Some("x"),
        odd: bag.get("staggerindex") != Some("even"),
        from: (0, 0),
        cells: (bag.num("width") as i64, bag.num("height") as i64),
        sets: Vec::new(),
    };
    for s in bag.all("tileset") {
        if let Some(own) = tileset(s, source.path(), &mut out) {
            map.sets.push(own);
        }
    }
    map.sets.sort_by_key(|s| s.first);
    let mut layers = Vec::new();
    flat(&bag, &Place::default(), &mut layers);
    // 没有边的地图：铺了东西的地方有多大就多大。
    let chunks = layers
        .iter()
        .flat_map(|(l, _)| l.all("data"))
        .flat_map(|d| {
            d.all("chunk")
                .map(|c| ["x", "y", "width", "height"].map(|k| c.num(k) as i64))
        });
    let edges = chunks
        .chain(
            layers
                .iter()
                .flat_map(|(l, _)| l.all("chunk"))
                .map(|c| ["x", "y", "width", "height"].map(|k| c.num(k) as i64)),
        )
        .map(|[x, y, w, h]| [x, y, x.saturating_add(w), y.saturating_add(h)])
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
    if let Some([x0, y0, x1, y1]) = edges {
        map.from = (x0, y0);
        map.cells = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    }
    if !(1..=1 << 20).contains(&map.cells.0) || !(1..=1 << 20).contains(&map.cells.1) {
        return Some(out);
    }
    let mut level = Level {
        name: source.path().file_stem()?.to_string_lossy().into_owned(),
        size: map.size(),
        back: bag.get("backgroundcolor").and_then(color),
        things: Vec::new(),
    };
    for (l, place) in &layers {
        match &*l.name {
            "layer" => tiles(l, place, &map, &mut level),
            "imagelayer" => backdrop(l, place, source.path(), &mut out, &mut level),
            _ => objects(l, place, &map, &mut level),
        }
    }
    let size = |a: f64, b: f64| format!("{a} × {b}");
    let kind = match bag.get("orientation") {
        Some("isometric") => t!("等距"),
        Some("staggered") => t!("交错"),
        Some("hexagonal") => t!("六角"),
        _ => t!("正交"),
    };
    out.about = vec![
        (
            t!("地图尺寸（格）"),
            size(map.cells.0 as f64, map.cells.1 as f64),
        ),
        (t!("图块尺寸（像素）"), size(tile.0, tile.1)),
        (t!("排列方式"), kind.to_owned()),
        (t!("图层数量"), count(layers.len())),
        (t!("图块集数量"), count(map.sets.len())),
        (
            t!("文件版本"),
            bag.get("tiledversion").unwrap_or_default().to_owned(),
        ),
    ];
    out.levels.push(level);
    Some(out)
}

/// 一层往旁边挪了多少、有多不透明。
#[derive(Clone, Debug)]
struct Place {
    at: (f64, f64),
    opacity: f64,
}

impl Default for Place {
    fn default() -> Self {
        Place {
            at: (0.0, 0.0),
            opacity: 1.0,
        }
    }
}

/// 一组里面的层也摊开；隐藏的不要。
fn flat<'a>(b: &'a Bag, place: &Place, out: &mut Vec<(&'a Bag, Place)>) {
    for k in &b.kids {
        let known = matches!(&*k.name, "layer" | "objectgroup" | "imagelayer" | "group");
        if !known || !k.shown() || out.len() > 10_000 {
            continue;
        }
        let own = Place {
            at: (place.at.0 + k.num("offsetx"), place.at.1 + k.num("offsety")),
            opacity: place.opacity * k.or("opacity", 1.0).clamp(0.0, 1.0),
        };
        if k.name == "group" {
            flat(k, &own, out);
        } else {
            out.push((k, own));
        }
    }
}

fn tileset(s: &Bag, map: &Path, out: &mut Maps) -> Option<Set> {
    let first = s.num("firstgid").max(1.0) as u32;
    let mut base = map.to_path_buf();
    let outer;
    let mut own = s;
    if let Some(from) = s.get("source") {
        let path = near(map, from);
        let held = path
            .as_deref()
            .and_then(bytes)
            .and_then(|b| parse(&b, "tileset"));
        let (Some(path), Some(held)) = (path, held) else {
            let name = from.rsplit(['/', '\\']).next().unwrap_or(from);
            out.lost.push(name.to_owned());
            return None;
        };
        (base, outer) = (path, held);
        own = &outer;
    }
    let size = (own.num("tilewidth"), own.num("tileheight"));
    let mut picture = |i: &Bag| -> Option<(usize, f64, f64)> {
        let path = near(&base, i.get("source")?)?;
        let clear = i.get("trans").and_then(color).map(|c| [c[0], c[1], c[2]]);
        let n = out.pictures.add(path, clear);
        let (mut w, mut h) = (i.num("width"), i.num("height"));
        // 没有写大小的，打开看。
        if (w <= 0.0 || h <= 0.0)
            && let Some(p) = out.pictures.get(n)
        {
            (w, h) = (f64::from(p.w), f64::from(p.h));
        }
        Some((n, w, h))
    };
    let (edge, gap) = (own.num("margin"), own.num("spacing"));
    let sheet = own.kid("image").and_then(&mut picture);
    let sheet = sheet
        .filter(|_| size.0 > 0.0 && size.1 > 0.0)
        .map(|(n, w, _)| {
            let columns = match own.num("columns") {
                c if c >= 1.0 => c,
                _ => ((w - edge * 2.0 + gap) / (size.0 + gap)).floor(),
            };
            (n, columns.max(1.0) as usize, edge, gap)
        });
    let mut each = HashMap::new();
    for t in own.all("tile") {
        let Some((n, w, h)) = t.kid("image").and_then(&mut picture) else {
            continue;
        };
        let cut = [t.num("x"), t.num("y"), t.or("width", w), t.or("height", h)];
        each.insert(t.num("id") as u32, (n, cut.map(|v| v as i32)));
    }
    let offset = own.kid("tileoffset");
    Some(Set {
        first,
        size,
        offset: offset.map_or((0.0, 0.0), |o| (o.num("x"), o.num("y"))),
        sheet,
        own: each,
        grid: own.get("tilerendersize") == Some("grid"),
        align: own.get("objectalignment").unwrap_or_default().to_owned(),
    })
}

/// 一层里每格是几号：明写的、逗号分开的、压缩过的。
fn numbers(data: &Bag, set: &Bag) -> Vec<u32> {
    let get = |k: &str| {
        let own = data.get(k).or_else(|| set.get(k));
        own.filter(|v| !v.is_empty())
    };
    match get("encoding") {
        Some("csv") => {
            let own = data.text.split(',').take(MOST);
            own.map(|v| v.trim().parse().unwrap_or(0)).collect()
        }
        Some("base64") => {
            let text: String = data.text.split_whitespace().collect();
            let b = base64::engine::general_purpose::STANDARD
                .decode(text)
                .unwrap_or_default();
            let b = match get("compression") {
                Some("zstd") => specular_gis::codec::zstd(&b, MOST * 4).unwrap_or_default(),
                Some(_) => specular_gis::codec::inflate(&b, MOST * 4).unwrap_or_default(),
                None => b,
            };
            let own = b.as_chunks::<4>().0.iter();
            own.map(|c| u32::from_le_bytes(*c)).collect()
        }
        _ => data.all("tile").map(|t| t.num("gid") as u32).collect(),
    }
}

/// 编号的最高几位说怎么翻。
fn turned(v: u32) -> (u32, u8) {
    let flip = |bit: u32, own: u8| if v & bit != 0 { own } else { 0 };
    let flip = flip(1 << 31, ACROSS) | flip(1 << 30, DOWN) | flip(1 << 29, TURN);
    (v & 0x0FFF_FFFF, flip)
}

fn tiles(l: &Bag, place: &Place, map: &Map, level: &mut Level) {
    // XML 的数据另有一层，JSON 的直接写在层里。
    let set = l.kid("data").unwrap_or(l);
    let mut put = |all: Vec<u32>, from: (i64, i64), wide: i64| {
        for (i, v) in all.into_iter().enumerate().filter(|v| v.1 != 0) {
            let (id, flip) = turned(v);
            let (c, r) = (from.0 + i as i64 % wide, from.1 + i as i64 / wide);
            let Some(f) = map.find(id) else { continue };
            let (x, y) = map.cell(c, r);
            let (mut w, mut h) = (f64::from(f.from[2]), f64::from(f.from[3]));
            if f.set.grid {
                (w, h) = map.tile;
            } else if flip & TURN != 0 {
                std::mem::swap(&mut w, &mut h);
            }
            let x = x + f.set.offset.0 + place.at.0;
            // 图块比格子高的，往上长。
            let y = y + map.tile.1 - h + f.set.offset.1 + place.at.1;
            level.things.push(Thing::Tile(Tile {
                set: f.picture,
                from: f.from,
                to: [x, y, w, h],
                flip,
                opacity: place.opacity as f32,
            }));
        }
    };
    let mut any = false;
    for c in set.all("chunk") {
        any = true;
        let wide = (c.num("width") as i64).max(1);
        put(
            numbers(c, set),
            (c.num("x") as i64, c.num("y") as i64),
            wide,
        );
    }
    if !any {
        let wide = l.or("width", map.cells.0 as f64).max(1.0) as i64;
        put(numbers(set, set), (0, 0), wide);
    }
}

/// 一整张图当一层；可以往两边一直接下去。
fn backdrop(l: &Bag, place: &Place, own: &Path, out: &mut Maps, level: &mut Level) {
    let Some(i) = l.kid("image") else { return };
    let Some(path) = i.get("source").and_then(|p| near(own, p)) else {
        return;
    };
    let clear = i.get("trans").and_then(color).map(|c| [c[0], c[1], c[2]]);
    let n = out.pictures.add(path, clear);
    let Some((w, h)) = out.pictures.get(n).map(|p| (p.w, p.h)) else {
        return;
    };
    let (fw, fh) = (f64::from(w), f64::from(h));
    let again = |key: &str, at: f64, step: f64, long: f64| -> Vec<f64> {
        if !matches!(l.get(key), Some("1" | "true")) || step < 1.0 {
            return vec![at];
        }
        let first = at.rem_euclid(step) - step;
        let n = ((long - first) / step).ceil().clamp(1.0, 1000.0) as usize;
        (0..n).map(|k| first + k as f64 * step).collect()
    };
    for y in again("repeaty", place.at.1, fh, level.size.1) {
        for x in again("repeatx", place.at.0, fw, level.size.0) {
            level.things.push(Thing::Tile(Tile {
                set: n,
                from: [0, 0, w as i32, h as i32],
                to: [x, y, fw, fh],
                flip: 0,
                opacity: place.opacity as f32,
            }));
        }
    }
}

fn points(s: &str) -> Vec<(f64, f64)> {
    let pair = |p: &str| {
        let (x, y) = p.split_once(',')?;
        Some((x.parse().ok()?, y.parse().ok()?))
    };
    s.split_whitespace().filter_map(pair).collect()
}

fn objects(l: &Bag, place: &Place, map: &Map, level: &mut Level) {
    let c = l
        .get("color")
        .and_then(color)
        .unwrap_or([160, 160, 164, 255]);
    let c = super::faint(c, place.opacity);
    let mut all: Vec<&Bag> = l.all("object").filter(|o| o.shown()).collect();
    if l.get("draworder") != Some("index") {
        all.sort_by(|a, b| a.num("y").total_cmp(&b.num("y")));
    }
    let away = Affine::translate(place.at);
    for o in all {
        let (x, y, w, h) = (o.num("x"), o.num("y"), o.num("width"), o.num("height"));
        let at = away * map.point(x, y);
        let turn = Affine::rotate_about(o.num("rotation").to_radians(), at);
        // 斜视的图里，框也是斜的。
        let own = |dx: f64, dy: f64| turn * (away * map.point(x + dx, y + dy));
        let outline = |all: &[(f64, f64)], closed: bool| {
            let mut p = BezPath::new();
            for (i, (dx, dy)) in all.iter().enumerate() {
                let q = own(*dx, *dy);
                if i == 0 {
                    p.move_to(q);
                } else {
                    p.line_to(q);
                }
            }
            if closed {
                p.close_path();
            }
            p
        };
        let name = o.get("name").unwrap_or_default();
        let corner = own(0.0, 0.0);
        if let Some(id) = o.get("gid").and_then(|v| v.trim().parse::<u32>().ok()) {
            let (id, flip) = turned(id);
            let Some(f) = map.find(id) else { continue };
            // 图块的位置说的是左下角；斜视的说的是下面中间。
            let (kx, ky) = match &*f.set.align {
                "topleft" => (0.0, 0.0),
                "top" => (0.5, 0.0),
                "topright" => (1.0, 0.0),
                "left" => (0.0, 0.5),
                "center" => (0.5, 0.5),
                "right" => (1.0, 0.5),
                "bottomright" => (1.0, 1.0),
                "bottom" => (0.5, 1.0),
                "" if map.kind == Kind::Slant => (0.5, 1.0),
                _ => (0.0, 1.0),
            };
            let to = [at.x - w * kx, at.y - h * ky, w, h];
            level.things.push(Thing::Tile(Tile {
                set: f.picture,
                from: f.from,
                to,
                flip,
                opacity: place.opacity as f32,
            }));
            let top = (to[0], to[1] - 1.5);
            label(name, top, 8.0, [255, 255, 255, 255], &mut level.things);
            continue;
        }
        if let Some(words) = o.kid("text") {
            let size = words.or("pixelsize", 16.0) as f32;
            let c = words.get("color").and_then(color).unwrap_or([0, 0, 0, 255]);
            let look = crate::typeset::Look::new(size).color(super::faint(c, place.opacity));
            for (i, line) in words.text.lines().enumerate() {
                let l = crate::typeset::setter().plain(line, &look);
                let y = corner.y as f32 + size * (0.95 + 1.2 * i as f32);
                let marks = crate::page::shifted(l.marks, corner.x as f32, y);
                level.things.extend(marks.into_iter().map(Thing::Mark));
            }
            continue;
        }
        let line = o.kid("polyline").or_else(|| o.kid("polygon"));
        let (path, filled) = if let Some(l) = line {
            let own = points(l.get("points").unwrap_or_default());
            let closed = l.name == "polygon";
            (outline(&own, closed), closed)
        } else if o.kid("point").is_some() || w == 0.0 && h == 0.0 {
            (Circle::new(corner, 3.0).to_path(0.1), true)
        } else if o.kid("ellipse").is_some() {
            let round = Ellipse::new((x + w / 2.0, y + h / 2.0), (w / 2.0, h / 2.0), 0.0);
            let mut p = BezPath::new();
            for (i, q) in round.to_path(0.1).segments().enumerate() {
                let q = q.to_cubic();
                let to = |q: Point| own(q.x - x, q.y - y);
                if i == 0 {
                    p.move_to(to(q.p0));
                }
                p.curve_to(to(q.p1), to(q.p2), to(q.p3));
            }
            p.close_path();
            (p, true)
        } else {
            let r = Rect::new(0.0, 0.0, w, h);
            let all = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)];
            (outline(&all, true), true)
        };
        if path.elements().is_empty() {
            continue;
        }
        let top = path.bounding_box();
        shape(path, c, filled, &mut level.things);
        label(
            name,
            (top.x0, top.y0 - 2.0),
            8.0,
            [255, 255, 255, 255],
            &mut level.things,
        );
    }
}
