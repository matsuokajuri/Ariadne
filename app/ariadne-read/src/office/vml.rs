//! 旧式图形（VML）的样子：换成和新图形一样的 `<spPr>`，轮廓、填充和线条用同一套画。
//!
//! 每个形状有一个编号，和旧格式（.doc）的一样；没有编号的，自己写着路径和公式。

use std::collections::HashMap;

use super::draw::{self, Color};
use super::old::escher::{self, Pen, Props};
use super::xml::{El, number, parse, truth};

/// 里面要画的那几种元素。
pub fn is_shape(name: &str) -> bool {
    matches!(
        name,
        "shape" | "rect" | "roundrect" | "oval" | "line" | "group" | "polyline" | "curve" | "arc"
    )
}

/// 带单位的长度，换成点；没写单位的是像素。
pub fn length(s: &str) -> Option<f64> {
    let s = s.trim();
    let i = s
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(s.len());
    let v = number(s[..i].trim())?;
    Some(match &s[i..] {
        "pt" => v,
        "in" => v * 72.0,
        "cm" => v * 72.0 / 2.54,
        "mm" => v * 72.0 / 25.4,
        "pc" | "pi" => v * 12.0,
        "px" | "" => v * 0.75,
        "emu" => v / draw::EMU,
        _ => return None,
    })
}

/// 几分之几：`0.5`、`50%`、`32768f`。
pub fn part(v: &str) -> Option<f64> {
    let v = v.trim();
    if let Some(f) = v.strip_suffix('f') {
        return number(f).map(|f| f / 65536.0);
    }
    v.strip_suffix('%')
        .map_or_else(|| number(v), |p| number(p).map(|p| p / 100.0))
}

/// `#4f81bd [3204]`、`red`、`window [65]`。
pub fn color(v: &str) -> Option<Color> {
    let v = v.trim();
    let v = v.split([' ', '[']).next()?;
    Color::hex(v)
        .or_else(|| draw::named(v))
        .or_else(|| match v.to_ascii_lowercase().as_str() {
            "window" | "buttonhighlight" | "highlighttext" => Some(Color::WHITE),
            "windowtext" | "menutext" | "infotext" | "captiontext" | "buttontext" => {
                Some(Color::BLACK)
            }
            "buttonface" | "menu" | "threedface" => Color::hex("f0f0f0"),
            "buttonshadow" | "graytext" | "threedshadow" => Color::hex("808080"),
            _ => None,
        })
}

/// 写成旧格式的颜色值；“比填充色暗多少”也有写法。
fn paint(v: &str) -> Option<u32> {
    let v = v.trim();
    if let Some(r) = v.strip_prefix("fill") {
        let r = r.trim();
        let (how, k) = r.split_once('(').unwrap_or((r, "255"));
        let k = number(k.trim_end_matches(')')).unwrap_or(255.0) as u32 & 0xFF;
        let op = match how.trim() {
            "darken" => 1,
            "lighten" => 2,
            _ => 0,
        };
        return Some(0x1000_00F0 | op << 8 | k << 16);
    }
    let [r, g, b, _] = color(v)?.to_bytes();
    Some(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16)
}

/// 形状的编号：`#_x0000_t109`，或者写在 `spt` 里。
pub fn kind(e: &El) -> Option<u16> {
    match &*e.name {
        "rect" => Some(1),
        "roundrect" => Some(2),
        "oval" => Some(3),
        "line" => Some(20),
        "arc" => Some(19),
        "shape" => e
            .at("type")
            .and_then(|t| t.rsplit("_t").next()?.parse().ok())
            .or_else(|| number(e.at("spt")?).map(|v| v as u16)),
        _ => None,
    }
}

/// 直接用点写的：直线、曲线、折线。`unit` 把一个坐标换成点。
pub fn points(e: &El, unit: &dyn Fn(&str, bool) -> f64) -> Option<Vec<(f64, f64)>> {
    let pairs = |s: &str| -> Vec<(f64, f64)> {
        let v: Vec<&str> = s
            .split([',', ' '])
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .collect();
        v.chunks_exact(2)
            .map(|p| (unit(p[0], false), unit(p[1], true)))
            .collect()
    };
    let one = |n: &str, d: (f64, f64)| e.at(n).and_then(|v| pairs(v).first().copied()).unwrap_or(d);
    match &*e.name {
        "line" => Some(vec![one("from", (0.0, 0.0)), one("to", (0.0, 0.0))]),
        "curve" => {
            let (a, d) = (one("from", (0.0, 0.0)), one("to", (0.0, 0.0)));
            Some(vec![a, one("control1", a), one("control2", d), d])
        }
        "polyline" => Some(pairs(e.at("points")?)).filter(|v| v.len() > 1),
        _ => None,
    }
}

