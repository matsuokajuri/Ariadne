//! 字体编辑软件的源文件：FontForge 的 `.sfd`、Glyphs 的 `.glyphs`、UFO（`.ufoz`、文件夹里的
//! `fontinfo.plist` 和单个的 `.glif`）、TTX。读出轮廓，拼成平常的字体，用同一种样张看。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use rayon::prelude::*;
use specular_core::Source;
use specular_decode::{Format, Result, Session};
use specular_drawpage::kurbo::{Affine, Point};
use specular_font::{Draft, DraftGlyph, FontFile, Limits, PathEl};

use crate::plist::{self, Value};

/// 部件套部件，最多几层；一个字体最多拼出多少段。
const DEEPEST: usize = 8;
const MOST: usize = 20_000_000;

/// 一个字形，用到的别的字形还没有拼进来。
#[derive(Default)]
struct Raw {
    own: DraftGlyph,
    parts: Vec<(String, Affine)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Node {
    /// 控制点。
    Off,
    Line,
    /// 前面的两个控制点画三次曲线。
    Cubic,
    /// 前面的控制点画二次曲线，几个都行。
    Quad,
}

type Dot = (f64, f64, Node);

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Int(n) => Some(*n as f64),
        Value::Real(n) => Some(*n),
        Value::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
    .filter(|v: &f64| v.is_finite())
}

fn number(v: &Value, key: &str) -> Option<f64> {
    num(v.get(key)?)
}

