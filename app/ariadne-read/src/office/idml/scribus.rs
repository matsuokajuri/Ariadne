//! Scribus 的 `.sla`：换成和 IDML 一样的页、框、文章和样式，照 IDML 画。
//!
//! 坐标的单位都是磅，往右、往下是正的；每个对象从自己的左上角起，绕着它转。

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::sync::Arc;

use base64::Engine as _;
use specular_core::Source;
use specular_decode::{Result, Session};
use specular_drawpage::kurbo::{BezPath, Ellipse, PathEl, Point, Rect, RoundedRect, Shape as _};

use super::page::numbers;
use super::text::PAGE;
use super::{Press, beside, bind, parse};
use crate::office::draw::measure;
use crate::office::xml::{El, Node};

/// 控制字符换成的字，XML 里能写。
const HELD: u32 = 0xE000;
const DEEPEST: u8 = 24;

/// 不是 Scribus 的返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let press = Press::start();
    let mut b = source.bytes().to_vec();
    if b.starts_with(&[0x1F, 0x8B]) {
        let mut all = Vec::new();
        let most = flate2::read::MultiGzDecoder::new(&b[..]).take(super::MOST as u64);
        // 末尾断了的，前面的照样看。
        let _ = { most }.read_to_end(&mut all);
        b = all;
    }
    let words = String::from_utf8_lossy(&b);
    let head = words.get(..words.len().min(4096)).unwrap_or(&words);
    if !head.contains("<SCRIBUS") {
        return None;
    }
    if !head.contains("<SCRIBUSUTF8NEW") {
        return Some(Err(crate::told(t!("不支持此文件所用的格式版本"))));
    }
    let Some(root) = parse(&held(&words)) else {
        return Some(Err(crate::broken()));
    };
    let path = source.path().to_path_buf();
    let near = move |name: &str| beside(&path, name);
    let (made, told) = idml(&root, &near);
    Some(bind(source, press, &made, &|_| None, told))
}