/// 一个形状的 `<spPr>`。`base` 是它引用的 `shapetype`，`line` 是 [`points`] 给的点
/// （已经挪到框里），`w`、`h` 是框的大小。
pub fn properties(
    e: &El,
    base: Option<&El>,
    (w, h): (f64, f64),
    line: Option<&[(f64, f64)]>,
) -> Option<El> {
    let kind = kind(e).unwrap_or(0);
    let mut p = Props::default();
    let get = |n: &str| e.at(n).or_else(|| base?.at(n));
    let kid = |k: &str, n: &str| {
        e.kid(k)
            .and_then(|k| k.at(n))
            .or_else(|| base?.kid(k)?.at(n))
    };

    // 调整点，没写的留着空。
    let own = |s: &str| -> Vec<Option<f64>> { s.split(',').map(|v| number(v.trim())).collect() };
    let adjust: Vec<Option<f64>> = e.at("adj").map(own).unwrap_or_default();
    let usual: Vec<Option<f64>> = base.and_then(|b| b.at("adj")).map(own).unwrap_or_default();
    for (i, v) in adjust.iter().enumerate().take(10) {
        if let Some(v) = v {
            p.put(327 + i as u16, *v as i32 as u32, &[]);
        }
    }

    // 填充。
    let on = |k: &str, a: &str, d: bool| {
        kid(k, "on")
            .map(truth)
            .or_else(|| get(a).map(truth))
            .unwrap_or(d)
    };
    let flag = |bit: u32, on: bool| 1 << (bit + 16) | u32::from(on) << bit;
    let empty = matches!(kind, 20 | 32..=40 | 75) || matches!(&*e.name, "line");
    let turns = kid("fill", "rotate").is_some_and(truth);
    p.put(
        447,
        flag(4, on("fill", "filled", true) && !empty) | flag(5, turns),
        &[],
    );
    if let Some(c) = get("fillcolor")
        .or_else(|| kid("fill", "color"))
        .and_then(paint)
    {
        p.put(385, c, &[]);
    }
    if let Some(c) = kid("fill", "color2").and_then(paint) {
        p.put(387, c, &[]);
    }
    let fixed = |v: f64| (v * 65536.0) as i32 as u32;
    if let Some(o) = kid("fill", "opacity")
        .or_else(|| e.at("opacity"))
        .and_then(part)
    {
        p.put(386, fixed(o), &[]);
        p.put(388, fixed(o), &[]);
    }
    if let Some(o) = kid("fill", "opacity2").and_then(part) {
        p.put(388, fixed(o), &[]);
    }
    let picture = e
        .kid("fill")
        .and_then(|f| f.at("r:id").or(f.at("relid")).or(f.at("r:pict")));
    let mut colors = Vec::new();
    match kid("fill", "type") {
        Some("gradient" | "gradientUnscaled") => p.put(384, 7, &[]),
        Some("gradientRadial" | "gradientradial") => {
            let center = kid("fill", "focusposition").is_some_and(|f| {
                let mut v = f.split(',').map(|v| part(v).unwrap_or(0.0));
                v.next().is_some_and(|x| (x - 0.5).abs() < 0.3)
            });
            p.put(384, if center { 6 } else { 5 }, &[]);
            if let Some(f) = kid("fill", "focusposition") {
                let pair = |f: &str| {
                    let mut v = f.split(',').map(|v| part(v.trim()).unwrap_or(0.0));
                    (v.next().unwrap_or(0.0), v.next().unwrap_or(0.0))
                };
                let (x, y) = pair(f);
                let (w, h) = kid("fill", "focussize").map_or((0.0, 0.0), pair);
                for (id, v) in [(397, x), (398, y), (399, x + w), (400, y + h)] {
                    p.put(id, fixed(v), &[]);
                }
            }
        }
        Some("tile" | "pattern") if picture.is_some() => p.put(384, 2, &[]),
        Some("frame") if picture.is_some() => p.put(384, 3, &[]),
        _ if picture.is_some() => p.put(384, 2, &[]),
        _ => {}
    }
    p.put(390, u32::from(picture.is_some()), &[]);
    if let Some(a) = kid("fill", "angle").and_then(number) {
        p.put(395, fixed(a), &[]);
    }
    if let Some(f) = kid("fill", "focus").and_then(part) {
        p.put(396, (f * 100.0).round() as i32 as u32, &[]);
    }
    if let Some(c) = kid("fill", "colors") {
        let list: Vec<(f64, u32)> = c
            .split(';')
            .filter_map(|c| {
                let (at, c) = c.trim().split_once(' ')?;
                Some((part(at)?, paint(c)?))
            })
            .collect();
        for v in [list.len() as u16, list.len() as u16, 8] {
            colors.extend_from_slice(&v.to_le_bytes());
        }
        for (at, c) in &list {
            colors.extend_from_slice(&c.to_le_bytes());
            colors.extend_from_slice(&fixed(*at).to_le_bytes());
        }
    }
    if !colors.is_empty() {
        p.put(407, colors.len() as u32, &colors);
    }

    // 线条。
    p.put(511, flag(3, on("stroke", "stroked", true)), &[]);
    if let Some(c) = get("strokecolor")
        .or_else(|| kid("stroke", "color"))
        .and_then(paint)
    {
        p.put(448, c, &[]);
    }
    if let Some(o) = kid("stroke", "opacity").and_then(part) {
        p.put(449, fixed(o), &[]);
    }
    let weight = get("strokeweight").or_else(|| kid("stroke", "weight"));
    if let Some(v) = weight.and_then(length) {
        p.put(459, (v * draw::EMU) as u32, &[]);
    }
    let pick = |a: &str, list: &[&str]| {
        let v = kid("stroke", a)?.to_ascii_lowercase();
        list.iter().position(|l| *l == v)
    };
    let lines = [
        "single",
        "thinthin",
        "thickthin",
        "thinthick",
        "thickbetweenthin",
    ];
    if let Some(i) = pick("linestyle", &lines) {
        p.put(461, i as u32, &[]);
    }
    if let Some(d) = kid("stroke", "dashstyle") {
        let i = match d.to_ascii_lowercase().as_str() {
            "solid" => 0,
            "shortdash" | "3 1" => 1,
            "shortdot" | "1 1" => 2,
            "shortdashdot" => 3,
            "shortdashdotdot" => 4,
            "dot" | "1 2" => 5,
            "longdash" => 7,
            "dashdot" => 8,
            "longdashdot" => 9,
            "longdashdotdot" => 10,
            _ => 6,
        };
        p.put(462, i, &[]);
    }
    if pick("joinstyle", &["miter"]).is_some() {
        p.put(470, 1, &[]);
    }
    let heads = ["none", "block", "classic", "diamond", "oval", "open"];
    let sizes = [["narrow", "medium", "wide"], ["short", "medium", "long"]];
    for (n, at, w, l) in [("start", 464, 466, 467), ("end", 465, 468, 469)] {
        if let Some(i) = pick(&format!("{n}arrow"), &heads) {
            p.put(at, i as u32, &[]);
        }
        for (what, id, names) in [("width", w, &sizes[0]), ("length", l, &sizes[1])] {
            if let Some(i) = pick(&format!("{n}arrow{what}"), names) {
                p.put(id, i as u32, &[]);
            }
        }
    }

    // 影子。
    let cast = e.kid("shadow").or_else(|| base?.kid("shadow"));
    if let Some(s) = cast.filter(|s| s.at("on").is_some_and(truth)) {
        p.put(575, flag(1, true), &[]);
        if let Some(c) = s.at("color").and_then(paint) {
            p.put(513, c, &[]);
        }
        if let Some(o) = s.at("opacity").and_then(part) {
            p.put(516, fixed(o), &[]);
        }
        let mut at = s.at("offset").unwrap_or("2pt,2pt").split(',');
        for id in [517, 518] {
            let v = at.next().and_then(length).unwrap_or(0.0);
            p.put(id, (v * draw::EMU) as i32 as u32, &[]);
        }
    }

    // 立体。
    let solid = e.kid("extrusion").or_else(|| base?.kid("extrusion"));
    if let Some(s) = solid.filter(|s| s.at("on").is_some_and(truth)) {
        let own = s.at("color").and_then(paint);
        let own = own.filter(|_| s.at("colormode") != Some("auto"));
        let metal = s.at("metal").is_some_and(truth);
        p.put(
            703,
            flag(3, true) | flag(1, own.is_some()) | flag(2, metal),
            &[],
        );
        if let Some(c) = own {
            p.put(647, c, &[]);
        }
        let mut how = flag(2, s.at("type") != Some("perspective"));
        for (n, bit) in [("lightharsh", 1), ("lightharsh2", 0)] {
            if let Some(v) = s.at(n) {
                how |= flag(bit, truth(v));
            }
        }
        p.put(767, how, &[]);
        let emu = |v: f64| (v * draw::EMU) as i32 as u32;
        let near = |v: &str| {
            let v = v.trim();
            length(v).or_else(|| number(v).map(|v| v / draw::EMU))
        };
        for (n, id) in [("foredepth", 644), ("backdepth", 645)] {
            if let Some(v) = s.at(n).and_then(near) {
                p.put(id, emu(v), &[]);
            }
        }
        // 角度可以写成 `1310720f`（65536 分之一度）。
        let turn = |v: &str| {
            let v = v.trim();
            v.strip_suffix("fd")
                .or(v.strip_suffix('f'))
                .map_or_else(|| number(v), |v| number(v).map(|v| v / 65536.0))
        };
        let mut some = |n: &str, ids: &[u16], f: &dyn Fn(&str) -> Option<u32>| {
            for (v, id) in s.at(n).unwrap_or("").split(',').zip(ids) {
                if let Some(v) = f(v) {
                    p.put(*id, v, &[]);
                }
            }
        };
        some("rotationangle", &[705, 704], &|v| turn(v).map(fixed));
        some("skewangle", &[720], &|v| turn(v).map(fixed));
        some("skewamt", &[721], &|v| {
            let v = v.trim();
            let v = v.strip_suffix('%').map_or_else(|| number(v), number);
            v.map(|v| v as i32 as u32)
        });
        some("viewpoint", &[715, 716, 717], &|v| near(v).map(emu));
        some("viewpointorigin", &[718, 719], &|v| {
            part(v.trim()).map(fixed)
        });
        // 灯在哪儿、多亮，有没有高光。
        let whole = |v: &str| number(v.trim()).map(|v| v as i32 as u32);
        some("lightposition", &[723, 724, 725], &whole);
        some("lightposition2", &[727, 728, 729], &whole);
        let share = |v: &str| part(v.trim()).map(fixed);
        for (n, id) in [
            ("brightness", 722),
            ("lightlevel", 726),
            ("lightlevel2", 730),
            ("specularity", 640),
        ] {
            some(n, &[id], &share);
        }
    }

    // 轮廓。
    let shape = if let Some(list) = line {
        Some(joined(list, e.is("curve"), (w, h)))
    } else {
        match kind {
            2 if e.is("roundrect") => {
                let k = e.at("arcsize").and_then(part).unwrap_or(0.2);
                Some(preset("roundRect", &[(k * 1e5).round() as i64]))
            }
            19 if e.is("arc") => {
                // 从正上方起、顺时针数的角度。
                let turn = |n: &str, d: f64| {
                    let v = e.at(n).and_then(number).unwrap_or(d) - 90.0;
                    (v.rem_euclid(360.0) * 60000.0).round() as i64
                };
                Some(preset(
                    "arc",
                    &[turn("startangle", 0.0), turn("endangle", 90.0)],
                ))
            }
            _ => None,
        }
        .or_else(|| {
            let known = escher::name(kind).filter(|n| *n != "rect" || matches!(kind, 1 | 75 | 202));
            if e.at("path").is_some() || known.is_none() {
                let mut a = usual.clone();
                a.resize(a.len().max(adjust.len()), None);
                for (a, v) in a.iter_mut().zip(&adjust) {
                    *a = v.or(*a);
                }
                if let Some(s) = drawn(e, base, &a, (w, h)) {
                    return Some(s);
                }
            }
            Some(escher::outline(kind, &p, w * draw::EMU, h * draw::EMU))
        })
    }?;
    let mut host = Colors(picture);
    let (fill, edge, shadow) = (
        escher::fill(&p, &mut host),
        escher::line(&p, true, &host),
        escher::effects(&p, (w * draw::EMU, h * draw::EMU), &host),
    );
    parse(&format!(
        "<spPr xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{shape}{fill}{edge}{shadow}</spPr>"
    ))
}