fn word(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::Text(t)) => t.trim().to_owned(),
        Some(Value::Int(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn mid(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// 从 `now` 经过几个控制点到 `end`。
fn reach(off: &[(f64, f64)], end: (f64, f64), kind: Node, out: &mut Vec<PathEl>) {
    let f = |p: (f64, f64)| (p.0 as f32, p.1 as f32);
    let (x, y) = f(end);
    match (kind, off) {
        (Node::Line, _) | (_, []) => out.push(PathEl::LineTo(x, y)),
        (Node::Cubic, [a, .., b]) => {
            let (a, b) = (f(*a), f(*b));
            out.push(PathEl::CubicTo(a.0, a.1, b.0, b.1, x, y));
        }
        _ => {
            // 两个控制点之间，正中间有一个没写出来的点。
            for (i, c) in off.iter().enumerate() {
                let to = off.get(i + 1).map_or(end, |n| mid(*c, *n));
                let (c, to) = (f(*c), f(to));
                out.push(PathEl::QuadTo(c.0, c.1, to.0, to.1));
            }
        }
    }
}

/// 一条轮廓；合拢的从哪个点写起都行。
fn contour(dots: &[Dot], closed: bool, out: &mut Vec<PathEl>) {
    let Some(first) = dots.first() else { return };
    let at = |d: &Dot| (d.0, d.1);
    let on = match closed {
        true => dots.iter().rposition(|d| d.2 != Node::Off),
        false => Some(0),
    };
    let (start, order): (_, Vec<&Dot>) = match on {
        Some(n) if closed => (
            at(&dots[n]),
            dots[n + 1..].iter().chain(&dots[..=n]).collect(),
        ),
        Some(_) => (at(first), dots[1..].iter().collect()),
        // 全是控制点：从头尾的正中间起。
        None => (
            mid(at(&dots[dots.len() - 1]), at(first)),
            dots.iter().collect(),
        ),
    };
    out.push(PathEl::MoveTo(start.0 as f32, start.1 as f32));
    let mut off = Vec::new();
    for d in order {
        if d.2 == Node::Off {
            off.push(at(d));
        } else {
            reach(&off, at(d), d.2, out);
            off.clear();
        }
    }
    if on.is_none() {
        reach(&off, start, Node::Quad, out);
    }
    if closed {
        out.push(PathEl::Close);
    }
}

fn moved(path: &[PathEl], m: Affine) -> impl Iterator<Item = PathEl> {
    let to = move |x: f32, y: f32| {
        let p = m * Point::new(f64::from(x), f64::from(y));
        (p.x as f32, p.y as f32)
    };
    path.iter().map(move |el| match *el {
        PathEl::MoveTo(x, y) => {
            let p = to(x, y);
            PathEl::MoveTo(p.0, p.1)
        }
        PathEl::LineTo(x, y) => {
            let p = to(x, y);
            PathEl::LineTo(p.0, p.1)
        }
        PathEl::QuadTo(a, b, x, y) => {
            let (a, p) = (to(a, b), to(x, y));
            PathEl::QuadTo(a.0, a.1, p.0, p.1)
        }
        PathEl::CubicTo(a, b, c, d, x, y) => {
            let (a, b, p) = (to(a, b), to(c, d), to(x, y));
            PathEl::CubicTo(a.0, a.1, b.0, b.1, p.0, p.1)
        }
        PathEl::Close => PathEl::Close,
    })
}

/// 把用到的别的字形拼进来。
fn gather(raw: Vec<Raw>) -> Vec<DraftGlyph> {
    let names: HashMap<&str, usize> = raw
        .iter()
        .enumerate()
        .map(|(i, r)| (r.own.name.as_str(), i))
        .collect();
    fn add(
        raw: &[Raw],
        names: &HashMap<&str, usize>,
        (n, m, deep): (usize, Affine, usize),
        left: &mut usize,
        out: &mut Vec<PathEl>,
    ) {
        for (name, own) in &raw[n].parts {
            let Some(&k) = names.get(name.as_str()).filter(|_| deep < DEEPEST) else {
                continue;
            };
            let path = &raw[k].own.path;
            if path.len() >= *left {
                return;
            }
            *left -= path.len() + 1;
            out.extend(moved(path, m * *own));
            add(raw, names, (k, m * *own, deep + 1), left, out);
        }
    }
    let mut left = MOST;
    let more: Vec<Vec<PathEl>> = (0..raw.len())
        .map(|n| {
            let mut out = Vec::new();
            add(&raw, &names, (n, Affine::IDENTITY, 0), &mut left, &mut out);
            out
        })
        .collect();
    let own = raw.into_iter().map(|r| r.own);
    own.zip(more)
        .map(|(mut g, more)| {
            g.path.extend(more);
            g
        })
        .collect()
}

// ───────────── FontForge ─────────────

fn forge(text: &str) -> Option<Draft> {
    if !text.starts_with("SplineFontDB:") {
        return None;
    }
    let mut out = Draft::default();
    let mut raw: Vec<Raw> = Vec::new();
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut quad = false;
    // 在不在字形里、在不在前景的轮廓里。
    let (mut inside, mut fore, mut draws) = (false, false, false);
    for l in text.lines() {
        let l = l.trim();
        let (key, rest) = l.split_once(':').unwrap_or((l, ""));
        let rest = rest.trim();
        if draws {
            if l == "EndSplineSet" {
                draws = false;
                continue;
            }
            let Some(g) = raw.last_mut().filter(|_| fore) else {
                continue;
            };
            let mut v = [0.0f64; 6];
            let mut n = 0;
            for w in l.split_whitespace() {
                if let Ok(x) = w.parse::<f64>() {
                    v[n % 6] = x;
                    n += 1;
                    continue;
                }
                let f = v.map(|v| v as f32);
                match (w, n) {
                    ("m", 2) => g.own.path.push(PathEl::MoveTo(f[0], f[1])),
                    ("l", 2) => g.own.path.push(PathEl::LineTo(f[0], f[1])),
                    // 二次曲线的字体也写两个控制点，两个是同一个点。
                    ("c", 6) if quad && v[0] == v[2] && v[1] == v[3] => {
                        g.own.path.push(PathEl::QuadTo(f[0], f[1], f[4], f[5]));
                    }
                    ("c", 6) => {
                        let el = PathEl::CubicTo(f[0], f[1], f[2], f[3], f[4], f[5]);
                        g.own.path.push(el);
                    }
                    _ => {}
                }
                break;
            }
            continue;
        }
        if !inside {
            let own = || rest.trim_matches('"').to_owned();
            let v = rest.parse::<f64>().unwrap_or(0.0);
            match key {
                "FontName" => out.font_name = own(),
                "FullName" => out.full_name = own(),
                "FamilyName" => out.family = own(),
                "Weight" => out.style = own(),
                "ItalicAngle" => out.italic_angle = v,
                "Ascent" => out.ascent = v,
                "Descent" => out.descent = -v,
                "Order2" => quad = v == 1.0,
                "StartChar" => {
                    inside = true;
                    fore = false;
                    let mut one = Raw::default();
                    one.own.name = own();
                    raw.push(one);
                }
                _ => {}
            }
            continue;
        }
        let Some(g) = raw.last_mut() else { continue };
        let words: Vec<&str> = rest.split_whitespace().collect();
        match key {
            "EndChar" => inside = false,
            "Encoding" => {
                if let [_, code, id, ..] = words[..] {
                    g.own.chars.extend(code.parse::<u32>());
                    ids.insert(id.to_owned(), g.own.name.clone());
                }
            }
            "AltUni2" => g.own.chars.extend(words.iter().filter_map(|w| {
                let mut own = w.split('.');
                let code = u32::from_str_radix(own.next()?, 16).ok()?;
                (own.next() == Some("ffffffff")).then_some(code)
            })),
            "Width" => g.own.advance = rest.parse().unwrap_or(0.0),
            "Fore" => fore = true,
            "Back" => fore = false,
            "Layer" => fore = rest.starts_with('1'),
            "SplineSet" => draws = true,
            "Refer" | "Ref" if fore => {
                let m: Vec<f64> = (words.iter().skip(3).take(6))
                    .filter_map(|w| w.parse().ok())
                    .collect();
                if let (Some(id), Ok(m)) = (words.first(), <[f64; 6]>::try_from(m)) {
                    g.parts.push(((*id).to_owned(), Affine::new(m)));
                }
            }
            _ => {}
        }
    }
    for p in raw.iter_mut().flat_map(|r| &mut r.parts) {
        p.0 = ids.get(&p.0).cloned().unwrap_or_default();
    }
    // 没有合拢的轮廓后面不补线，拼字体时一律当成合拢的。
    out.units_per_em = out.ascent - out.descent;
    out.glyphs = gather(raw);
    Some(out)
}

// ───────────── Glyphs ─────────────

fn pair(v: Option<&Value>, or: f64) -> (f64, f64) {
    let all = v.map_or(&[][..], Value::list);
    let one = |i: usize| all.get(i).and_then(num).unwrap_or(or);
    (one(0), one(1))
}

/// `{1, 0, 0, 1, 20, 0}` 这样写的六个数。
fn six(s: &str) -> Option<Affine> {
    let all = s.trim_matches(['{', '}', ' ']).split(',');
    let all: Vec<f64> = all.filter_map(|v| v.trim().parse().ok()).collect();
    Some(Affine::new(all.try_into().ok()?))
}

fn dot(v: &Value) -> Option<Dot> {
    let kind = |s: &str| match s.as_bytes().first().map(u8::to_ascii_lowercase) {
        Some(b'l' | b'm') => Node::Line,
        Some(b'c') => Node::Cubic,
        Some(b'q') => Node::Quad,
        _ => Node::Off,
    };
    match v {
        // 早先的一个点写成一句话：`100 200 CURVE SMOOTH`。
        Value::Text(t) => {
            let mut w = t.split_whitespace();
            let (x, y) = (w.next()?.parse().ok()?, w.next()?.parse().ok()?);
            Some((x, y, kind(w.next()?)))
        }
        Value::List(l) => {
            let what = l.get(2)?.text()?;
            Some((num(l.first()?)?, num(l.get(1)?)?, kind(what)))
        }
        _ => None,
    }
}

fn glyphs(text: &str) -> Option<Draft> {
    let v = plist::old(text)?;
    let all = v.get("glyphs")?.list();
    let master = v.get("fontMaster")?.list().first()?;
    let id = word(master, "id");
    let new = number(&v, "formatVersion").is_some_and(|n| n >= 3.0);
    let family = word(&v, "familyName");
    let mut out = Draft {
        units_per_em: number(&v, "unitsPerEm").unwrap_or(1000.0),
        copyright: word(&v, "copyright"),
        italic_angle: -number(master, "italicAngle").unwrap_or(0.0),
        ascent: number(master, "ascender").unwrap_or(0.0),
        descent: number(master, "descender").unwrap_or(0.0),
        style: word(master, "name"),
        family,
        ..Draft::default()
    };
    // 新版的高度另列一张单子，每个母版照单子的先后写数。
    let own = master.get("metricValues").map_or(&[][..], Value::list);
    let list = v.get("metrics").map_or(&[][..], Value::list);
    for (what, own) in list.iter().zip(own) {
        let at = number(own, "pos").unwrap_or(0.0);
        match &*word(what, "type") {
            "ascender" => out.ascent = at,
            "descender" => out.descent = at,
            "italic angle" => out.italic_angle = -at,
            _ => {}
        }
    }
    let raw = all.iter().map(|g| {
        let mut one = Raw::default();
        one.own.name = word(g, "glyphname");
        one.own.chars = match g.get("unicode") {
            Some(Value::List(l)) => l.iter().filter_map(num).map(|n| n as u32).collect(),
            // 早先的是十六进制，新的是十进制。
            Some(_) => {
                let own = word(g, "unicode");
                let base = if new { 10 } else { 16 };
                let one = |w: &str| u32::from_str_radix(w.trim(), base).ok();
                own.split(',').filter_map(one).collect()
            }
            None => Vec::new(),
        };
        let layers = g.get("layers").map_or(&[][..], Value::list);
        let Some(l) = layers.iter().find(|l| word(l, "layerId") == id) else {
            return one;
        };
        one.own.advance = number(l, "width").unwrap_or(600.0);
        let shapes = ["paths", "components", "shapes"].into_iter();
        for s in shapes.flat_map(|k| l.get(k).map_or(&[][..], Value::list)) {
            if let Some(nodes) = s.get("nodes") {
                let dots: Vec<Dot> = nodes.list().iter().filter_map(dot).collect();
                let closed = number(s, "closed").is_some_and(|v| v != 0.0);
                contour(&dots, closed, &mut one.own.path);
                continue;
            }
            let name = [word(s, "ref"), word(s, "name")];
            let Some(name) = name.into_iter().find(|n| !n.is_empty()) else {
                continue;
            };
            let m = s.get("transform").and_then(Value::text).and_then(six);
            let m = m.unwrap_or_else(|| {
                let (at, k) = (pair(s.get("pos"), 0.0), pair(s.get("scale"), 1.0));
                let slant = pair(s.get("slant"), 0.0);
                let turn = number(s, "angle").unwrap_or(0.0);
                let tan = |v: f64| v.to_radians().tan();
                Affine::translate(at)
                    * Affine::rotate(turn.to_radians())
                    * Affine::skew(tan(slant.0), tan(slant.1))
                    * Affine::scale_non_uniform(k.0, k.1)
            });
            one.parts.push((name, m));
        }
        one
    });
    let raw = raw.collect();
    out.glyphs = gather(raw);
    Some(out)
}

// ───────────── UFO ─────────────

type El<'a, 'i> = roxmltree::Node<'a, 'i>;

fn tree(text: &str) -> Option<roxmltree::Document<'_>> {
    let set = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: u32::MAX,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(text.trim_start_matches('\u{feff}'), set).ok()
}

fn own(e: El<'_, '_>, key: &str) -> Option<f64> {
    e.attribute(key)?.trim().parse().ok()
}

fn kids<'a, 'i>(e: El<'a, 'i>, name: &'static str) -> impl Iterator<Item = El<'a, 'i>> {
    e.children().filter(move |k| k.has_tag_name(name))
}

fn glif(b: &[u8]) -> Option<Raw> {
    let text = String::from_utf8_lossy(b);
    let doc = tree(&text)?;
    let root = doc.root_element();
    if !root.has_tag_name("glyph") {
        return None;
    }
    let mut out = Raw::default();
    out.own.name = root.attribute("name").unwrap_or_default().to_owned();
    let codes = kids(root, "unicode").filter_map(|u| u.attribute("hex"));
    out.own.chars = codes
        .filter_map(|h| u32::from_str_radix(h, 16).ok())
        .collect();
    let wide = kids(root, "advance").next();
    out.own.advance = wide.and_then(|a| own(a, "width")).unwrap_or(0.0);
    for k in kids(root, "outline").flat_map(|o| o.children()) {
        if k.has_tag_name("contour") {
            let mut open = false;
            let dots = kids(k, "point").filter_map(|p| {
                let kind = match p.attribute("type") {
                    Some("line") => Node::Line,
                    Some("move") => {
                        open = true;
                        Node::Line
                    }
                    Some("curve") => Node::Cubic,
                    Some("qcurve") => Node::Quad,
                    _ => Node::Off,
                };
                Some((own(p, "x")?, own(p, "y")?, kind))
            });
            let dots: Vec<Dot> = dots.collect();
            // 只有一个点的是定位用的锚点。
            if dots.len() > 1 {
                contour(&dots, !open, &mut out.own.path);
            }
        } else if let Some(base) = k.attribute("base") {
            let get = |key: &str, or: f64| own(k, key).unwrap_or(or);
            let m = Affine::new([
                get("xScale", 1.0),
                get("xyScale", 0.0),
                get("yxScale", 0.0),
                get("yScale", 1.0),
                get("xOffset", 0.0),
                get("yOffset", 0.0),
            ]);
            out.parts.push((base.to_owned(), m));
        }
    }
    Some(out)
}

/// 一个 UFO 里的文件：`get` 按相对的路径读。
fn ufo(get: &(dyn Fn(&str) -> Option<Vec<u8>> + Sync)) -> Option<Draft> {
    let info = plist::read(&get("fontinfo.plist")?)?;
    let layers = get("layercontents.plist").and_then(|b| plist::read(&b));
    let layer = layers.as_ref().and_then(|l| l.list().first());
    let layer = layer.and_then(|l| l.list().get(1)?.text());
    let folder = layer.unwrap_or("glyphs");
    let list = plist::read(&get(&format!("{folder}/contents.plist"))?)?;
    let Value::Dict(list) = list else { return None };
    let read = |(_, file): &(String, Value)| glif(&get(&format!("{folder}/{}", file.text()?))?);
    let raw: Vec<Raw> = list.par_iter().filter_map(read).collect();
    let mut out = about(&info);
    out.glyphs = gather(raw);
    Some(out)
}

fn about(info: &Value) -> Draft {
    Draft {
        font_name: word(info, "postscriptFontName"),
        family: word(info, "familyName"),
        style: word(info, "styleName"),
        copyright: word(info, "copyright"),
        units_per_em: number(info, "unitsPerEm").unwrap_or(1000.0),
        ascent: number(info, "ascender").unwrap_or(0.0),
        descent: number(info, "descender").unwrap_or(0.0),
        italic_angle: number(info, "italicAngle").unwrap_or(0.0),
        ..Draft::default()
    }
}

/// 旁边的文件，太大的不读。
fn beside(folder: &Path, rel: &str) -> Option<Vec<u8>> {
    if rel.contains([':', '\\', '\0']) || rel.split('/').any(|p| p == ".." || p.is_empty()) {
        return None;
    }
    let path = folder.join(rel);
    let last = path.file_name()?.to_string_lossy();
    let known = !crate::site::device(&last);
    let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 64 << 20);
    (known && small).then(|| std::fs::read(&path).ok())?
}

/// 单独打开的一个字形；用到的别的字形就在旁边。
fn one_glyph(source: &Source) -> Option<Draft> {
    let first = glif(source.bytes())?;
    let name = first.own.name.clone();
    let folder = source.path().parent()?;
    let info = beside(folder.parent()?, "fontinfo.plist").and_then(|b| plist::read(&b));
    let list = beside(folder, "contents.plist").and_then(|b| plist::read(&b));
    let mut wait: Vec<String> = first.parts.iter().map(|p| p.0.clone()).collect();
    let mut raw = vec![first];
    while let Some(n) = wait.pop() {
        if raw.len() > 200 || raw.iter().any(|r| r.own.name == n) {
            continue;
        }
        let file = list.as_ref().and_then(|l| l.get(&n)?.text());
        if let Some(g) = file.and_then(|f| glif(&beside(folder, f)?)) {
            wait.extend(g.parts.iter().map(|p| p.0.clone()));
            raw.push(g);
        }
    }
    let mut out = about(&info.unwrap_or(Value::Null));
    out.glyphs = gather(raw);
    out.glyphs.retain(|g| g.name == name);
    Some(out)
}

// ───────────── TTX ─────────────

fn ttx(text: &str) -> Option<Draft> {
    let doc = tree(text)?;
    let root = doc.root_element();
    if !root.has_tag_name("ttFont") {
        return None;
    }
    let table = |name: &'static str| kids(root, name).next();
    // 数写在 `value` 里。
    let value = |t: &'static str, k: &'static str| own(kids(table(t)?, k).next()?, "value");
    let glyf = table("glyf")?;
    let mut names: HashMap<&str, &str> = HashMap::new();
    for n in table("name")
        .into_iter()
        .flat_map(|t| kids(t, "namerecord"))
    {
        if let (Some(id), Some(text)) = (n.attribute("nameID"), n.text()) {
            names.insert(id, text.trim());
        }
    }
    let name = |id: &str| names.get(id).copied().unwrap_or_default().to_owned();
    let mut chars: HashMap<&str, Vec<u32>> = HashMap::new();
    let maps = table("cmap").into_iter().flat_map(|t| t.children());
    for m in maps.filter(|m| matches!(m.attribute("platformID"), Some("0" | "3"))) {
        for c in kids(m, "map") {
            let code = c.attribute("code").and_then(|c| c.strip_prefix("0x"));
            let code = code.and_then(|c| u32::from_str_radix(c, 16).ok());
            if let (Some(code), Some(name)) = (code, c.attribute("name")) {
                let own = chars.entry(name).or_default();
                if !own.contains(&code) {
                    own.push(code);
                }
            }
        }
    }
    let wide: HashMap<&str, f64> = (table("hmtx").into_iter())
        .flat_map(|t| kids(t, "mtx"))
        .filter_map(|m| Some((m.attribute("name")?, own(m, "width")?)))
        .collect();
    let mut raw = Vec::new();
    for g in kids(glyf, "TTGlyph") {
        let Some(name) = g.attribute("name") else {
            continue;
        };
        let mut one = Raw::default();
        one.own.name = name.to_owned();
        one.own.chars = chars.remove(name).unwrap_or_default();
        one.own.advance = wide.get(name).copied().unwrap_or(0.0);
        for k in g.children() {
            if k.has_tag_name("contour") {
                let dots = kids(k, "pt").filter_map(|p| {
                    let on = p.attribute("on") == Some("1");
                    let kind = if on { Node::Quad } else { Node::Off };
                    Some((own(p, "x")?, own(p, "y")?, kind))
                });
                let dots: Vec<Dot> = dots.collect();
                contour(&dots, true, &mut one.own.path);
            } else if let Some(base) = k.attribute("glyphName") {
                let all = own(k, "scale").unwrap_or(1.0);
                let get = |key: &str, or: f64| own(k, key).unwrap_or(or);
                let m = Affine::new([
                    get("scalex", all),
                    get("scale01", 0.0),
                    get("scale10", 0.0),
                    get("scaley", all),
                    get("x", 0.0),
                    get("y", 0.0),
                ]);
                one.parts.push((base.to_owned(), m));
            }
        }
        raw.push(one);
    }
    Some(Draft {
        font_name: name("6"),
        family: name("1"),
        full_name: name("4"),
        style: name("2"),
        copyright: name("0"),
        units_per_em: value("head", "unitsPerEm").unwrap_or(1000.0),
        ascent: value("hhea", "ascent")
            .or(value("hhea", "ascender"))
            .unwrap_or(0.0),
        descent: value("hhea", "descent")
            .or(value("hhea", "descender"))
            .unwrap_or(0.0),
        italic_angle: value("post", "italicAngle").unwrap_or(0.0),
        glyphs: gather(raw),
    })
}

/// 是不是 UFO 里的 `fontinfo.plist` 或 `metainfo.plist`。
pub fn in_ufo(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let folder = path.parent().map(crate::extension);
    matches!(&*name, "fontinfo.plist" | "metainfo.plist") && folder.as_deref() == Some("ufo")
}

fn read(source: &Source, ext: &str) -> Option<Draft> {
    let text = || String::from_utf8_lossy(source.bytes());
    let mut out = match ext {
        "sfd" => forge(&text())?,
        "glyphs" => glyphs(&text())?,
        "ttx" => ttx(&text())?,
        "glif" => one_glyph(source)?,
        "ufoz" => {
            let zip = crate::office::xml::Package::open(source.bytes().to_vec())?;
            // 外面往往套着一层和字体同名的文件夹。
            let files: Vec<&str> = zip.files().collect();
            let info = files
                .iter()
                .find(|f| f.to_lowercase().ends_with("fontinfo.plist"))?;
            let top = &info[..info.len() - "fontinfo.plist".len()];
            let all: HashMap<String, Vec<u8>> = files
                .iter()
                .filter_map(|f| Some((f.strip_prefix(top)?.to_owned(), zip.read(f)?)))
                .collect();
            ufo(&|rel| all.get(rel).cloned())?
        }
        "plist" => {
            let folder = source.path().parent()?;
            ufo(&|rel| beside(folder, rel))?
        }
        _ => return None,
    };
    if out.family.is_empty() {
        let stem = source.path().file_stem().unwrap_or_default();
        out.family = stem.to_string_lossy().into_owned();
    }
    if out.full_name.is_empty() {
        out.full_name = format!("{} {}", out.family, out.style).trim().to_owned();
    }
    if out.font_name.is_empty() {
        out.font_name = out.full_name.replace(' ', "");
    }
    Some(out)
}

/// 不认得的返回 `None`。
pub fn draft(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let made = read(source, ext).filter(|d| !d.glyphs.is_empty())?;
    let file: FontFile = specular_font::open(&made.to_opentype(), Limits::default()).ok()?;
    super::open(&Arc::new(file), Arc::clone(source), Format::FontCollection)
}

#[cfg(test)]
mod tests;