/// 旧版本把分段、换行写成控制字符，XML 读不了，先换掉。
pub(super) fn held(text: &str) -> String {
    let odd = |n: u32| n < 32 && !matches!(n, 9 | 10 | 13);
    let put = |n: u32| char::from_u32(HELD + n).unwrap_or(' ');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(|c: char| c == '&' || odd(c as u32)) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if !rest.starts_with('&') {
            out.push(put(u32::from(rest.as_bytes()[0])));
            rest = &rest[1..];
            continue;
        }
        let end = rest.bytes().take(12).position(|b| b == b';');
        let n = end.and_then(|e| {
            let n = rest[..e].strip_prefix("&#")?;
            match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => n.parse().ok(),
            }
        });
        match (n, end) {
            // 属性里的回车换行不能直接写，也换掉。
            (Some(n), Some(e)) if n < 32 => {
                out.push(put(n));
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn el(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    let attrs = attrs.iter().map(|a| (a.0.into(), a.1.into())).collect();
    El::new(Node {
        name: name.into(),
        attrs,
        kids,
        text: String::new(),
    })
}

/// 一边想一边添属性的。
struct Made {
    name: &'static str,
    attrs: Vec<(Box<str>, Box<str>)>,
    kids: Vec<El>,
}

impl Made {
    fn new(name: &'static str) -> Made {
        Made {
            name,
            attrs: Vec::new(),
            kids: Vec::new(),
        }
    }

    fn set(&mut self, name: &str, v: impl Into<String>) {
        self.attrs.push((name.into(), v.into().into()));
    }

    fn done(self) -> El {
        El::new(Node {
            name: self.name.into(),
            attrs: self.attrs,
            kids: self.kids,
            text: String::new(),
        })
    }
}

struct Maker<'a> {
    near: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// 颜色、渐变。
    paints: Vec<El>,
    colors: HashSet<String>,
    patterns: HashMap<&'a str, &'a El>,
    /// 图片有多少像素。
    sizes: HashMap<String, Option<(f64, f64)>>,
    stories: Vec<El>,
    /// 每个框的下一个框，按 `ItemID` 或者第几个。
    next: HashMap<String, String>,
    /// 框属于哪一篇。
    story: HashMap<String, String>,
    count: usize,
    rough: usize,
}

/// 换成 IDML 的样子，和要告诉用户的话。
pub(super) fn idml(root: &El, near: &dyn Fn(&str) -> Option<Vec<u8>>) -> (El, Vec<String>) {
    let doc = root.kid("DOCUMENT").cloned().unwrap_or_default();
    let mut m = Maker {
        near,
        paints: Vec::new(),
        colors: HashSet::new(),
        patterns: HashMap::new(),
        sizes: HashMap::new(),
        stories: Vec::new(),
        next: HashMap::new(),
        story: HashMap::new(),
        count: 0,
        rough: 0,
    };
    for p in doc.all("Pattern") {
        if let Some(n) = p.at("Name") {
            m.patterns.insert(n, p);
        }
    }
    let mut out: Vec<El> = Vec::new();
    for c in doc.all("COLOR").chain(root.all("COLOR")) {
        m.color(c);
    }
    let mut layers: Vec<&El> = doc.all("LAYERS").collect();
    layers.sort_by_key(|l| l.num("LEVEL").unwrap_or(0.0) as i64);
    for l in layers {
        let shown = if l.at("SICHTBAR") == Some("0") {
            "false"
        } else {
            "true"
        };
        let id = format!("L{}", l.at("NUMMER").unwrap_or("0"));
        out.push(el(
            "Layer",
            &[("Self", &id), ("Visible", shown)],
            Vec::new(),
        ));
        m.rough += usize::from(l.num("TRANS").is_some_and(|t| t < 0.999));
    }
    out.push(m.defaults(&doc));
    let styles = doc.all("STYLE").chain(doc.all("CHARSTYLE"));
    for s in styles {
        out.push(m.style(s));
    }

    let own: Vec<&El> = doc.all("PAGEOBJECT").collect();
    let base: Vec<&El> = doc.all("MASTEROBJECT").collect();
    m.threads(&own, "");
    m.threads(&base, "m");
    // 同一排的页是一个跨页。
    let mut rows: Vec<(f64, Vec<El>)> = Vec::new();
    let mut row = Vec::new();
    let names = names(&doc);
    for (i, p) in doc.all("PAGE").enumerate() {
        let y = p.num("PAGEYPOS").unwrap_or(0.0);
        let name = names.get(i).cloned().unwrap_or_default();
        let made = page(p, &format!("p{i}"), &name);
        match rows.last_mut() {
            Some(r) if (r.0 - y).abs() < 1.0 => r.1.push(made),
            _ => rows.push((y, vec![made])),
        }
        row.push(rows.len() - 1);
    }
    for (i, e) in own.iter().enumerate() {
        let page = e.num("OwnPage").filter(|p| *p >= 0.0);
        let at = page.and_then(|p| row.get(p as usize)).copied();
        let made = m.item(e, &key("", e, i), 0);
        if let (Some(r), Some(e)) = (rows.get_mut(at.unwrap_or(0)), made) {
            r.1.push(e);
        }
    }
    for (i, p) in doc.all("MASTERPAGE").enumerate() {
        let name = p.at("NAM").unwrap_or("");
        let mut kids = vec![page(p, &format!("mp{i}"), "")];
        for (i, e) in base.iter().enumerate() {
            if e.at("OnMasterPage") == Some(name) {
                kids.extend(m.item(e, &key("m", e, i), 0));
            }
        }
        out.push(el("MasterSpread", &[("Self", name)], kids));
    }
    let spreads = rows.into_iter().map(|r| el("Spread", &[], r.1));
    out.extend(spreads);
    out.append(&mut m.stories);
    out.append(&mut m.paints);
    let mut told = Vec::new();
    if m.rough > 0 {
        told.push(tf!("{n} 处格式以近似效果显示", n = m.rough));
    }
    (el("Document", &[], out), told)
}

/// 一个对象叫什么：有号码的用号码，旧文件按先后。
fn key(kind: &str, e: &El, index: usize) -> String {
    match e.at("ItemID") {
        Some(id) => format!("{kind}{id}"),
        None => format!("{kind}{index}"),
    }
}

fn shift(x: f64, y: f64) -> String {
    format!("1 0 0 1 {x} {y}")
}

fn page(p: &El, id: &str, name: &str) -> El {
    let num = |n: &str| p.num(n).unwrap_or(0.0);
    let wide = p.num("PAGEWIDTH").or(p.num("PAGEWITH")).unwrap_or(595.0);
    let bounds = format!("0 0 {} {wide}", p.num("PAGEHEIGHT").unwrap_or(842.0));
    let attrs = [
        ("Self", id),
        ("Name", name),
        ("GeometricBounds", &bounds),
        ("ItemTransform", &shift(num("PAGEXPOS"), num("PAGEYPOS"))),
        ("AppliedMaster", p.at("MNAM").unwrap_or("")),
    ];
    el("Page", &attrs, Vec::new())
}

/// 每一页的页码，照各节的写法。
fn names(doc: &El) -> Vec<String> {
    let count = doc.all("PAGE").count();
    let mut out: Vec<String> = (1..=count).map(|n| n.to_string()).collect();
    for s in doc
        .down("Sections")
        .into_iter()
        .flat_map(|s| s.all("Section"))
    {
        let num = |n: &str| s.num(n).unwrap_or(0.0).clamp(0.0, 1e6) as usize;
        if s.at("Active") == Some("0") {
            continue;
        }
        let (from, to) = (num("From"), num("To"));
        for (i, page) in out.iter_mut().enumerate().take(to + 1).skip(from) {
            let n = match s.at("Reversed") {
                Some("1") => (to - i + num("Start")) as u32,
                _ => (i - from + num("Start")) as u32,
            };
            let format = match s.at("Type").unwrap_or("") {
                "Type_i_ii_iii" => "i",
                "Type_I_II_III" => "I",
                "Type_a_b_c" => "a",
                "Type_A_B_C" => "A",
                _ => "1",
            };
            *page = match s.at("Type") {
                Some("Type_None") => String::new(),
                _ => super::text::number(n, format),
            };
        }
    }
    out
}

/// 横着、竖着放大多少，转多少度，再挪到哪。
fn place([x, y]: [f64; 2], turn: f64, [kx, ky]: [f64; 2]) -> String {
    let (s, c) = turn.to_radians().sin_cos();
    format!("{} {} {} {} {x} {y}", c * kx, s * kx, -s * ky, c * ky)
}

/// 旧文件里的一串点：四个一组，起点、它的把手、终点、它的把手。
fn points(v: &str) -> BezPath {
    let v = numbers(v);
    let mut p = BezPath::new();
    let mut last = None;
    for g in v.as_chunks::<8>().0 {
        // 分开两段的记号。
        if g[0] > 900_000.0 {
            if last.is_some() {
                p.close_path();
            }
            last = None;
            continue;
        }
        let at = |i: usize| Point::new(g[i], g[i + 1]);
        if last != Some(at(0)) {
            p.move_to(at(0));
        }
        p.curve_to(at(2), at(6), at(4));
        last = Some(at(4));
    }
    p
}

/// 一个对象的轮廓。
fn outline(e: &El, (w, h): (f64, f64)) -> BezPath {
    let own = e.at("path").filter(|p| !p.trim().is_empty());
    if let Some(p) = own.and_then(|p| BezPath::from_svg(p).ok()) {
        return p;
    }
    let old = points(e.at("POCOOR").unwrap_or(""));
    if !old.is_empty() {
        return old;
    }
    let r = Rect::new(0.0, 0.0, w, h);
    match e.at("FRTYPE") {
        Some("1") => Ellipse::from_rect(r).to_path(0.05),
        Some("2") => {
            let round = e.num("RADRECT").unwrap_or(0.0).abs();
            RoundedRect::from_rect(r, round).to_path(0.05)
        }
        _ => r.to_path(0.05),
    }
}

/// 写成 IDML 的路径。`open` 是没有合上的也不算合上。
fn geometry(p: &BezPath, open: bool) -> El {
    // 每段：合没合上，每个点和它前后的两个把手。
    let mut lines: Vec<(bool, Vec<[Point; 3]>)> = Vec::new();
    for e in p.elements() {
        let last = lines.last_mut();
        match (*e, last) {
            (PathEl::MoveTo(a), _) => lines.push((false, vec![[a; 3]])),
            (PathEl::LineTo(a), Some(l)) => l.1.push([a; 3]),
            (PathEl::QuadTo(a, b), Some(l)) => {
                let Some(from) = l.1.last_mut() else { continue };
                from[2] = from[1] + (a - from[1]) * (2.0 / 3.0);
                l.1.push([b + (a - b) * (2.0 / 3.0), b, b]);
            }
            (PathEl::CurveTo(a, b, c), Some(l)) => {
                let Some(from) = l.1.last_mut() else { continue };
                from[2] = a;
                l.1.push([b, c, c]);
            }
            (PathEl::ClosePath, Some(l)) => l.0 = true,
            _ => {}
        }
    }
    let say = |p: Point| format!("{} {}", p.x, p.y);
    let one = |(closed, mut points): (bool, Vec<[Point; 3]>)| {
        let ends = (points.first().copied(), points.last().copied());
        let mut closed = closed;
        // 回到了起点的，两头并成一个点。
        if let (Some(a), Some(b)) = ends
            && points.len() > 2
            && (a[1] - b[1]).hypot() < 1e-3
        {
            points.pop();
            points[0][0] = b[0];
            closed = true;
        }
        let point = |p: &[Point; 3]| {
            let attrs = [
                ("Anchor", &*say(p[1])),
                ("LeftDirection", &say(p[0])),
                ("RightDirection", &say(p[2])),
            ];
            el("PathPointType", &attrs, Vec::new())
        };
        let array = el("PathPointArray", &[], points.iter().map(point).collect());
        let left = if open && !closed { "true" } else { "false" };
        el("GeometryPathType", &[("PathOpen", left)], vec![array])
    };
    let all = lines.into_iter().map(one).collect();
    el("PathGeometry", &[], all)
}

/// 字体的全名拆成一家和样式：`DejaVu Sans Bold Oblique`。
fn font(full: &str) -> (String, String) {
    const STYLES: [&str; 30] = [
        "regular",
        "bold",
        "italic",
        "oblique",
        "roman",
        "book",
        "light",
        "medium",
        "semibold",
        "demibold",
        "demi",
        "semi",
        "extrabold",
        "ultrabold",
        "extra",
        "ultra",
        "extralight",
        "ultralight",
        "thin",
        "hairline",
        "black",
        "heavy",
        "condensed",
        "semicondensed",
        "extracondensed",
        "narrow",
        "expanded",
        "extended",
        "normal",
        "slanted",
    ];
    let words: Vec<&str> = full.split_whitespace().collect();
    let style = |w: &&&str| {
        let w = w.to_lowercase();
        w.split('-').all(|p| STYLES.contains(&p))
    };
    let n = words.iter().rev().take_while(style).count();
    // 一家的名字至少留一个词。
    let at = (words.len() - n).max(1).min(words.len());
    (words[..at].join(" "), words[at..].join(" "))
}

impl<'a> Maker<'a> {
    fn color(&mut self, c: &El) {
        let Some(name) = c.at("NAME") else { return };
        let num = |n: &str| c.num(n).unwrap_or(0.0);
        let part = |s: &str, i: usize| {
            let v = s.get(1 + i * 2..3 + i * 2);
            f64::from(v.and_then(|v| u8::from_str_radix(v, 16).ok()).unwrap_or(0))
        };
        let (space, v) = match (c.at("SPACE"), c.at("CMYK"), c.at("RGB")) {
            (Some("CMYK"), ..) => ("CMYK", ["C", "M", "Y", "K"].map(num).to_vec()),
            (Some("RGB"), ..) => ("RGB", ["R", "G", "B"].map(num).to_vec()),
            (Some("LAB"), ..) => ("LAB", vec![num("L"), num("A"), num("B")]),
            (_, Some(k), _) => ("CMYK", [0, 1, 2, 3].map(|i| part(k, i) / 2.55).to_vec()),
            (.., Some(k)) => ("RGB", [0, 1, 2].map(|i| part(k, i)).to_vec()),
            _ => return,
        };
        let v: Vec<String> = v.iter().map(f64::to_string).collect();
        let id = format!("Color/{name}");
        let attrs = [
            ("Self", &*id),
            ("Space", space),
            ("ColorValue", &v.join(" ")),
        ];
        self.paints.push(el("Color", &attrs, Vec::new()));
        self.colors.insert(name.to_owned());
    }

    /// 颜色表里的一种；没有颜色是 `n`。
    fn paint(&self, name: Option<&str>) -> String {
        match name {
            Some(n) if self.colors.contains(n) => format!("Color/{n}"),
            Some("Black") => "Color/Black".into(),
            Some("White") => "Color/Paper".into(),
            _ => "n".into(),
        }
    }

    /// 文档的默认字体。
    fn defaults(&self, doc: &El) -> El {
        let (family, style) = font(doc.at("DFONT").unwrap_or("Arial Regular"));
        let size = doc.at("DSIZE").unwrap_or("12");
        let attrs = [
            ("AppliedFont", &*family),
            ("FontStyle", &style),
            ("PointSize", size),
            ("FillColor", "Color/Black"),
            ("StrokeColor", "n"),
        ];
        el("TextDefault", &attrs, Vec::new())
    }

    /// 一个字的样子。
    fn letters(&self, e: &El, m: &mut Made) {
        let num = |n: &str| e.num(n);
        if let Some(f) = e.at("FONT").filter(|f| !f.is_empty()) {
            let (family, style) = font(f);
            m.set("AppliedFont", family);
            m.set("FontStyle", style);
        }
        if let Some(s) = num("FONTSIZE").or(num("CSIZE")) {
            m.set("PointSize", s.to_string());
        }
        if let Some(c) = e.at("FCOLOR").or(e.at("CCOLOR")) {
            m.set("FillColor", self.paint(Some(c)));
        }
        if let Some(s) = num("FSHADE").or(num("CSHADE")) {
            m.set("FillTint", s.to_string());
        }
        for (from, to, k) in [
            ("SCALEH", "HorizontalScale", 1.0),
            ("SCALEV", "VerticalScale", 1.0),
            ("KERN", "Tracking", 10.0),
        ] {
            if let Some(v) = num(from) {
                m.set(to, (v * k).to_string());
            }
        }
        if let Some(v) = num("BASEO").filter(|v| *v != 0.0) {
            let size = num("FONTSIZE").unwrap_or(12.0);
            m.set("BaselineShift", (v * size / 100.0).to_string());
        }
        let old = num("CSTYLE").map_or(0, |v| v as u32);
        let Some(all) = e.at("FEATURES").or((old > 0).then_some("")) else {
            return;
        };
        let has = |name: &str, bit: u32| all.split_whitespace().any(|f| f == name) || old & bit > 0;
        let on = |v: bool| if v { "true" } else { "false" };
        let under = has("underline", 8) || has("underlinewords", 512);
        m.set("Underline", on(under));
        m.set("StrikeThru", on(has("strike", 16)));
        let position = match () {
            () if has("superscript", 1) => "Superscript",
            () if has("subscript", 2) => "Subscript",
            () => "Normal",
        };
        m.set("Position", position);
        let caps = match () {
            () if has("allcaps", 32) => "AllCaps",
            () if has("smallcaps", 64) => "SmallCaps",
            () => "Normal",
        };
        m.set("Capitalization", caps);
        if has("outline", 4) {
            m.set("FillColor", "n");
            m.set("StrokeColor", self.paint(e.at("SCOLOR").or(Some("Black"))));
            m.set("StrokeWeight", "0.4");
        }
    }

    /// 一段的样子。
    fn lines(&self, e: &El, m: &mut Made) {
        if let Some(a) = e.at("ALIGN") {
            m.set(
                "Justification",
                match a {
                    "1" => "CenterAlign",
                    "2" => "RightAlign",
                    "3" => "LeftJustified",
                    "4" => "FullyJustified",
                    _ => "LeftAlign",
                },
            );
        }
        // 行距是固定的，还是跟着字的大小。
        match (e.at("LINESPMode"), e.at("LINESP")) {
            (Some("0") | None, Some(v)) => m.set("Leading", v),
            (Some("1"), _) => m.set("Leading", "Auto"),
            _ => {}
        }
        for (from, to) in [
            ("VOR", "SpaceBefore"),
            ("NACH", "SpaceAfter"),
            ("INDENT", "LeftIndent"),
            ("RMARGIN", "RightIndent"),
            ("FIRST", "FirstLineIndent"),
        ] {
            if let Some(v) = e.at(from) {
                m.set(to, v);
            }
        }
        if e.at("DROP") == Some("1") {
            m.set("DropCapCharacters", "1");
            m.set("DropCapLines", e.at("DROPLIN").unwrap_or("2"));
        }
        let mut more = Vec::new();
        if e.at("BULLET") == Some("1") {
            m.set("BulletsAndNumberingListType", "BulletList");
            let sign = e.at("BULLETSTR").and_then(|s| s.chars().next());
            let sign = u32::from(sign.unwrap_or('\u{2022}')).to_string();
            let attrs = [("BulletCharacterValue", &*sign)];
            more.push(el("BulletChar", &attrs, Vec::new()));
        } else if e.at("Numeration") == Some("1") {
            m.set("BulletsAndNumberingListType", "NumberedList");
            let level = e.num("NumerationLevel").unwrap_or(0.0) + 1.0;
            m.set("NumberingLevel", level.to_string());
            m.set("AppliedNumberingList", e.at("NumerationName").unwrap_or(""));
            let sign = e.at("NumerationSuffix").unwrap_or(".");
            let head = e.at("NumerationPrefix").unwrap_or("");
            m.set("NumberingExpression", format!("{head}^#{sign}^t"));
            m.set("NumberingStartAt", e.at("NumerationStart").unwrap_or("1"));
        } else if e.at("BULLET").is_some() || e.at("Numeration").is_some() {
            m.set("BulletsAndNumberingListType", "NoList");
        }
        let say = |name: &str, v: &str| {
            El::new(Node {
                name: name.into(),
                attrs: Vec::new(),
                kids: Vec::new(),
                text: v.to_owned(),
            })
        };
        let stops: Vec<El> = e
            .all("Tabs")
            .map(|t| {
                let kind = match t.at("Type") {
                    Some("1") => "RightAlign",
                    Some("2" | "3") => "CharacterAlign",
                    Some("4") => "CenterAlign",
                    _ => "LeftAlign",
                };
                let sign = if t.at("Type") == Some("3") { "," } else { "." };
                let kids = vec![
                    say("Alignment", kind),
                    say("AlignmentCharacter", sign),
                    say("Leader", t.at("Fill").unwrap_or("")),
                    say("Position", t.at("Pos").unwrap_or("0")),
                ];
                el("ListItem", &[], kids)
            })
            .collect();
        if !stops.is_empty() {
            more.push(el("TabList", &[], stops));
        }
        if !more.is_empty() {
            m.kids.push(el("Properties", &[], more));
        }
    }

    fn style(&self, s: &El) -> El {
        let line = s.is("STYLE");
        let mut m = Made::new(if line {
            "ParagraphStyle"
        } else {
            "CharacterStyle"
        });
        let name = s.at("NAME").or(s.at("CNAME")).unwrap_or("");
        let up = if line {
            s.at("PARENT")
        } else {
            s.at("CPARENT")
        };
        let own = |n: &str| {
            if line {
                format!("P/{n}")
            } else {
                format!("C/{n}")
            }
        };
        m.set("Self", own(name));
        let first = s.at("DefaultStyle") == Some("1");
        if first {
            // 没写用哪种样式的，都用这种。
            m.set("Default", "true");
        }
        match up.filter(|u| !u.is_empty() && *u != name) {
            Some(u) => m.set("BasedOn", own(u)),
            None if line && !first => m.set("BasedOn", "P/Default Paragraph Style"),
            None => {}
        }
        self.letters(s, &mut m);
        if line {
            self.lines(s, &mut m);
        }
        m.done()
    }

    /// 把前后相连的框连起来，每一串写成一篇文章。
    fn threads(&mut self, all: &[&'a El], kind: &str) {
        let mut by: HashMap<String, &El> = HashMap::new();
        let mut heads: Vec<String> = Vec::new();
        let mut list: Vec<(String, &El)> = Vec::new();
        for (i, e) in all.iter().enumerate() {
            nested(e, key(kind, e, i), 0, &mut list);
        }
        let mut after = HashSet::new();
        for (id, e) in &list {
            by.insert(id.clone(), e);
            heads.push(id.clone());
            let next = e.at("NEXTITEM").filter(|n| !matches!(*n, "-1" | "0" | ""));
            // 旧文件按先后数，第 0 个也可以是下一个。
            let next = next.or(e
                .at("NEXTITEM")
                .filter(|n| *n == "0" && e.at("ItemID").is_none()));
            if let Some(n) = next {
                let n = format!("{kind}{n}");
                after.insert(n.clone());
                self.next.insert(id.clone(), n);
            }
        }
        for head in heads {
            let e = by[&head];
            if after.contains(&head) || !matches!(e.at("PTYPE"), Some("4" | "8" | "17")) {
                continue;
            }
            let mut kids: Vec<El> = Vec::new();
            let mut now = Some(head.clone());
            while let Some(id) = now.filter(|id| !self.story.contains_key(id)) {
                let Some(e) = by.get(&id) else { break };
                self.story.insert(id.clone(), head.clone());
                match e.kid("StoryText") {
                    Some(s) => kids.extend(s.kids.iter().cloned()),
                    None => kids.extend(e.kids.iter().cloned()),
                }
                now = self.next.get(&id).cloned();
            }
            let story = self.tale(&format!("s{head}"), &kids);
            self.stories.push(story);
        }
    }

    /// 一篇文章：`kids` 是一截截的字和分段。
    fn tale(&self, id: &str, kids: &[El]) -> El {
        let mut out: Vec<El> = Vec::new();
        let mut runs: Vec<El> = Vec::new();
        let first = kids.iter().find(|k| k.is("DefaultStyle"));
        let empty = El::default();
        let whole = first.unwrap_or(&empty);
        let close = |runs: &mut Vec<El>, own: &El, last: bool, out: &mut Vec<El>| {
            let mut m = Made::new("ParagraphStyleRange");
            let named = own.at("PARENT").or(whole.at("PARENT"));
            let named = named.filter(|n| !n.is_empty());
            let named = named.unwrap_or("Default Paragraph Style");
            m.set("AppliedParagraphStyle", format!("P/{named}"));
            self.letters(own, &mut m);
            self.lines(own, &mut m);
            // 用整篇的那种样式的，才跟着整篇的写法。
            if own
                .at("PARENT")
                .is_none_or(|p| p.is_empty() || Some(p) == whole.at("PARENT"))
            {
                self.letters(whole, &mut m);
                self.lines(whole, &mut m);
            }
            if !last {
                let end = vec![el("Br", &[], Vec::new())];
                runs.push(el("CharacterStyleRange", &[], end));
            }
            m.kids.append(runs);
            out.push(m.done());
        };
        for k in kids {
            match &*k.name {
                "ITEXT" => {
                    let mut now = String::new();
                    for c in k.at("CH").or(k.at("Unicode")).unwrap_or("").chars() {
                        let held = (c as u32).checked_sub(HELD).filter(|n| *n < 32);
                        match held {
                            Some(5 | 13) => {
                                runs.push(self.run(k, &now));
                                now.clear();
                                close(&mut runs, &empty, false, &mut out);
                            }
                            Some(10 | 28) => now.push('\u{2028}'),
                            Some(4 | 9) => now.push('\t'),
                            Some(24) => now.push('\u{2011}'),
                            Some(29) => now.push('\u{A0}'),
                            Some(30) => now.push(PAGE),
                            Some(_) => {}
                            None => now.push(c),
                        }
                    }
                    if !now.is_empty() {
                        runs.push(self.run(k, &now));
                    }
                }
                "para" => close(&mut runs, k, false, &mut out),
                "trail" => close(&mut runs, k, true, &mut out),
                "tab" => runs.push(self.run(k, "\t")),
                "breakline" => runs.push(self.run(k, "\u{2028}")),
                "nbspace" => runs.push(self.run(k, "\u{A0}")),
                "nbhyphen" => runs.push(self.run(k, "\u{2011}")),
                "zwspace" => runs.push(self.run(k, "\u{200B}")),
                "zwnbspace" => runs.push(self.run(k, "\u{2060}")),
                "breakcol" | "breakframe" => {
                    let to = if k.is("breakcol") {
                        "NextColumn"
                    } else {
                        "NextFrame"
                    };
                    close(&mut runs, &empty, true, &mut out);
                    let ends = [("ParagraphBreakType", to)];
                    runs.push(el("CharacterStyleRange", &ends, Vec::new()));
                }
                "var" if k.at("name") == Some("pgno") => {
                    runs.push(self.run(k, &PAGE.to_string()));
                }
                _ => {}
            }
        }
        if !runs.is_empty() {
            close(&mut runs, &empty, true, &mut out);
        }
        el("Story", &[("Self", id)], out)
    }

    fn run(&self, e: &El, text: &str) -> El {
        let mut m = Made::new("CharacterStyleRange");
        if let Some(p) = e.at("CPARENT").filter(|p| !p.is_empty()) {
            m.set("AppliedCharacterStyle", format!("C/{p}"));
        }
        self.letters(e, &mut m);
        m.kids.push(El::new(Node {
            name: "Content".into(),
            attrs: Vec::new(),
            kids: Vec::new(),
            text: text.to_owned(),
        }));
        m.done()
    }

    /// 一个对象，连里面的。
    fn item(&mut self, e: &El, id: &str, deep: u8) -> Option<El> {
        let num = |n: &str| e.num(n).unwrap_or(0.0);
        let (w, h) = (num("WIDTH").max(0.0), num("HEIGHT").max(0.0));
        let at = match (deep, e.num("gXpos"), e.num("gYpos")) {
            (1.., Some(x), Some(y)) => [x, y],
            _ => [num("XPOS"), num("YPOS")],
        };
        let turn = num("ROT");
        let kind = e.at("PTYPE").unwrap_or("");
        if deep > DEEPEST {
            return None;
        }
        let inner: Vec<&El> = match kind {
            "12" => e.all("PAGEOBJECT").collect(),
            "11" => {
                let p = e.at("pattern").and_then(|p| self.patterns.get(p)).copied();
                p.map(|p| p.all("PatternItem").collect())
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };
        if matches!(kind, "11" | "12") {
            let size = match kind {
                "12" => [num("groupWidth"), num("groupHeight")],
                _ => {
                    let p = e.at("pattern").and_then(|p| self.patterns.get(p));
                    ["width", "height"].map(|n| p.and_then(|p| p.num(n)).unwrap_or(0.0))
                }
            };
            let k = |own: f64, base: f64| {
                if base > 0.0 && own > 0.0 {
                    own / base
                } else {
                    1.0
                }
            };
            let mut m = Made::new("Group");
            m.set("Self", id);
            m.set(
                "ItemTransform",
                place(at, turn, [k(w, size[0]), k(h, size[1])]),
            );
            self.around(e, &mut m);
            for (i, k) in inner.into_iter().enumerate() {
                let own = inside(id, k, i);
                m.kids.extend(self.item(k, &own, deep + 1));
            }
            return Some(m.done());
        }
        if kind == "16" {
            return Some(self.table(e, id, place(at, turn, [1.0; 2])));
        }
        let line = matches!(kind, "5" | "7" | "8");
        let path = match kind {
            "5" => {
                let mut p = BezPath::new();
                p.move_to((0.0, 0.0));
                p.line_to((w, 0.0));
                p
            }
            _ => outline(e, (w, h)),
        };
        let mut m = Made::new(match kind {
            "4" | "17" => "TextFrame",
            _ if line => "GraphicLine",
            _ => "Polygon",
        });
        m.set("Self", id);
        m.set("ItemTransform", place(at, turn, [1.0; 2]));
        let mut own = vec![geometry(&path, line)];
        self.around(e, &mut m);
        self.fill(e, (w, h), &mut m);
        self.edge(e, &mut m, &mut own);
        if !own.is_empty() {
            m.kids.push(el("Properties", &[], own));
        }
        let clear = |v: f64| {
            let v = ((1.0 - v) * 100.0).to_string();
            let set = el("BlendingSetting", &[("Opacity", &v)], Vec::new());
            vec![set]
        };
        let faded = |n: &str| e.num(n).filter(|v| *v > 0.0 && *v <= 1.0);
        if let Some(v) = faded("TransValue") {
            m.kids.push(el("FillTransparencySetting", &[], clear(v)));
            if kind == "2" {
                m.kids.push(el("ContentTransparencySetting", &[], clear(v)));
            }
        }
        if let Some(v) = faded("TransValueS") {
            m.kids.push(el("StrokeTransparencySetting", &[], clear(v)));
        }
        match kind {
            "4" | "17" => {
                self.words(e, id, &mut m);
            }
            "8" => {
                let story = self.story.get(id).cloned().unwrap_or_default();
                let of = [("ParentStory", &*format!("s{story}"))];
                m.kids.push(el("TextPath", &of, Vec::new()));
            }
            "2" => {
                let made = self.image(e, (w, h));
                m.kids.extend(made);
            }
            // 公式和三维视图要另外的程序才画得出来。
            "9" | "10" => m.kids.push(el("MediaItem", &[], Vec::new())),
            _ => {}
        }
        Some(m.done())
    }

    /// 在哪一层，字绕不绕开它。
    fn around(&self, e: &El, m: &mut Made) {
        m.set("ItemLayer", format!("L{}", e.at("LAYER").unwrap_or("0")));
        let mode = match e.at("TEXTFLOWMODE") {
            Some("1" | "3" | "4") => "Contour",
            Some("2") => "BoundingBoxTextWrap",
            None if e.at("TEXTFLOW") == Some("1") => "Contour",
            _ => return,
        };
        let wrap = [("TextWrapMode", mode)];
        m.kids.push(el("TextWrapPreference", &wrap, Vec::new()));
    }

    fn fill(&mut self, e: &El, (w, h): (f64, f64), m: &mut Made) {
        let num = |n: &str| e.num(n).unwrap_or(0.0);
        let kind = e.at("GRTYP").unwrap_or("0");
        let stops: Vec<El> = e
            .all("CSTOP")
            .map(|s| {
                let at = (s.num("RAMP").unwrap_or(0.0) * 100.0).to_string();
                let color = self.tinted(s.at("NAME"), s.num("SHADE"));
                let attrs = [("Location", &*at), ("StopColor", &*color)];
                el("GradientStop", &attrs, Vec::new())
            })
            .collect();
        if kind == "0" || stops.is_empty() {
            m.set("FillColor", self.paint(e.at("PCOLOR")));
            m.set("FillTint", e.at("SHADE").unwrap_or("100"));
            // 花纹填的，只有底色。
            self.rough += usize::from(kind == "8");
            return;
        }
        let round = matches!(kind, "5" | "7" | "10" | "13");
        let (from, to) = match kind {
            "1" => ([0.0, h / 2.0], [w, h / 2.0]),
            "2" => ([w / 2.0, 0.0], [w / 2.0, h]),
            "3" => ([0.0, 0.0], [w, h]),
            "4" => ([0.0, h], [w, 0.0]),
            "5" => ([w / 2.0, h / 2.0], [w.max(h), h / 2.0]),
            _ => (
                [num("GRSTARTX"), num("GRSTARTY")],
                [num("GRENDX"), num("GRENDY")],
            ),
        };
        self.rough += usize::from(!matches!(kind, "1" | "2" | "3" | "4" | "5" | "6" | "7"));
        self.count += 1;
        let id = format!("Gradient/{}", self.count);
        let name = if round { "Radial" } else { "Linear" };
        let made = el("Gradient", &[("Self", &id), ("Type", name)], stops);
        self.paints.push(made);
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        m.set("FillColor", id);
        m.set("GradientFillStart", format!("{} {}", from[0], from[1]));
        m.set("GradientFillLength", dx.hypot(dy).max(0.01).to_string());
        m.set(
            "GradientFillAngle",
            (-dy.atan2(dx).to_degrees()).to_string(),
        );
    }

    /// 淡一点的颜色，另记一种。
    fn tinted(&mut self, name: Option<&str>, shade: Option<f64>) -> String {
        let own = self.paint(name);
        let Some(s) = shade.filter(|s| *s < 99.9) else {
            return own;
        };
        self.count += 1;
        let id = format!("Tint/{}", self.count);
        let v = s.to_string();
        let attrs = [("Self", &*id), ("BaseColor", &*own), ("TintValue", &*v)];
        self.paints.push(el("Tint", &attrs, Vec::new()));
        id
    }

    fn edge(&mut self, e: &El, m: &mut Made, own: &mut Vec<El>) {
        // 沿着路径的字，路径本身可以不画。
        if e.at("PTYPE") == Some("8") && e.at("PLTSHOW") != Some("1") {
            return;
        }
        let wide = e.num("PWIDTH").unwrap_or(1.0);
        m.set("StrokeColor", self.paint(e.at("PCOLOR2")));
        m.set("StrokeTint", e.at("SHADE2").unwrap_or("100"));
        // 零宽的线在屏幕上还是一条细线。
        m.set(
            "StrokeWeight",
            if wide > 0.0 { wide } else { 0.25 }.to_string(),
        );
        self.rough += usize::from(e.at("NAMEDLST").is_some_and(|n| !n.is_empty()));
        let k = wide.max(0.25);
        let dash: Option<Vec<f64>> = match e.at("PLINEART") {
            Some("2") => Some(vec![4.0, 2.0]),
            Some("3") => Some(vec![1.0, 2.0]),
            Some("4") => Some(vec![4.0, 2.0, 1.0, 2.0]),
            Some("5") => Some(vec![4.0, 2.0, 1.0, 2.0, 1.0, 2.0]),
            _ => None,
        };
        let dash = dash.map(|d| d.iter().map(|v| v * k).collect());
        let free = numbers(e.at("DASHS").unwrap_or(""));
        let free = Some(free).filter(|d| d.iter().sum::<f64>() > 0.0);
        if let Some(d) = free.or(dash) {
            m.set("StrokeType", "StrokeStyle/Dashed");
            let d: Vec<String> = d.iter().map(f64::to_string).collect();
            own.push(El::new(Node {
                name: "StrokeDashAndGap".into(),
                attrs: Vec::new(),
                kids: Vec::new(),
                text: d.join(" "),
            }));
        }
        m.set(
            "EndCap",
            match e.at("PLINEEND") {
                Some("16") => "ProjectingEndCap",
                Some("32") => "RoundEndCap",
                _ => "ButtEndCap",
            },
        );
        m.set(
            "EndJoin",
            match e.at("PLINEJOIN") {
                Some("64") => "BevelEndJoin",
                Some("128") => "RoundEndJoin",
                _ => "MiterEndJoin",
            },
        );
        let tip = |n: &str| e.num(n).is_some_and(|v| v > 0.0);
        for (from, to) in [
            ("startArrowIndex", "LeftLineEnd"),
            ("endArrowIndex", "RightLineEnd"),
        ] {
            if tip(from) {
                m.set(to, "TriangleArrowHead");
            }
        }
    }

    /// 文本框里怎么排。
    fn words(&self, e: &El, id: &str, m: &mut Made) {
        let story = self.story.get(id).cloned().unwrap_or_default();
        m.set("ParentStory", format!("s{story}"));
        if let Some(n) = self.next.get(id) {
            m.set("NextTextFrame", n.clone());
        }
        let back = self.next.iter().find(|n| n.1 == id);
        if let Some((b, _)) = back {
            m.set("PreviousTextFrame", b.clone());
        }
        let num = |n: &str| e.num(n).unwrap_or(0.0);
        let edges = ["TEXTRA", "EXTRA", "BEXTRA", "REXTRA"].map(num);
        let edges = edges.map(|v| v.to_string()).join(" ");
        let mut p = Made::new("TextFramePreference");
        p.set("InsetSpacing", edges);
        p.set("TextColumnCount", e.at("COLUMNS").unwrap_or("1"));
        p.set("TextColumnGutter", e.at("COLGAP").unwrap_or("0"));
        let to = match e.at("VAlign").or(e.at("VALIGN")) {
            Some("1") => "CenterAlign",
            Some("2") => "BottomAlign",
            _ => "TopAlign",
        };
        p.set("VerticalJustification", to);
        if e.at("FLOP") == Some("2") {
            p.set("FirstBaselineOffset", "LeadingOffset");
        }
        m.kids.push(p.done());
    }

    fn image(&mut self, e: &El, (w, h): (f64, f64)) -> Option<El> {
        let num = |n: &str, or: f64| e.num(n).unwrap_or(or);
        let file = e.at("PFILE").unwrap_or("");
        let own = e.at("ImageData").filter(|d| !d.is_empty());
        if file.is_empty() && own.is_none() {
            return None;
        }
        let mut kids = Vec::new();
        let mut size = None;
        if let Some(b) = own.and_then(inline) {
            size = measure(&b);
            let text = base64::engine::general_purpose::STANDARD.encode(&b);
            kids.push(El::new(Node {
                name: "Contents".into(),
                attrs: Vec::new(),
                kids: Vec::new(),
                text,
            }));
        } else if !file.is_empty() {
            let known = self.sizes.get(file).copied();
            size = known.unwrap_or_else(|| {
                let b = (self.near)(&super::file_name(file));
                let size = b.and_then(|b| {
                    let own = measure(&b);
                    own.or_else(|| {
                        let p = crate::pixels::decode_rgba(&super::file_name(file), &b)?;
                        Some((f64::from(p.w), f64::from(p.h)))
                    })
                });
                self.sizes.insert(file.to_owned(), size);
                size
            });
        }
        let (kx, ky) = (num("LOCALSCX", 1.0), num("LOCALSCY", 1.0));
        let mut m = Made::new("Image");
        let mut own = Vec::new();
        if let Some((pw, ph)) = size {
            let (x, y) = (num("LOCALX", 0.0) * kx, num("LOCALY", 0.0) * ky);
            // 按框的大小放的，比例不变的靠左上角。
            let (kx, ky) = match (e.at("SCALETYPE"), e.at("RATIO")) {
                (Some("0"), Some("0")) => (w / pw, h / ph),
                (Some("0"), _) => [(w / pw).min(h / ph); 2].into(),
                _ => (kx, ky),
            };
            let (r, b) = ((pw * kx).to_string(), (ph * ky).to_string());
            let edges = [("Left", "0"), ("Top", "0"), ("Right", &*r), ("Bottom", &*b)];
            own.push(el("GraphicBounds", &edges, Vec::new()));
            m.set(
                "ItemTransform",
                place([x, y], num("LOCALROT", 0.0), [1.0; 2]),
            );
        }
        own.append(&mut kids);
        m.kids.push(el("Properties", &[], own));
        let link = [("LinkResourceURI", file)];
        m.kids.push(el("Link", &link, Vec::new()));
        Some(m.done())
    }

    /// 表格：每格一个文本框，边线另画。
    fn table(&mut self, e: &El, id: &str, at: String) -> El {
        let mut m = Made::new("Group");
        m.set("Self", id);
        m.set("ItemTransform", at);
        self.around(e, &mut m);
        let Some(t) = e.kid("TableData") else {
            m.kids.push(el("MediaItem", &[], Vec::new()));
            return m.done();
        };
        let spots = |at: &str, size: &str| -> Vec<(f64, f64)> {
            let at = numbers(t.at(at).unwrap_or(""));
            let size = numbers(t.at(size).unwrap_or(""));
            at.into_iter().zip(size).collect()
        };
        let xs = spots("ColumnPositions", "ColumnWidths");
        let ys = spots("RowPositions", "RowHeights");
        let back = self.paint(t.at("FillColor"));
        let mut lines = Vec::new();
        for (i, c) in t.all("Cell").enumerate() {
            let n = |name: &str| c.num(name).unwrap_or(0.0).max(0.0) as usize;
            let (col, row) = (n("Column"), n("Row"));
            let far = |span: &str, at: usize, all: &[(f64, f64)]| {
                let last = (at + n(span).max(1) - 1).min(all.len().saturating_sub(1));
                all.get(last).map(|s| s.0 + s.1)
            };
            let (Some(x), Some(y)) = (xs.get(col), ys.get(row)) else {
                continue;
            };
            let (Some(r), Some(b)) = (far("ColumnSpan", col, &xs), far("RowSpan", row, &ys)) else {
                continue;
            };
            let box_ = Rect::new(x.0, y.0, r, b);
            let own = format!("{id}c{i}");
            let story = c.kid("StoryText").map_or(&[][..], |s| &s.kids[..]);
            let story = self.tale(&format!("s{own}"), story);
            self.stories.push(story);
            let mut f = Made::new("TextFrame");
            f.set("Self", &*own);
            f.set("ParentStory", format!("s{own}"));
            let fill = match c.at("FillColor") {
                Some(k) => self.paint(Some(k)),
                None => back.clone(),
            };
            f.set("FillColor", fill);
            f.set("FillTint", c.at("FillShade").unwrap_or("100"));
            let shape = vec![geometry(&box_.to_path(0.1), false)];
            f.kids.push(el("Properties", &[], shape));
            let sides = ["Top", "Left", "Bottom", "Right"];
            let edges = sides.map(|s| c.at(&format!("{s}Padding")).unwrap_or("1"));
            let inset = [("InsetSpacing", &*edges.join(" "))];
            f.kids.push(el("TextFramePreference", &inset, Vec::new()));
            m.kids.push(f.done());
            let ends = [
                [(x.0, y.0), (r, y.0)],
                [(x.0, y.0), (x.0, b)],
                [(x.0, b), (r, b)],
                [(r, y.0), (r, b)],
            ];
            for (side, [from, to]) in sides.iter().zip(ends) {
                let name = format!("TableBorder{side}");
                let border = c.kid(&name).or(t.kid(&name));
                for l in border.into_iter().flat_map(|b| b.all("TableBorderLine")) {
                    let mut p = BezPath::new();
                    p.move_to(from);
                    p.line_to(to);
                    let mut g = Made::new("GraphicLine");
                    g.set("StrokeColor", self.paint(l.at("Color")));
                    g.set("StrokeTint", l.at("Shade").unwrap_or("100"));
                    g.set("StrokeWeight", l.at("Width").unwrap_or("1"));
                    let shape = vec![geometry(&p, true)];
                    g.kids.push(el("Properties", &[], shape));
                    lines.push(g.done());
                }
            }
        }
        m.kids.append(&mut lines);
        m.done()
    }
}

/// 组里面、花纹里面的对象叫什么。
fn inside(id: &str, e: &El, index: usize) -> String {
    match (e.is("PatternItem"), e.at("ItemID")) {
        // 花纹可以用好多次，每次里面的都不一样。
        (false, Some(own)) => {
            let kind = if id.starts_with('m') { "m" } else { "" };
            format!("{kind}{own}")
        }
        _ => format!("{id}g{index}"),
    }
}

/// 连组里面的都列出来。
fn nested<'a>(e: &'a El, id: String, deep: u8, out: &mut Vec<(String, &'a El)>) {
    if deep > DEEPEST {
        return;
    }
    for (i, k) in e.all("PAGEOBJECT").enumerate() {
        nested(k, inside(&id, k, i), deep + 1, out);
    }
    out.push((id, e));
}

/// 存在文件里的图片：压缩过，前面四个字节是原来有多大。
fn inline(text: &str) -> Option<Vec<u8>> {
    let text: String = text.split_whitespace().collect();
    let b = base64::engine::general_purpose::STANDARD
        .decode(text)
        .ok()?;
    let mut out = Vec::new();
    let z = flate2::read::ZlibDecoder::new(b.get(4..)?);
    z.take(1 << 30).read_to_end(&mut out).ok()?;
    (!out.is_empty()).then_some(out)
}