/// 只有一张用来填充的图片。
struct Colors<'a>(Option<&'a str>);

impl escher::Host for Colors<'_> {
    fn color(&self, _: u32) -> [u8; 3] {
        [0; 3]
    }
    fn picture(&mut self, _: u32) -> Option<String> {
        self.0.map(super::xml::escape)
    }
    fn text(&mut self, _: &escher::Shape<'_>) -> Option<String> {
        None
    }
}

fn preset(name: &str, adjust: &[i64]) -> String {
    let list: String = adjust
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let n = if adjust.len() == 1 {
                String::new()
            } else {
                (i + 1).to_string()
            };
            format!("<gd name=\"adj{n}\" fmla=\"val {v}\"/>")
        })
        .collect();
    format!("<prstGeom prst=\"{name}\"><avLst>{list}</avLst></prstGeom>")
}

fn custom(paths: &str) -> String {
    format!("<custGeom><avLst/><gdLst/><pathLst>{paths}</pathLst></custGeom>")
}

/// 几个点连成的线。
fn joined(list: &[(f64, f64)], curve: bool, (w, h): (f64, f64)) -> String {
    const K: f64 = 1000.0;
    let v: Vec<(f64, f64)> = list.iter().map(|p| (p.0 * K, p.1 * K)).collect();
    let mut pen = Pen::default();
    pen.go(v[0]);
    if let ([_, a, b, c], true) = (&v[..], curve) {
        pen.curve(*a, *b, *c);
    } else {
        for p in &v[1..] {
            pen.line(*p);
        }
    }
    // 首尾接上的才是封口的。
    if v.len() > 3 && !curve && v.first() == v.last() {
        pen.close();
    }
    let (w, h) = ((w * K).max(1.0), (h * K).max(1.0));
    custom(&format!(
        "<path w=\"{w:.0}\" h=\"{h:.0}\">{}</path>",
        pen.out
    ))
}

/// 自己写着路径的形状。
fn drawn(e: &El, base: Option<&El>, adjust: &[Option<f64>], room: (f64, f64)) -> Option<String> {
    let get = |n: &str| e.at(n).or_else(|| base?.at(n));
    // 路径也可以写在 `<path v="…">` 里。
    let path = get("path").or_else(|| {
        let k = |e: &El| e.kid("path").cloned();
        let k = k(e).or_else(|| k(base?))?;
        k.at("v").map(|_| "")
    });
    let own = e.kid("path").and_then(|p| p.at("v"));
    let path = path.filter(|p| !p.is_empty()).or(own)?;
    let pair = |n: &str, d: (f64, f64)| {
        get(n)
            .and_then(|s| {
                let (a, b) = s.split_once([',', ' '])?;
                Some((number(a).unwrap_or(0.0), number(b).unwrap_or(0.0)))
            })
            .unwrap_or(d)
    };
    let size = pair("coordsize", (1000.0, 1000.0));
    let origin = pair("coordorigin", (0.0, 0.0));
    if size.0 <= 0.0 || size.1 <= 0.0 {
        return None;
    }
    let list = e.kid("formulas").or_else(|| base?.kid("formulas"));
    let formulas: Vec<&str> = list
        .iter()
        .flat_map(|f| f.all("f"))
        .map(|f| f.at("eqn").unwrap_or("val 0"))
        .collect();
    let values = formulas_of(&formulas, adjust, size, room);
    let paths = walk(path, &values, origin, size);
    (!paths.is_empty()).then(|| custom(&paths))
}

/// 公式表：每条是一种运算和最多三个数。
fn formulas_of(
    list: &[&str],
    adjust: &[Option<f64>],
    size: (f64, f64),
    room: (f64, f64),
) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::with_capacity(list.len());
    for f in list {
        let mut words = f.split_whitespace();
        let op = words.next().unwrap_or("val");
        let v: Vec<f64> = words
            .map(|w| {
                if let Some(i) = w.strip_prefix('#').and_then(|i| i.parse::<usize>().ok()) {
                    return adjust.get(i).copied().flatten().unwrap_or(0.0);
                }
                if let Some(i) = w.strip_prefix('@').and_then(|i| i.parse::<usize>().ok()) {
                    return out.get(i).copied().unwrap_or(0.0);
                }
                match w {
                    "width" => size.0,
                    "height" => size.1,
                    "xcenter" => size.0 / 2.0,
                    "ycenter" => size.1 / 2.0,
                    "pixelWidth" => room.0 / 0.75,
                    "pixelHeight" => room.1 / 0.75,
                    "emuWidth" => room.0 * draw::EMU,
                    "emuHeight" => room.1 * draw::EMU,
                    "emuWidth2" => room.0 * draw::EMU / 2.0,
                    "emuHeight2" => room.1 * draw::EMU / 2.0,
                    "lineDrawn" | "pixelLineWidth" => 1.0,
                    w => number(w).unwrap_or(0.0),
                }
            })
            .collect();
        let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let (x, y, z) = (g(0), g(1), g(2));
        let turn = |a: f64| (a / 65536.0).to_radians();
        let r = match op {
            "sum" => x + y - z,
            "prod" | "product" => x * y / if z == 0.0 { 1.0 } else { z },
            "mid" => f64::midpoint(x, y),
            "abs" => x.abs(),
            "min" => x.min(y),
            "max" => x.max(y),
            "if" => {
                if x > 0.0 {
                    y
                } else {
                    z
                }
            }
            "sqrt" => x.max(0.0).sqrt(),
            "mod" => (x * x + y * y + z * z).sqrt(),
            "sin" => x * turn(y).sin(),
            "cos" => x * turn(y).cos(),
            "tan" => x * turn(y).tan(),
            "atan2" => y.atan2(x).to_degrees() * 65536.0,
            "cosatan2" => x * z.atan2(y).cos(),
            "sinatan2" => x * z.atan2(y).sin(),
            "sumangle" => x + (y - z) * 65536.0,
            "ellipse" => {
                if y == 0.0 {
                    0.0
                } else {
                    z * (1.0 - (x / y).powi(2)).max(0.0).sqrt()
                }
            }
            _ => x,
        };
        out.push(if r.is_finite() { r } else { 0.0 });
    }
    out
}

/// 一条命令后面的数：逗号之间空着的是 0，`@3` 是第 3 条公式的结果。
fn values(s: &str, known: &[f64]) -> Vec<f64> {
    let mut out = Vec::new();
    // 正等着一个数，逗号来了就是空着的。
    let mut wait = true;
    let mut comma = false;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b',' => {
                if wait {
                    out.push(0.0);
                }
                (wait, comma) = (true, true);
                i += 1;
            }
            b'@' | b'-' | b'+' | b'.' | b'0'..=b'9' => {
                let from = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' && b[from] != b'@') {
                    i += 1;
                }
                let v = match s[from..i].strip_prefix('@') {
                    Some(n) => n.parse::<usize>().ok().and_then(|n| known.get(n)).copied(),
                    None => number(&s[from..i]),
                };
                out.push(v.unwrap_or(0.0));
                wait = false;
            }
            _ => i += 1,
        }
    }
    if wait && comma {
        out.push(0.0);
    }
    out
}

/// 路径：`m`、`l`、`c` 之类的命令，写成 `<path>`。
fn walk(path: &str, known: &[f64], (ox, oy): (f64, f64), (cw, ch): (f64, f64)) -> String {
    // 大些的单位，画布小的形状也留得住小数。
    let k = (20000.0 / cw.max(ch)).max(1.0).round();
    let mut out = String::new();
    let mut pen = Pen::default();
    let (mut fill, mut stroke) = (true, true);
    let mut finish = |pen: &mut Pen, fill: &mut bool, stroke: &mut bool| {
        let d = std::mem::take(pen);
        if !d.out.is_empty() {
            out.push_str(&format!(
                "<path w=\"{:.0}\" h=\"{:.0}\"{}{}>{}</path>",
                cw * k,
                ch * k,
                if *fill { "" } else { " fill=\"none\"" },
                if *stroke { "" } else { " stroke=\"0\"" },
                d.out
            ));
        }
        (*fill, *stroke) = (true, true);
    };
    // 真实坐标里的位置，相对的命令要用。
    let mut at = (0.0, 0.0);
    let b = path.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        let two = path.get(i..i + 2).unwrap_or("");
        let long = matches!(
            two,
            "nf" | "ns" | "ae" | "al" | "at" | "ar" | "wa" | "wr" | "qx" | "qy" | "qb"
        ) || b[i] == b'h' && two.len() == 2 && b[i + 1].is_ascii_alphabetic();
        let name = if long { two } else { &path[i..=i] };
        i += name.len();
        let from = i;
        while i < b.len() && !b[i].is_ascii_alphabetic() {
            i += 1;
        }
        let mut v = values(&path[from..i], known);
        let mut points = |n: usize| -> Vec<(f64, f64)> {
            let need = v.len().max(1).div_ceil(n * 2) * n * 2;
            v.resize(need, 0.0);
            v.chunks_exact(2).map(|p| (p[0], p[1])).collect()
        };
        let put = |p: (f64, f64)| ((p.0 - ox) * k, (p.1 - oy) * k);
        match name {
            "m" | "t" => {
                for (j, p) in points(1).into_iter().enumerate() {
                    at = if name == "t" {
                        (at.0 + p.0, at.1 + p.1)
                    } else {
                        p
                    };
                    if j == 0 {
                        pen.go(put(at));
                    } else {
                        pen.line(put(at));
                    }
                }
            }
            "l" | "r" => {
                for p in points(1) {
                    at = if name == "r" {
                        (at.0 + p.0, at.1 + p.1)
                    } else {
                        p
                    };
                    pen.line(put(at));
                }
            }
            "c" | "v" => {
                for q in points(3).chunks_exact(3) {
                    let f = |p: (f64, f64)| {
                        if name == "v" {
                            (at.0 + p.0, at.1 + p.1)
                        } else {
                            p
                        }
                    };
                    let (a, b, c) = (f(q[0]), f(q[1]), f(q[2]));
                    pen.curve(put(a), put(b), put(c));
                    at = c;
                }
            }
            "x" => pen.close(),
            "e" => finish(&mut pen, &mut fill, &mut stroke),
            "nf" => fill = false,
            "ns" => stroke = false,
            // 圆心、半径、从几度转几度。
            "ae" | "al" => {
                for q in points(3).chunks_exact(3) {
                    let (c, r, a) = (put(q[0]), (q[1].0 * k, q[1].1 * k), q[2]);
                    pen.arc(c, r, a.0 / 65536.0, a.1 / 65536.0, name == "al");
                    at = (pen.at.0 / k + ox, pen.at.1 / k + oy);
                }
            }
            // 外框的两角、起点和终点的方向。
            "at" | "ar" | "wa" | "wr" => {
                for q in points(4).chunks_exact(4) {
                    pen.sweep(
                        [put(q[0]), put(q[1]), put(q[2]), put(q[3])],
                        name.starts_with('w'),
                        name.ends_with('r'),
                    );
                    at = (pen.at.0 / k + ox, pen.at.1 / k + oy);
                }
            }
            "qx" | "qy" => {
                for (j, p) in points(1).into_iter().enumerate() {
                    pen.quarter(put(p), (j % 2 == 0) == (name == "qx"));
                    at = p;
                }
            }
            "qb" => {
                for q in points(2).chunks_exact(2) {
                    pen.bend(put(q[0]), put(q[1]));
                    at = q[1];
                }
            }
            _ => {}
        }
    }
    finish(&mut pen, &mut fill, &mut stroke);
    out
}

/// 文档里写着的 `shapetype`，按编号记下。
pub fn types(root: &El, out: &mut HashMap<String, El>) {
    let mut v = Vec::new();
    root.find_all("shapetype", &mut v);
    for t in v {
        if let Some(id) = t.at("id") {
            out.entry(id.to_owned()).or_insert_with(|| t.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::geometry;
    use super::*;

    #[test]
    fn numbers_between_commas() {
        let k = [7.0, 8.0];
        assert_eq!(values(",", &k), [0.0, 0.0]);
        assert_eq!(values(",21600", &k), [0.0, 21600.0]);
        assert_eq!(values("21600,", &k), [21600.0, 0.0]);
        assert_eq!(values("@0@1", &k), [7.0, 8.0]);
        assert_eq!(values("@1,-5-6 9", &k), [8.0, -5.0, -6.0, 9.0]);
        assert_eq!(values("", &k), Vec::<f64>::new());
        assert_eq!(part("32768f"), Some(0.5));
        assert_eq!(part("25%"), Some(0.25));
        assert_eq!(length("1in"), Some(72.0));
    }

    fn look(x: &str, base: Option<&str>) -> El {
        let e = parse(x).unwrap();
        let b = base.map(|b| parse(b).unwrap());
        properties(&e, b.as_ref(), (100.0, 50.0), None).unwrap()
    }

    /// 辐射渐变的中心、跟不跟着转，和立体的写法。
    #[test]
    fn fills_and_solids() {
        let s = look(
            r##"<rect fillcolor="white"><fill type="gradientRadial" color2="#7c7c7c" focus="100%" focussize="-13107f" focusposition="13107f,.5" rotate="t"/></rect>"##,
            None,
        );
        let g = s.kid("gradFill").unwrap();
        assert_eq!(g.flag("rotWithShape"), Some(true));
        let r = g.down("path/fillToRect").unwrap();
        let side = |n: &str| (r.num(n).unwrap() / 1000.0).round();
        assert_eq!(
            [side("l"), side("t"), side("r"), side("b")],
            [20.0, 50.0, 100.0, 50.0]
        );
        let s = look(
            r##"<rect><fill type="gradient" color2="red"/><extrusion on="t" type="perspective" rotationangle="20,-1966080f" backdepth="36pt" color="#c00000" colormode="custom"/></rect>"##,
            None,
        );
        assert_eq!(s.kid("gradFill").unwrap().flag("rotWithShape"), Some(false));
        assert_eq!(s.kid("sp3d").unwrap().num("extrusionH"), Some(457_200.0));
        let c = s.down("scene3d/camera").unwrap();
        assert!(c.at("eye").is_some());
        let r = c.kid("rot").unwrap();
        assert_eq!(
            (r.num("lat"), r.num("lon")),
            (Some(20_400_000.0), Some(19_800_000.0))
        );
    }

    #[test]
    fn numbers_name_the_shape() {
        let s = look(
            r##"<shape type="#_x0000_t110" fillcolor="#ff0000"/>"##,
            None,
        );
        assert_eq!(
            s.kid("prstGeom").and_then(|g| g.at("prst")),
            Some("flowChartDecision")
        );
        assert_eq!(
            s.down("solidFill/srgbClr").and_then(|c| c.at("val")),
            Some("FF0000")
        );
        assert!(s.down("ln/solidFill").is_some());
        let s = look(r#"<roundrect arcsize="0.5" filled="f" stroked="f"/>"#, None);
        assert!(s.kid("noFill").is_some() && s.down("ln/noFill").is_some());
        let s = look(
            r#"<rect fillcolor="red"><fill type="gradient" color2="blue"/><stroke endarrow="block" endarrowwidth="wide" dashstyle="dash"/></rect>"#,
            None,
        );
        assert_eq!(
            s.kid("gradFill").unwrap().kid("gsLst").unwrap().kids.len(),
            2
        );
        assert_eq!(s.down("ln/tailEnd").and_then(|t| t.at("w")), Some("lg"));
    }

    /// 自己写着路径和公式的：三角形的尖在调整点上。
    #[test]
    fn formulas_move_the_path() {
        let base = r##"<shapetype coordsize="21600,21600" adj="10800" path="m@0,l,21600r21600,xe"><formulas><f eqn="val #0"/></formulas></shapetype>"##;
        let tip = |x: &str| {
            let s = look(x, Some(base));
            let o = geometry::custom(s.kid("custGeom").unwrap(), 100.0, 50.0);
            assert_eq!(o.pieces.len(), 1, "{o:?}");
            o.pieces[0].d.clone()
        };
        assert_eq!(tip(r##"<shape type="#own"/>"##), "M50 0L0 50L100 50Z");
        assert_eq!(
            tip(r##"<shape type="#own" adj="0"/>"##),
            "M0 0L0 50L100 50Z"
        );
    }
}
