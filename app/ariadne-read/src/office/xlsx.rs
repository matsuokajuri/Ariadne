//! 读 .xlsx 这一类工作簿。格子是流着读的，几十万行也不用先建一棵大树。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use specular_drawpage::kurbo::Rect;

use super::art::{Art, Studio};
use super::draw::{Color, ColorMap, EMU, Kit, Look, Theme};
use super::format;
use super::formula::Formula;
use super::grid::{
    Across, Anchor, Area, Book, Cell, Column, Dash, Diff, Down, Drawn, Edge, Empty, Face, Fill,
    Note, Phrase, Picture, Row, Spark, Style, Tab, Table, Thing, Value, Written,
};
use super::incell::{self, Extra, Shelf};
use super::looks::{self, Pivot};
use super::rules::{Axis, Mark3, Rule, Test, TextTest, icon_set};
use super::xml::{El, Package, Rels, number, truth};
use crate::page::Rgba;

/// 主题颜色在表格里的编号。
const THEME: [&str; 12] = [
    "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

/// 老式的 56 种颜色，从 8 号起。
pub const PALETTE: [u32; 56] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000,
    0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366,
    0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00,
    0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99,
    0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900,
    0xFF6600, 0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366,
    0x333399, 0x333333,
];

fn rgb(v: u32) -> Rgba {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]
}

pub struct Colors<'a> {
    pub theme: &'a Theme,
    pub palette: Vec<Rgba>,
}

impl Colors<'_> {
    pub fn theme(&self, i: usize) -> Color {
        THEME
            .get(i)
            .and_then(|n| self.theme.colors.get(*n))
            .copied()
            .unwrap_or(Color::BLACK)
    }

    pub fn indexed(&self, i: usize) -> Option<Rgba> {
        match i {
            0..=7 => Some(rgb(PALETTE[i])),
            8..=63 => self.palette.get(i - 8).copied(),
            // 64、65 是系统的前景色和背景色。
            _ => None,
        }
    }

    fn get(&self, at: &dyn Fn(&str) -> Option<String>) -> Option<Rgba> {
        let base = if let Some(c) = at("rgb") {
            Color::hex(&c)?
        } else if let Some(t) = at("theme").and_then(|t| t.parse().ok()) {
            self.theme(t)
        } else {
            let [r, g, b, _] = self.indexed(at("indexed")?.parse().ok()?)?;
            Color::bytes([r, g, b])
        };
        let tint = at("tint").and_then(|t| number(&t)).unwrap_or(0.0);
        let mut c = if tint == 0.0 { base } else { base.tinted(tint) };
        c.a = 1.0;
        Some(c.to_bytes())
    }

    fn of(&self, e: &El) -> Option<Rgba> {
        self.get(&|k| e.at(k).map(str::to_owned))
    }
}

/// 一条字体属性。
fn face_part(f: &mut Face, name: &str, at: &dyn Fn(&str) -> Option<String>, colors: &Colors<'_>) {
    let val = at("val");
    let on = || val.as_deref().is_none_or(truth);
    match name {
        "name" | "rFont" => {
            if let Some(v) = val.filter(|v| !v.is_empty()) {
                f.name = v.trim_start_matches('@').into();
            }
        }
        "sz" => f.size = val.and_then(|v| number(&v)).map_or(f.size, |v| v as f32),
        "b" => f.bold = on(),
        "i" => f.italic = on(),
        "strike" => f.strike = on(),
        "u" => {
            f.underline = val.as_deref() != Some("none");
            f.rule = match val.as_deref() {
                Some("double") => 1,
                Some("singleAccounting") => 2,
                Some("doubleAccounting") => 3,
                _ => 0,
            };
        }
        "color" => {
            if let Some(c) = colors.get(at) {
                f.color = c;
                // 主题里的正文颜色等于没指定。
                f.auto = at("theme").as_deref() == Some("1") && at("tint").is_none();
            }
        }
        "vertAlign" => {
            f.shift = match val.as_deref() {
                Some("superscript") => 1,
                Some("subscript") => -1,
                _ => 0,
            };
        }
        _ => {}
    }
}

fn face(e: &El, base: &Face, colors: &Colors<'_>) -> Face {
    let mut f = Face {
        color: [0, 0, 0, 255],
        auto: true,
        ..base.clone()
    };
    for k in &e.kids {
        face_part(&mut f, &k.name, &|n| k.at(n).map(str::to_owned), colors);
    }
    f
}

/// 图案填充里前景占多少。
pub fn cover(name: &str) -> f64 {
    match name {
        "darkGray" | "darkHorizontal" | "darkVertical" | "darkDown" | "darkUp" | "darkGrid" => 0.6,
        "mediumGray" | "darkTrellis" => 0.5,
        "lightGray" | "lightHorizontal" | "lightVertical" | "lightDown" | "lightUp"
        | "lightGrid" | "lightTrellis" => 0.28,
        "gray125" => 0.125,
        "gray0625" => 0.0625,
        _ => 1.0,
    }
}

pub fn mix(a: Rgba, b: Rgba, k: f64) -> Rgba {
    let f = |i: usize| (f64::from(a[i]) * k + f64::from(b[i]) * (1.0 - k)).round() as u8;
    [f(0), f(1), f(2), 255]
}

fn fill(e: &El, colors: &Colors<'_>, change: bool) -> Option<Fill> {
    if let Some(g) = e.kid("gradientFill") {
        let stops: Vec<(f32, Rgba)> = g
            .all("stop")
            .filter_map(|s| Some((s.num("position")? as f32, colors.of(s.kid("color")?)?)))
            .collect();
        let angle = (g.at("type") != Some("path")).then(|| g.num("degree").unwrap_or(0.0));
        return (!stops.is_empty()).then_some(Fill::Gradient { angle, stops });
    }
    let p = e.kid("patternFill")?;
    let color = |k: &str| p.kid(k).and_then(|c| colors.of(c));
    let kind = p.at("patternType");
    if change {
        // 改动里的纯色写在背景色上。
        return match kind {
            None | Some("solid") => color("bgColor")
                .or_else(|| color("fgColor"))
                .map(Fill::Solid),
            Some("none") => None,
            Some(k) => Some(Fill::Solid(mix(
                color("fgColor").unwrap_or([0, 0, 0, 255]),
                color("bgColor").unwrap_or([255; 4]),
                cover(k),
            ))),
        };
    }
    match kind? {
        "none" => None,
        "solid" => Some(Fill::Solid(color("fgColor").unwrap_or([0, 0, 0, 255]))),
        k => Some(Fill::Solid(mix(
            color("fgColor").unwrap_or([0, 0, 0, 255]),
            color("bgColor").unwrap_or([255; 4]),
            cover(k),
        ))),
    }
}

/// 边框的名字换成粗细和虚实。
pub fn edge_style(name: &str, color: Rgba) -> Option<Edge> {
    let (width, dash) = match name {
        "hair" => (0.5, Dash::Dotted),
        "thin" => (0.75, Dash::Solid),
        "dotted" => (0.75, Dash::Dotted),
        "dashed" => (0.75, Dash::Dashed),
        "dashDot" => (0.75, Dash::DashDot),
        "dashDotDot" => (0.75, Dash::DashDotDot),
        "medium" => (1.5, Dash::Solid),
        "mediumDashed" => (1.5, Dash::Dashed),
        "mediumDashDot" | "slantDashDot" => (1.5, Dash::DashDot),
        "mediumDashDotDot" => (1.5, Dash::DashDotDot),
        "thick" => (2.25, Dash::Solid),
        "double" => (2.25, Dash::Double),
        _ => return None,
    };
    Some(Edge { width, dash, color })
}

fn edge(e: Option<&El>, colors: &Colors<'_>) -> Option<Edge> {
    let e = e?;
    let c = e
        .kid("color")
        .and_then(|c| colors.of(c))
        .unwrap_or([0, 0, 0, 255]);
    edge_style(e.at("style")?, c)
}

fn edges(b: &El, colors: &Colors<'_>) -> [Option<Edge>; 4] {
    let get = |a: &str, z: &str| edge(b.kid(a).or_else(|| b.kid(z)), colors);
    [
        get("left", "start"),
        get("top", "top"),
        get("right", "end"),
        get("bottom", "bottom"),
    ]
}

struct Sheets {
    styles: Vec<Style>,
    diffs: Vec<Diff>,
    normal: Face,
    looks: HashMap<String, looks::Look>,
}

fn styles(root: &El, colors: &Colors<'_>) -> Sheets {
    let list = |k: &str| root.kid(k).map(|e| e.kids.clone()).unwrap_or_default();
    let codes: HashMap<u32, Arc<str>> = list("numFmts")
        .iter()
        .filter_map(|f| Some((f.num("numFmtId")? as u32, f.at("formatCode")?.into())))
        .collect();
    let code = |id: u32| {
        codes
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format::builtin(id).into())
    };
    let fonts: Vec<Arc<Face>> = list("fonts")
        .iter()
        .map(|f| Arc::new(face(f, &Face::default(), colors)))
        .collect();
    let fills: Vec<Option<Fill>> = list("fills")
        .iter()
        .map(|f| fill(f, colors, false))
        .collect();
    let borders = list("borders");
    let edged: Vec<_> = borders
        .iter()
        .map(|b| {
            let on = |k: &str| b.flag(k).unwrap_or(false);
            let d =
                edge(b.kid("diagonal"), colors).filter(|_| on("diagonalUp") || on("diagonalDown"));
            (
                edges(b, colors),
                d.map(|d| (d, on("diagonalUp"), on("diagonalDown"))),
            )
        })
        .collect();
    let mut out: Vec<Style> = list("cellXfs")
        .iter()
        .map(|x| {
            let at = |k: &str| x.num(k).unwrap_or(0.0) as usize;
            let a = x.kid("alignment");
            let get = |k: &str| a.and_then(|a| a.at(k));
            let (edges, diagonal) = edged.get(at("borderId")).cloned().unwrap_or_default();
            Style {
                face: fonts.get(at("fontId")).cloned().unwrap_or_default(),
                fill: fills.get(at("fillId")).cloned().flatten(),
                edges,
                diagonal,
                code: code(at("numFmtId") as u32),
                across: across(get("horizontal").unwrap_or("")),
                down: down(get("vertical").unwrap_or("")),
                spread: matches!(get("vertical"), Some("justify" | "distributed")),
                check: x
                    .kid("extLst")
                    .is_some_and(|e| e.find("xfComplement").is_some()),
                wrap: get("wrapText").is_some_and(truth),
                shrink: get("shrinkToFit").is_some_and(truth),
                turn: get("textRotation").and_then(number).unwrap_or(0.0) as i16,
                indent: get("indent")
                    .and_then(number)
                    .unwrap_or(0.0)
                    .clamp(0.0, 200.0) as u8,
                pad: get("padPoints")
                    .and_then(number)
                    .unwrap_or(0.0)
                    .clamp(0.0, 1000.0) as f32,
            }
        })
        .collect();
    let normal = fonts.first().map_or_else(Face::default, |f| (**f).clone());
    if out.is_empty() {
        out.push(Style {
            face: Arc::new(normal.clone()),
            ..Style::default()
        });
    }
    let diffs: Vec<Diff> = list("dxfs")
        .iter()
        .map(|d| diff(d, colors, &code))
        .collect();
    let table = root.kid("tableStyles");
    let looks = table
        .iter()
        .flat_map(|t| t.all("tableStyle"))
        .filter_map(|t| {
            let mut l = looks::Look::default();
            for e in t.all("tableStyleElement") {
                let Some(d) = e.num("dxfId").and_then(|i| diffs.get(i as usize)).cloned() else {
                    continue;
                };
                let kind = e.at("type");
                let Some(i) = looks::PARTS.iter().position(|p| Some(*p) == kind) else {
                    continue;
                };
                l.parts[i] = d;
                if let Some(n) = i.checked_sub(looks::ROWS).filter(|n| *n < 4) {
                    l.size[n] = e.num("size").unwrap_or(1.0) as u32;
                }
            }
            Some((t.at("name")?.to_owned(), l))
        })
        .collect();
    Sheets {
        styles: out,
        diffs,
        normal,
        looks,
    }
}

pub fn across(s: &str) -> Across {
    match s {
        "left" => Across::Left,
        "center" => Across::Center,
        "right" => Across::Right,
        "fill" => Across::Fill,
        "justify" => Across::Justify,
        "distributed" => Across::Spread,
        "centerContinuous" => Across::Span,
        _ => Across::General,
    }
}

pub fn down(s: &str) -> Down {
    match s {
        "top" | "justify" => Down::Top,
        "center" | "distributed" => Down::Middle,
        _ => Down::Bottom,
    }
}

fn diff(d: &El, colors: &Colors<'_>, code: &dyn Fn(u32) -> Arc<str>) -> Diff {
    let mut out = Diff::default();
    if let Some(f) = d.kid("font") {
        out.color = f.kid("color").and_then(|c| {
            // “自动”是写明了用黑色，和没写不一样。
            let auto = c.flag("auto") == Some(true);
            colors.of(c).or(auto.then_some([0, 0, 0, 255]))
        });
        out.bold = f.on("b");
        out.italic = f.on("i");
        out.strike = f.on("strike");
        out.underline = f.kid("u").map(|u| u.at("val") != Some("none"));
    }
    out.fill = d.kid("fill").and_then(|f| fill(f, colors, true));
    if let Some(b) = d.kid("border") {
        // 只写了边没写线，是说这里没有线。
        let get = |a: &str, z: &str| {
            let e = b.kid(a).or_else(|| b.kid(z))?;
            edge(Some(e), colors).or(Some(Edge::NONE))
        };
        out.edges = [
            get("left", "start"),
            get("top", "top"),
            get("right", "end"),
            get("bottom", "bottom"),
        ];
        out.inner = [get("horizontal", "horizontal"), get("vertical", "vertical")];
    }
    out.code = d.kid("numFmt").map(|n| match n.at("formatCode") {
        Some(c) => c.into(),
        None => code(n.num("numFmtId").unwrap_or(0.0) as u32),
    });
    out
}

// ---- 流式读 ----

fn attr(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    let a = e
        .attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)?;
    let raw = String::from_utf8_lossy(&a.value);
    Some(
        quick_xml::escape::unescape(&raw)
            .map_or_else(|_| raw.to_string(), std::borrow::Cow::into_owned),
    )
}

/// `_x000D_` 这样写出来的控制字符。
fn unescaped(s: String) -> String {
    if !s.contains("_x") {
        return s;
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(i) = rest.find("_x") {
        out.push_str(&rest[..i]);
        let code = rest
            .get(i + 2..i + 6)
            .filter(|_| rest.as_bytes().get(i + 6) == Some(&b'_'));
        match code
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .and_then(char::from_u32)
        {
            Some(c) => {
                if c != '\r' {
                    out.push(c);
                }
                rest = &rest[i + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// 攒一段可能有几种字体的文字。
struct Gather<'a, 'b> {
    colors: &'a Colors<'b>,
    normal: &'a Face,
    text: String,
    runs: Vec<(Range<usize>, Option<Face>)>,
    face: Option<Face>,
    in_props: bool,
    /// 注音不要。
    aside: bool,
    reading: bool,
    rich: bool,
    piece: String,
}

impl<'a, 'b> Gather<'a, 'b> {
    fn new(colors: &'a Colors<'b>, normal: &'a Face) -> Self {
        Gather {
            colors,
            normal,
            text: String::new(),
            runs: Vec::new(),
            face: None,
            in_props: false,
            aside: false,
            reading: false,
            rich: false,
            piece: String::new(),
        }
    }

    fn start(&mut self, e: &BytesStart<'_>, empty: bool) {
        let name = e.local_name();
        match name.as_ref() {
            b"rPr" if !empty => {
                self.in_props = true;
                self.face = Some(Face {
                    color: [0, 0, 0, 255],
                    ..self.normal.clone()
                });
            }
            b"rPh" if !empty => self.aside = true,
            b"r" if !empty => {
                self.face = None;
                self.rich = true;
            }
            b"t" if !empty && !self.aside => self.reading = true,
            n if self.in_props => {
                if let (Some(f), Ok(n)) = (&mut self.face, std::str::from_utf8(n)) {
                    face_part(f, n, &|k| attr(e, k.as_bytes()), self.colors);
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &[u8]) {
        match name {
            b"rPr" => self.in_props = false,
            b"rPh" => self.aside = false,
            b"t" if self.reading => {
                self.reading = false;
                let from = self.text.len();
                self.text
                    .push_str(&unescaped(std::mem::take(&mut self.piece)));
                if self.rich {
                    self.runs.push((from..self.text.len(), self.face.clone()));
                }
            }
            _ => {}
        }
    }

    fn take(&mut self) -> Phrase {
        let runs = std::mem::take(&mut self.runs);
        self.rich = false;
        self.face = None;
        let plain = runs.iter().all(|r| r.1.is_none());
        Phrase {
            text: std::mem::take(&mut self.text).into(),
            runs: if plain { Vec::new() } else { runs },
        }
    }
}

/// 文字类的事件往 `out` 里添；不是文字返回 `false`。
fn put_text(e: &Event<'_>, out: &mut String) -> bool {
    match e {
        // XML 的规矩：回车加换行只算一个换行。
        Event::Text(t) => {
            if let Ok(t) = t.decode() {
                out.push_str(&t.replace("\r\n", "\n"));
            }
        }
        Event::CData(t) => {
            if let Ok(t) = t.decode() {
                out.push_str(&t.replace("\r\n", "\n"));
            }
        }
        Event::GeneralRef(r) => {
            if let Ok(Some(c)) = r.resolve_char_ref() {
                out.push(c);
            } else {
                match r.decode().as_deref() {
                    Ok("lt") => out.push('<'),
                    Ok("gt") => out.push('>'),
                    Ok("amp") => out.push('&'),
                    Ok("quot") => out.push('"'),
                    Ok("apos") => out.push('\''),
                    _ => {}
                }
            }
        }
        _ => return false,
    }
    true
}

fn shared_strings(text: &str, colors: &Colors<'_>, normal: &Face) -> Vec<Arc<Phrase>> {
    let mut out = Vec::new();
    let mut r = Reader::from_str(text);
    let mut g = Gather::new(colors, normal);
    while let Ok(e) = r.read_event() {
        match &e {
            Event::Start(s) => g.start(s, false),
            Event::Empty(s) if s.local_name().as_ref() == b"si" => {
                out.push(Arc::new(Phrase::plain("")))
            }
            Event::Empty(s) => g.start(s, true),
            Event::End(s) if s.local_name().as_ref() == b"si" => out.push(Arc::new(g.take())),
            Event::End(s) => g.end(s.local_name().as_ref()),
            Event::Eof => break,
            e if g.reading => {
                put_text(e, &mut g.piece);
            }
            _ => {}
        }
    }
    out
}

/// `B12` → (11, 1)。
fn address(s: &[u8]) -> Option<(u32, u32)> {
    let n = s.iter().take_while(|b| b.is_ascii_alphabetic()).count();
    let c = s[..n].iter().fold(0u32, |v, b| {
        v.wrapping_mul(26)
            .wrapping_add(u32::from(b.to_ascii_uppercase() - b'A') + 1)
    });
    let r: u32 = std::str::from_utf8(&s[n..]).ok()?.parse().ok()?;
    (n > 0 && (1..=16384).contains(&c) && (1..=1_048_576).contains(&r)).then(|| (r - 1, c - 1))
}

/// 一张表里的格子。
struct Cells {
    rows: Vec<Row>,
    formulas: Vec<Written>,
    arrays: Vec<(Area, Arc<str>)>,
    /// 值不是普通的值的格子（放进格子的图片、股票……）：在哪儿、第几条元数据。
    rich: Vec<((u32, u32), u32)>,
}

fn rows(text: &str, strings: &[Arc<Phrase>], colors: &Colors<'_>, normal: &Face) -> Cells {
    let mut out: Vec<Row> = Vec::new();
    let mut arrays: Vec<(Area, Arc<str>)> = Vec::new();
    let mut spread: Option<Area> = None;
    let mut written: Vec<Written> = Vec::new();
    let mut rich = Vec::new();
    let mut r = Reader::from_str(text);
    let mut g = Gather::new(colors, normal);
    // 正在读的格子：列、格式、类型、值、公式。
    let (mut col, mut style, mut kind) = (0u32, 0u32, [0u8; 10]);
    let (mut value, mut formula) = (String::new(), String::new());
    let (mut in_value, mut in_formula, mut inline) = (false, false, false);
    let mut home = (0u32, 0u32);
    let mut group: Option<u32> = None;
    // 共用的公式只在第一格写全。
    let mut shared: HashMap<u32, Arc<Formula>> = HashMap::new();
    let mut close = |row: &mut Row,
                     col: u32,
                     style: u32,
                     kind: &[u8],
                     value: &mut String,
                     formula: &mut String,
                     group: Option<u32>,
                     phrase: Option<Phrase>| {
        let v = value.trim();
        let made = match kind {
            _ if phrase.is_some() => phrase.map_or(Value::Blank, |p| Value::Text(Arc::new(p))),
            b"s" => v
                .parse::<usize>()
                .ok()
                .and_then(|i| strings.get(i))
                .map_or(Value::Blank, |p| Value::Text(Arc::clone(p))),
            b"str" if !value.is_empty() => {
                Value::Text(Arc::new(Phrase::plain(&unescaped(value.clone()))))
            }
            b"b" if !v.is_empty() => Value::Bool(truth(v)),
            b"e" if !v.is_empty() => Value::Error(v.into()),
            b"d" if !v.is_empty() => {
                iso_date(v).map_or_else(|| Value::Text(Arc::new(Phrase::plain(v))), Value::Number)
            }
            _ if !v.is_empty() => v.parse().map_or(Value::Blank, Value::Number),
            _ => Value::Blank,
        };
        let here = (row.n, col);
        if let (Some(i), false) = (group, formula.is_empty()) {
            shared.insert(i, Arc::new(Formula::new(formula, here)));
        }
        let own = group.and_then(|i| shared.get(&i));
        if let Some((text, home)) = own
            .map(|f| (f.text.as_str(), f.home))
            .or((!formula.is_empty()).then_some((formula.as_str(), here)))
        {
            written.push(Written {
                at: here,
                text: text.into(),
                home,
            });
        }
        let empty = matches!(made, Value::Blank);
        let made = match group.and_then(|i| shared.get(&i)) {
            // 写明结果是文字又没有值的，结果就是空的。
            _ if kind == b"str" => made,
            Some(f) if empty => Value::Formula(Arc::clone(f)),
            _ if empty && !formula.is_empty() => {
                Value::Formula(Arc::new(Formula::new(formula, here)))
            }
            _ => made,
        };
        value.clear();
        formula.clear();
        row.cells.push(Cell {
            col,
            style,
            value: made,
        });
    };
    while let Ok(e) = r.read_event() {
        match &e {
            Event::Start(s) | Event::Empty(s) => {
                let empty = matches!(e, Event::Empty(_));
                match s.local_name().as_ref() {
                    b"row" => {
                        let mut row = Row {
                            n: out.last().map_or(0, |r| r.n + 1),
                            ..Row::default()
                        };
                        let mut own = false;
                        for a in s.attributes().with_checks(false).flatten() {
                            let v = std::str::from_utf8(&a.value).unwrap_or("");
                            match a.key.local_name().as_ref() {
                                b"r" => {
                                    row.n = v
                                        .parse::<u32>()
                                        .map_or(row.n, |v| v.clamp(1, 1_048_576) - 1)
                                }
                                b"ht" => row.height = v.parse().ok(),
                                b"hidden" => row.hidden = truth(v),
                                b"s" => row.style = v.parse().ok(),
                                b"customFormat" => own = truth(v),
                                _ => {}
                            }
                        }
                        if !own {
                            row.style = None;
                        }
                        home = (row.n, 0);
                        out.push(row);
                    }
                    b"c" => {
                        (col, style, kind, group) = (home.1, 0, [0; 10], None);
                        let mut meta = None;
                        for a in s.attributes().with_checks(false).flatten() {
                            match a.key.as_ref() {
                                b"r" => col = address(&a.value).map_or(col, |a| a.1),
                                b"s" => {
                                    style = std::str::from_utf8(&a.value)
                                        .ok()
                                        .and_then(|v| v.parse().ok())
                                        .unwrap_or(0)
                                }
                                b"t" => {
                                    let n = a.value.len().min(10);
                                    kind[..n].copy_from_slice(&a.value[..n]);
                                }
                                b"vm" => {
                                    let v = std::str::from_utf8(&a.value).ok();
                                    meta = v.and_then(|v| v.parse().ok());
                                }
                                _ => {}
                            }
                        }
                        home.1 = col + 1;
                        rich.extend(meta.map(|m| ((home.0, col), m)));
                        if empty && let Some(row) = out.last_mut() {
                            row.cells.push(Cell {
                                col,
                                style,
                                value: Value::Blank,
                            });
                        }
                    }
                    b"v" => in_value = !empty,
                    b"f" => {
                        in_formula = !empty;
                        match attr(s, b"t").as_deref() {
                            Some("shared") => group = attr(s, b"si").and_then(|v| v.parse().ok()),
                            Some("array") => {
                                spread = attr(s, b"ref")
                                    .and_then(|v| Area::parse(&v))
                                    .filter(|a| a.r1 > a.r0 || a.c1 > a.c0);
                            }
                            _ => {}
                        }
                    }
                    b"is" => inline = !empty,
                    _ if inline => g.start(s, empty),
                    _ => {}
                }
            }
            Event::End(s) => match s.local_name().as_ref() {
                b"c" => {
                    let n = kind.iter().position(|b| *b == 0).unwrap_or(10);
                    if let Some(row) = out.last_mut() {
                        let phrase = (&kind[..n] == b"inlineStr").then(|| g.take());
                        close(
                            row,
                            col,
                            style,
                            &kind[..n],
                            &mut value,
                            &mut formula,
                            group,
                            phrase,
                        );
                    }
                }
                b"v" => in_value = false,
                b"f" => {
                    in_formula = false;
                    if let Some(a) = spread.take() {
                        arrays.push((a, formula.as_str().into()));
                    }
                }
                b"is" => inline = false,
                n if inline => g.end(n),
                _ => {}
            },
            Event::Eof => break,
            e if in_value => {
                put_text(e, &mut value);
            }
            e if in_formula => {
                put_text(e, &mut formula);
            }
            e if inline && g.reading => {
                put_text(e, &mut g.piece);
            }
            _ => {}
        }
    }
    // 个别软件写的次序是乱的。
    if !out.is_sorted_by_key(|r| r.n) {
        out.sort_by_key(|r| r.n);
        out.dedup_by_key(|r| r.n);
    }
    for r in &mut out {
        if !r.cells.is_sorted_by_key(|c| c.col) {
            r.cells.sort_by_key(|c| c.col);
        }
    }
    if !written.is_sorted_by_key(|w| w.at) {
        written.sort_by_key(|w| w.at);
    }
    Cells {
        rows: out,
        formulas: written,
        arrays,
        rich,
    }
}

fn iso_date(s: &str) -> Option<f64> {
    super::formula::parse_number(
        &s.replace('T', " ")
            .trim_end_matches('Z')
            .split('.')
            .next()?
            .replace(" 00:00:00", ""),
    )
}

// ---- 一张表 ----

/// 默认字体里数字有多宽（像素），列宽按它算。
pub fn digit_width(f: &Face) -> f64 {
    let look = crate::typeset::Look {
        latin: crate::typeset::quoted(&f.name).into(),
        ..crate::typeset::Look::new(100.0)
    };
    let mut set = crate::typeset::setter();
    let east = set.word_line(&f.name).is_some();
    let one = f64::from(set.plain("0", &look).width) / 100.0;
    let em = (f64::from(f.size) * 96.0 / 72.0).round();
    // 中日韩字体在屏幕上数字占半个字。
    let w = if east {
        (em / 2.0).round()
    } else {
        (one * em).round()
    };
    w.clamp(3.0, 80.0)
}

/// 缩进一级有多宽（点）：默认字体的三个空格。
pub fn indent_width(f: &Face) -> f64 {
    let look = crate::typeset::Look {
        latin: crate::typeset::quoted(&f.name).into(),
        ..crate::typeset::Look::new(100.0)
    };
    let mut set = crate::typeset::setter();
    // 行尾的空格不算宽度，夹在两个字中间量。
    let (a, b) = (set.plain("x x", &look).width, set.plain("xx", &look).width);
    f64::from(a - b).max(10.0) / 100.0 * 3.0 * f64::from(f.size)
}

/// 列宽（几个字符）换成点。
pub fn column_width(chars: f64, digit: f64) -> f64 {
    ((256.0 * chars + (128.0 / digit).floor()) / 256.0 * digit).floor() * 0.75
}

/// 没写宽度的列。
pub fn default_width(chars: f64, digit: f64) -> f64 {
    ((chars * digit + 5.0) / 8.0).ceil() * 8.0 * 0.75
}

fn areas(s: &str) -> Vec<Area> {
    s.split_whitespace().filter_map(Area::parse).collect()
}

/// 读的时候大家都要用的。
struct Desk<'a> {
    pkg: &'a Package,
    colors: &'a Colors<'a>,
    sheets: &'a Sheets,
    strings: &'a [Arc<Phrase>],
    digit: f64,
    indent: f64,
    /// 写批注的人：编号、名字。
    people: HashMap<String, String>,
    /// 写在规则自己里面的改动，排在样式表里的那些后面。
    inner: RefCell<Vec<Diff>>,
}

/// 一张表里要等格子的位置定下来才放得上去的。
#[derive(Default)]
struct Loose {
    drawing: Option<String>,
    rich: Vec<((u32, u32), u32)>,
    extras: Vec<Extra>,
}

fn comment(c: &El) -> Option<Note> {
    let at = Area::parse(c.at("ref")?)?;
    let text = c.kid("text").map(|e| e.words()).unwrap_or_default();
    let text = text.trim().replace('\r', "");
    Some(Note {
        at: (at.r0, at.c0),
        text,
    })
}

impl Desk<'_> {
    /// 你一句我一句的批注，同一格的接在一起。
    fn talk(&self, x: &El) -> Vec<Note> {
        let mut out: Vec<Note> = Vec::new();
        for c in x.all("threadedComment") {
            let Some(mut n) = comment(c) else { continue };
            let who = c.at("personId").and_then(|i| self.people.get(i));
            if let Some(who) = who.filter(|w| !w.is_empty()) {
                n.text = ariadne_lang::pair(who, &n.text);
            }
            match out.iter_mut().find(|o| o.at == n.at) {
                Some(o) => {
                    o.text.push('\n');
                    o.text.push_str(&n.text);
                }
                None => out.push(n),
            }
        }
        out
    }

    /// 坏了的表也留着，能读出几行就给几行。
    fn tab(&self, path: &str, name: &str) -> (Tab, Loose) {
        let (text, mut torn) = match self.pkg.text(path) {
            Some(t) => (t, false),
            None => (self.pkg.scraps(path).unwrap_or_default(), true),
        };
        // 格子单独流着读，其余的不大，建成树好用。
        let cut = cells_of(&text);
        let shell = format!("{}{}", &text[..cut.start], &text[cut.end..]);
        let x = super::xml::parse(&shell).unwrap_or_else(|| {
            torn = true;
            closed(&text[..cut.start]).unwrap_or_default()
        });
        let rels = Rc::new(self.pkg.rels(path));
        let mut loose = Loose::default();
        let mut t = Tab {
            name: name.to_owned(),
            lines: true,
            zeros: true,
            torn,
            indent: self.indent,
            ..Tab::default()
        };
        Cells {
            rows: t.rows,
            formulas: t.formulas,
            arrays: t.arrays,
            rich: loose.rich,
        } = rows(&text[cut], self.strings, self.colors, &self.sheets.normal);

        let f = x.kid("sheetFormatPr");
        let get = |k: &str| f.and_then(|f| f.num(k));
        t.default_width = match get("defaultColWidth") {
            Some(w) => column_width(w, self.digit),
            // 从别的格式换来的，宽度直接写成点。
            None if get("defaultColPoints").is_some() => get("defaultColPoints").unwrap_or(48.0),
            None => default_width(get("baseColWidth").unwrap_or(8.0), self.digit),
        };
        t.default_height = get("defaultRowHeight").unwrap_or(15.0).clamp(1.0, 409.0);
        t.fit = f.and_then(|f| f.flag("fit")).unwrap_or(false);
        t.default_hidden = f.and_then(|f| f.flag("zeroHeight")).unwrap_or(false);
        for c in x.all("cols").flat_map(|c| c.all("col")) {
            let (Some(a), Some(b)) = (c.num("min"), c.num("max")) else {
                continue;
            };
            t.columns.push(Column {
                first: a.max(1.0) as u32 - 1,
                last: b.max(1.0) as u32 - 1,
                width: c
                    .num("points")
                    .or_else(|| c.num("width").map(|w| column_width(w, self.digit))),
                hidden: c.flag("hidden").unwrap_or(false),
                style: c.num("style").map(|s| s as u32),
            });
        }
        t.merges = x
            .all("mergeCells")
            .flat_map(|m| m.all("mergeCell"))
            .filter_map(|m| Area::parse(m.at("ref")?))
            .collect();
        t.merges.retain(|m| m.r1 > m.r0 || m.c1 > m.c0);
        if let Some(v) = x.down("sheetViews/sheetView") {
            t.lines = v.flag("showGridLines").unwrap_or(true);
            t.zeros = v.flag("showZeros").unwrap_or(true);
            t.rtl = v.flag("rightToLeft").unwrap_or(false);
            t.breaks = v.flag("breaks").unwrap_or(false);
            t.source = v.flag("showFormulas").unwrap_or(false);
            if t.source {
                // 显示公式的时候，每列都宽一倍。
                t.default_width *= 2.0;
                for c in &mut t.columns {
                    c.width = c.width.map(|w| w * 2.0);
                }
            }
            if let Some(p) = v
                .kid("pane")
                .filter(|p| p.at("state").is_some_and(|s| s.starts_with("frozen")))
            {
                t.frozen = (
                    p.num("ySplit").unwrap_or(0.0) as u32,
                    p.num("xSplit").unwrap_or(0.0) as u32,
                );
                t.origin = v
                    .at("topLeftCell")
                    .and_then(Area::parse)
                    .map_or((0, 0), |a| (a.r0, a.c0));
            }
        }
        t.tint = x
            .kid("sheetPr")
            .and_then(|p| p.kid("tabColor"))
            .and_then(|c| self.colors.of(c));
        if let Some(f) = x
            .kid("autoFilter")
            .filter(|f| f.kid("filterColumn").is_some())
        {
            t.sieves
                .extend(f.at("ref").and_then(Area::parse).map(|a| (a.r0, a.r1)));
        }
        for v in x
            .all("dataValidations")
            .flat_map(|v| v.all("dataValidation"))
            .filter(|v| v.flag("showInputMessage") == Some(true))
        {
            let said: Vec<&str> = [v.at("promptTitle"), v.at("prompt")]
                .into_iter()
                .flatten()
                .filter(|s| !s.trim().is_empty())
                .collect();
            if !said.is_empty() {
                let said = unescaped(said.join("\n"));
                let at = areas(v.at("sqref").unwrap_or(""));
                t.hints.extend(at.into_iter().map(|a| (a, said.clone())));
            }
        }
        let mut talk = Vec::new();
        for (path, kind) in rels.list() {
            match kind {
                "table" => {
                    let x = self.pkg.xml(path);
                    let f = x.as_ref().and_then(|x| x.kid("autoFilter"));
                    let f = f.filter(|f| f.kid("filterColumn").is_some());
                    let at = f.and_then(|f| f.at("ref")).and_then(Area::parse);
                    t.sieves.extend(at.map(|a| (a.r0, a.r1)));
                    t.tables.extend(self.table(path));
                }
                "pivotTable" => t.tables.extend(self.pivot(path).into_iter().flatten()),
                "comments" => {
                    let c = self.pkg.xml(path);
                    let list = c.iter().filter_map(|c| c.kid("commentList"));
                    t.notes
                        .extend(list.flat_map(|l| l.all("comment")).filter_map(comment));
                }
                "threadedComment" => talk.extend(self.pkg.xml(path).map(|x| self.talk(&x))),
                _ => {}
            }
        }
        // 你一句我一句的批注，老的那份里只写着“你的版本太旧”，用新的。
        for n in talk.into_iter().flatten() {
            t.notes.retain(|o| o.at != n.at);
            t.notes.push(n);
        }
        t.notes.sort_by_key(|n| n.at);
        let links = x.all("hyperlinks").flat_map(|h| h.all("hyperlink"));
        t.links.extend(links.filter_map(|h| {
            let out = h.at("r:id").and_then(|i| rels.link(i));
            let out = out.or_else(|| h.at("web").map(str::to_owned));
            let to = match (out, h.at("location").filter(|l| !l.is_empty())) {
                (Some(o), Some(l)) if !o.contains('#') => format!("{o}#{l}"),
                (Some(o), _) => o,
                (None, l) => format!("#{}", l?),
            };
            Some((Area::parse(h.at("ref")?)?, to.into()))
        }));
        self.rules(&x, &mut t);
        loose.drawing = x
            .kid("drawing")
            .and_then(|d| d.at("r:id"))
            .and_then(|i| rels.target(i))
            .map(str::to_owned);
        loose.extras = incell::extras(&x, self.pkg, &rels);
        (t, loose)
    }

    fn table(&self, path: &str) -> Option<Table> {
        let x = self.pkg.xml(path)?;
        let area = Area::parse(x.at("ref")?)?;
        let info = x.kid("tableStyleInfo");
        let on = |k: &str| info.and_then(|i| i.flag(k)).unwrap_or(false);
        let look = match info.and_then(|i| i.at("name")) {
            Some(n) => self.look(n),
            None => looks::Look::default(),
        };
        Some(Table {
            area,
            header: x.num("headerRowCount").unwrap_or(1.0) > 0.0,
            total: x.num("totalsRowCount").unwrap_or(0.0) > 0.0,
            first: on("showFirstColumn"),
            last: on("showLastColumn"),
            row_bands: on("showRowStripes"),
            col_bands: on("showColumnStripes"),
            look: Arc::new(look),
            pivot: None,
            name: x
                .at("displayName")
                .or_else(|| x.at("name"))
                .unwrap_or("")
                .to_owned(),
            columns: x
                .down("tableColumns")
                .iter()
                .flat_map(|c| c.all("tableColumn"))
                .map(|c| unescaped(c.at("name").unwrap_or("").to_owned()))
                .collect(),
        })
    }

    fn look(&self, name: &str) -> looks::Look {
        let known = self.sheets.looks.get(name).cloned();
        known
            .or_else(|| looks::builtin(name, self.colors))
            .unwrap_or_default()
    }

    /// 数据透视表：格子里没有格式，样子全靠它自己的样式。上面的筛选字段一组算一张小表。
    fn pivot(&self, path: &str) -> Option<Vec<Table>> {
        let x = self.pkg.xml(path)?;
        let area = Area::parse(x.kid("location")?.at("ref")?)?;
        let name = x.kid("pivotTableStyleInfo").and_then(|i| i.at("name"));
        let look = name.map_or_else(looks::Look::default, |n| self.look(n));
        let pivot = Pivot::new(&x)?;
        let table = |area: Area, look: looks::Look, pivot: Option<Pivot>| Table {
            area,
            header: false,
            total: false,
            first: true,
            last: true,
            row_bands: false,
            col_bands: false,
            look: Arc::new(look),
            pivot,
            name: String::new(),
            columns: Vec::new(),
        };
        let count = x
            .kid("pageFields")
            .map_or(0, |p| p.all("pageField").count() as u32);
        let across = x.flag("pageOverThenDown").unwrap_or(false);
        let mut out: Vec<Table> = pivot
            .pages(area, count, across)
            .into_iter()
            .map(|a| table(a, look.page(), None))
            .collect();
        out.push(table(area, look, Some(pivot)));
        Some(out)
    }

    fn rules(&self, x: &El, t: &mut Tab) {
        // 新版本的写法放在扩展里，用编号和老写法对上。
        let mut newer: HashMap<String, (El, Vec<Area>)> = HashMap::new();
        let mut order = Vec::new();
        let mut found = Vec::new();
        for ext in x.all("extLst").flat_map(|e| &e.kids) {
            ext.find_all("conditionalFormatting", &mut found);
        }
        for c in found {
            let at = c
                .kid("sqref")
                .map(|s| areas(&s.words()))
                .unwrap_or_default();
            for r in c.all("cfRule") {
                let id = r.at("id").unwrap_or("").to_owned();
                order.push(id.clone());
                newer.insert(id, (r.clone(), at.clone()));
            }
        }
        for c in x.all("conditionalFormatting") {
            let at = areas(c.at("sqref").unwrap_or(""));
            for r in c.all("cfRule") {
                let extra = r
                    .find("id")
                    .map(|e| e.words())
                    .and_then(|id| newer.remove(&id));
                t.rules
                    .extend(self.rule(r, extra.as_ref().map(|e| &e.0), &at));
            }
        }
        for id in order {
            if let Some((r, at)) = newer.remove(&id) {
                t.rules.extend(self.rule(&r, None, &at));
            }
        }
        t.rules.sort_by_key(|r| r.order);

        let mut groups = Vec::new();
        for ext in x.all("extLst").flat_map(|e| &e.kids) {
            ext.find_all("sparklineGroup", &mut groups);
        }
        for (n, g) in groups.into_iter().enumerate() {
            let color = |k: &str| g.kid(k).and_then(|c| self.colors.of(c));
            // 勾了才标出来；没写颜色的，用线的颜色。
            let mark = |on: &str, ink: &str| {
                (g.flag(on) == Some(true)).then(|| {
                    color(ink)
                        .or_else(|| color("colorSeries"))
                        .unwrap_or([208, 0, 0, 255])
                })
            };
            let ends = |k: &str, own: &str| {
                let kind = g.at(k).unwrap_or("individual");
                let own = g
                    .num(own)
                    .filter(|_| matches!(kind, "custom" | "individual"));
                (own, kind == "group")
            };
            let (low, high) = (
                ends("minAxisType", "manualMin"),
                ends("maxAxisType", "manualMax"),
            );
            let kind = match g.at("type") {
                Some("column") => 1,
                Some("stacked") => 2,
                _ => 0,
            };
            for s in g.kid("sparklines").iter().flat_map(|s| s.all("sparkline")) {
                let (Some(f), Some(at)) = (
                    s.kid("f"),
                    s.kid("sqref").and_then(|s| Area::parse(s.words().trim())),
                ) else {
                    continue;
                };
                t.sparks.push(Spark {
                    at: (at.r0, at.c0),
                    kind,
                    values: Vec::new(),
                    from: f.words(),
                    color: color("colorSeries").unwrap_or([55, 96, 146, 255]),
                    weight: g.num("lineWeight").unwrap_or(0.75).clamp(0.25, 6.0),
                    marks: [
                        mark("high", "colorHigh"),
                        mark("low", "colorLow"),
                        mark("first", "colorFirst"),
                        mark("last", "colorLast"),
                        mark("negative", "colorNegative"),
                        mark("markers", "colorMarkers").filter(|_| kind == 0),
                    ],
                    axis: (g.flag("displayXAxis") == Some(true))
                        .then(|| color("colorAxis").unwrap_or([0, 0, 0, 255])),
                    empty: match g.at("displayEmptyCellsAs") {
                        Some("gap") => Empty::Gap,
                        Some("span") => Empty::Span,
                        _ => Empty::Zero,
                    },
                    turned: g.flag("rightToLeft") == Some(true),
                    range: (low.0, high.0),
                    group: (n as u32, low.1, high.1),
                });
            }
        }
    }

    fn rule(&self, r: &El, extra: Option<&El>, at: &[Area]) -> Option<Rule> {
        let home = (
            at.iter().map(|a| a.r0).min()?,
            at.iter().map(|a| a.c0).min()?,
        );
        // 开放文档转过来的，公式里的相对位置从哪一格算起是另外写明的。
        let home = r
            .at("home")
            .and_then(Area::parse)
            .map_or(home, |a| (a.r0, a.c0));
        let formulas: Vec<Formula> = r
            .kids
            .iter()
            .filter(|k| k.is("formula") || k.is("f"))
            .map(|f| Formula::new(&f.words(), home))
            .collect();
        let mut formulas = formulas.into_iter();
        let text = || r.at("text").unwrap_or("").to_owned();
        let bound = |c: &El| {
            // 界限写在属性里，或者写成里面的公式。
            let v = c
                .at("val")
                .map(str::to_owned)
                .or_else(|| c.kid("f").map(|f| f.words()))
                .unwrap_or_default();
            let n = number(&v);
            match (c.at("type").unwrap_or("num"), n) {
                ("min", _) => Mark3::Min,
                ("max", _) => Mark3::Max,
                ("autoMin", _) => Mark3::Low,
                ("autoMax", _) => Mark3::High,
                ("percent", Some(n)) => Mark3::Percent(n),
                ("percentile", Some(n)) => Mark3::Percentile(n),
                (_, Some(n)) => Mark3::Number(n),
                _ => Mark3::Formula(Formula::new(&v, home)),
            }
        };
        let test = match r.at("type")? {
            "cellIs" => Test::Compare(
                r.at("operator")?.to_owned(),
                formulas.next()?,
                formulas.next(),
            ),
            "expression" => Test::Expression(formulas.next()?),
            "top10" => Test::Top {
                rank: r.num("rank").unwrap_or(10.0),
                percent: r.flag("percent").unwrap_or(false),
                bottom: r.flag("bottom").unwrap_or(false),
            },
            "aboveAverage" => Test::Average {
                above: r.flag("aboveAverage").unwrap_or(true),
                equal: r.flag("equalAverage").unwrap_or(false),
                spread: r.num("stdDev").unwrap_or(0.0),
            },
            "duplicateValues" => Test::Repeated { unique: false },
            "uniqueValues" => Test::Repeated { unique: true },
            // 有公式的按公式，公式里的文字可能引用别的格子。
            "containsText" | "notContainsText" | "beginsWith" | "endsWith" if text().is_empty() => {
                Test::Expression(formulas.next()?)
            }
            "containsText" => Test::Text(TextTest::Contains, text()),
            "notContainsText" => Test::Text(TextTest::Lacks, text()),
            "beginsWith" => Test::Text(TextTest::Begins, text()),
            "endsWith" => Test::Text(TextTest::Ends, text()),
            "containsBlanks" => Test::Blank(true),
            "notContainsBlanks" => Test::Blank(false),
            "containsErrors" => Test::Broken(true),
            "notContainsErrors" => Test::Broken(false),
            "timePeriod" => Test::Expression(formulas.next()?),
            "colorScale" => {
                let s = r.kid("colorScale")?;
                let colors = s.all("color").filter_map(|c| self.colors.of(c));
                Test::Scale(s.all("cfvo").map(bound).zip(colors).collect())
            }
            "dataBar" => {
                let old = r.kid("dataBar")?;
                let new = extra
                    .and_then(|e| e.kid("dataBar"))
                    .or_else(|| old.kid("fillColor").map(|_| old));
                let marks = new.filter(|n| n.kid("cfvo").is_some()).unwrap_or(old);
                let mut v = marks.all("cfvo").map(bound);
                let color = |k: &str| new.and_then(|n| n.kid(k)).and_then(|c| self.colors.of(c));
                let main = old
                    .kid("color")
                    .and_then(|c| self.colors.of(c))
                    .or_else(|| color("fillColor"))
                    .unwrap_or([99, 142, 198, 255]);
                let on = |k: &str, or: bool| new.and_then(|n| n.flag(k)).unwrap_or(or);
                let minus = if new.is_none() || on("negativeBarColorSameAsPositive", false) {
                    main
                } else {
                    color("negativeFillColor").unwrap_or([255, 0, 0, 255])
                };
                let edge = on("border", false).then(|| color("borderColor").unwrap_or(main));
                let other = if on("negativeBarBorderColorSameAsPositive", true) {
                    edge
                } else {
                    edge.and_then(|e| color("negativeBorderColor").or(Some(e)))
                };
                let length = |k: &str, or: f64| {
                    let v = new.and_then(|n| n.num(k)).or_else(|| old.num(k));
                    v.map_or(or, |v| v / 100.0)
                };
                Test::Bar {
                    low: v.next()?,
                    high: v.next()?,
                    colors: [(main, edge), (minus, other)],
                    axis: match new.map(|n| n.at("axisPosition")) {
                        None | Some(Some("none")) => Axis::None,
                        Some(Some("middle")) => Axis::Middle,
                        Some(_) => Axis::Auto,
                    },
                    ink: color("axisColor").unwrap_or([0, 0, 0, 255]),
                    range: if new.is_some() {
                        (length("minLength", 0.0), length("maxLength", 1.0))
                    } else {
                        (length("minLength", 0.1), length("maxLength", 0.9))
                    },
                    fade: on("gradient", true),
                    back: new.and_then(|n| n.at("direction")) == Some("rightToLeft"),
                    bare: old.flag("showValue") == Some(false),
                }
            }
            "iconSet" => {
                let s = extra
                    .and_then(|e| e.kid("iconSet"))
                    .or_else(|| r.kid("iconSet"))?;
                Test::Icons {
                    marks: s
                        .all("cfvo")
                        .map(|c| (bound(c), c.flag("gte").unwrap_or(true)))
                        .collect(),
                    set: icon_set(s.at("iconSet").unwrap_or("3TrafficLights1")),
                    reverse: s.flag("reverse").unwrap_or(false),
                    bare: s.flag("showValue") == Some(false),
                    own: s
                        .all("cfIcon")
                        .map(|i| {
                            (
                                icon_set(i.at("iconSet").unwrap_or("NoIcons")),
                                i.num("iconId").unwrap_or(0.0) as u8,
                            )
                        })
                        .collect(),
                }
            }
            _ => return None,
        };
        Some(Rule {
            areas: at.to_vec(),
            order: r.num("priority").unwrap_or(1e6) as i32,
            stop: r.flag("stopIfTrue").unwrap_or(false),
            test,
            diff: r.num("dxfId").map(|d| d as u32).or_else(|| {
                let d = diff(r.kid("dxf")?, self.colors, &|i| format::builtin(i).into());
                let mut inner = self.inner.borrow_mut();
                inner.push(d);
                Some((self.sheets.diffs.len() + inner.len() - 1) as u32)
            }),
            seen: OnceLock::new(),
        })
    }
}

/// `<sheetData>` 里面的部分在哪。
fn cells_of(text: &str) -> Range<usize> {
    let Some(from) = text.find("sheetData") else {
        return 0..0;
    };
    let Some(open) = text[from..].find('>').map(|i| from + i) else {
        return 0..0;
    };
    if text.as_bytes()[open - 1] == b'/' {
        return open + 1..open + 1;
    }
    let end = text
        .rfind("sheetData>")
        .filter(|e| *e > open)
        .and_then(|e| text[..e].rfind("</"));
    // 没有结尾的是坏了的，后面都是格子。
    open + 1..end.unwrap_or(text.len())
}

/// 断在格子前面的那一截，把没关的标签关上。
fn closed(head: &str) -> Option<El> {
    let from = head.rfind('<')?;
    let root = head
        .split('<')
        .skip(1)
        .find(|t| !t.starts_with(['?', '!']))?;
    let end = root.find(|c: char| c.is_whitespace() || c == '>')?;
    super::xml::parse(&format!("{}</{}>", &head[..from], &root[..end]))
}

/// 浮在格子上的东西：在哪、是什么。
struct Floating {
    anchor: Anchor,
    e: El,
    rels: Rc<Rels>,
    /// 放在哪一格里的图片。
    inside: Option<(u32, u32)>,
}

fn floating(x: &El, rels: &Rc<Rels>) -> Vec<Floating> {
    let len = |v: Option<&El>, k: &str| {
        v.and_then(|e| e.kid(k))
            .and_then(|e| number(e.words().trim()))
            .unwrap_or(0.0)
    };
    let corner = |e: Option<&El>| {
        (
            len(e, "col").max(0.0) as u32,
            len(e, "colOff") / EMU,
            len(e, "row").max(0.0) as u32,
            len(e, "rowOff") / EMU,
        )
    };
    let mut out = Vec::new();
    for a in &x.kids {
        let ext = a.kid("ext").map_or((0.0, 0.0), |e| {
            (
                e.num("cx").unwrap_or(0.0) / EMU,
                e.num("cy").unwrap_or(0.0) / EMU,
            )
        });
        let part = |e: Option<&El>| {
            (
                len(e, "col") as u32,
                len(e, "colPart"),
                len(e, "row") as u32,
                len(e, "rowPart"),
            )
        };
        let anchor = match &*a.name {
            // 老格式的位置是占那一格的几分之几。
            "twoCellAnchor" if a.down("from/colPart").is_some() => {
                Anchor::Part(part(a.kid("from")), part(a.kid("to")))
            }
            "twoCellAnchor" => Anchor::Two(corner(a.kid("from")), corner(a.kid("to"))),
            "oneCellAnchor" if a.at("loose").is_some() => {
                Anchor::Loose(corner(a.kid("from")), ext.0, ext.1)
            }
            "oneCellAnchor" => Anchor::One(corner(a.kid("from")), ext.0, ext.1),
            "absoluteAnchor" => {
                let p = a.kid("pos").map_or((0.0, 0.0), |e| {
                    (
                        e.num("x").unwrap_or(0.0) / EMU,
                        e.num("y").unwrap_or(0.0) / EMU,
                    )
                });
                Anchor::Fixed(p.0, p.1, ext.0, ext.1)
            }
            _ => continue,
        };
        let object = a
            .kids
            .iter()
            .find(|k| matches!(&*k.name, "sp" | "cxnSp" | "pic" | "grpSp" | "graphicFrame"));
        if let Some(e) = object {
            out.push(Floating {
                anchor,
                e: e.clone(),
                rels: rels.clone(),
                inside: None,
            });
        }
    }
    out
}

/// 一张表上所有的图形：绘图层里的、嵌入的对象和控件、放在格子里的图片。`lost` 记下画不出来的。
fn all_floating(
    t: &mut Tab,
    loose: &Loose,
    pkg: &Package,
    shelf: &Shelf,
    lost: &mut Vec<&'static str>,
) -> Vec<Floating> {
    let mut out = Vec::new();
    if let Some(d) = &loose.drawing
        && let Some(x) = pkg.xml(d)
    {
        out = floating(&x, &Rc::new(pkg.rels(d)));
    }
    // 位置的写法和绘图层的一样，只是外面少套一层。
    let laid = |anchor: &El, e: &El, rels: &Rc<Rels>| {
        let kids = anchor.kids.iter().cloned().chain([e.clone()]).collect();
        let layer = El::new(super::xml::Node {
            kids: vec![El::new(super::xml::Node {
                name: "twoCellAnchor".into(),
                kids,
                ..Default::default()
            })],
            ..Default::default()
        });
        floating(&layer, rels)
    };
    for extra in &loose.extras {
        let control = match extra {
            Extra::Shown { anchor, e, rels } => {
                out.extend(laid(anchor, e, rels));
                continue;
            }
            Extra::Hidden { id, mark, spare } => {
                if let Some(f) = out.iter_mut().find(|f| incell::is_shape(&f.e, id)) {
                    f.e = incell::uncover(&f.e, mark);
                    continue;
                }
                if let Some((anchor, e)) = spare {
                    out.extend(laid(anchor, e, &Rc::default()));
                    continue;
                }
                true
            }
            Extra::Lost { control } => *control,
        };
        lost.push(if control {
            t!("部分控件未显示")
        } else {
            t!("部分嵌入对象未显示")
        });
    }
    let named = t.formulas.iter().filter(|w| w.text.contains("DISPIMG("));
    let named: Vec<_> = named.map(|w| (w.at, shelf.of_formula(&w.text))).collect();
    let valued = loose.rich.iter().filter_map(|(at, vm)| {
        let shot = shelf.of_value(*vm)?;
        Some((*at, Some(shot)))
    });
    for (at, shot) in named.into_iter().chain(valued) {
        let Some((e, rels)) = shot else {
            lost.push(crate::no_pictures());
            continue;
        };
        let row = t.rows.binary_search_by_key(&at.0, |r| r.n);
        if let Ok(r) = row
            && let Some(c) = t.rows[r].cells.iter_mut().find(|c| c.col == at.1)
        {
            c.value = Value::Blank;
        }
        let whole = t.merges.iter().find(|m| m.has(at.0, at.1));
        let (r0, c0, r1, c1) = whole.map_or((at.0, at.1, at.0, at.1), |m| (m.r0, m.c0, m.r1, m.c1));
        out.push(Floating {
            anchor: Anchor::Part((c0, 0.0, r0, 0.0), (c1, 1.0, r1, 1.0)),
            e: e.clone(),
            rels: rels.clone(),
            inside: Some(at),
        });
    }
    out
}

/// 公式里引用别的工作簿写的是编号（`[1]Sheet1!A1`），换成文件名。
fn called(text: &str, others: &[Option<String>]) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        let end = rest[i..].find(']').map(|e| i + e);
        let file = end
            .and_then(|e| rest[i + 1..e].parse::<usize>().ok())
            .and_then(|n| others.get(n.checked_sub(1)?)?.as_ref());
        let (Some(end), Some(file)) = (end, file) else {
            out.push_str(&rest[..=i]);
            rest = &rest[i + 1..];
            continue;
        };
        out.push_str(&rest[..i]);
        rest = &rest[end + 1..];
        // `[1]!名字` 只写文件名；已经在引号里的不用再加。
        let bare = rest.starts_with('!');
        let inside = out.matches('\'').count() % 2 == 1;
        let odd = |c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.'));
        let quote = !inside && file.contains(odd);
        let full = if bare {
            file.clone()
        } else {
            format!("[{file}]")
        };
        if quote {
            let n = if bare { 0 } else { rest.find('!').unwrap_or(0) };
            out.push_str(&format!("'{}{}'", full.replace('\'', "''"), &rest[..n]));
            rest = &rest[n..];
        } else {
            out.push_str(&full);
        }
    }
    (!out.is_empty()).then(|| out + rest)
}

pub fn read(pkg: Package) -> Option<Book> {
    let main = pkg
        .rels("")
        .of("officeDocument")
        .unwrap_or("xl/workbook.xml")
        .to_owned();
    let book = pkg.xml(&main)?;
    let rels = pkg.rels(&main);
    let theme = Theme::new(rels.of("theme").and_then(|p| pkg.xml(p)).as_ref());
    let root = rels
        .of("styles")
        .and_then(|p| pkg.xml(p))
        .unwrap_or_default();
    let mut palette: Vec<Rgba> = PALETTE.iter().map(|c| rgb(*c)).collect();
    if let Some(p) = root.down("colors/indexedColors") {
        for (i, c) in p.kids.iter().enumerate().skip(8).take(56) {
            if let (Some(slot), Some(c)) =
                (palette.get_mut(i - 8), c.at("rgb").and_then(Color::hex))
            {
                *slot = c.to_bytes();
            }
        }
    }
    let colors = Colors {
        theme: &theme,
        palette,
    };
    let sheets = styles(&root, &colors);
    let shared = rels.of("sharedStrings");
    let text = shared.and_then(|p| pkg.text(p));
    // 坏了的不凑合着用：文字是按次序认的，错一个后面的全错。
    let cut = |t: &String| {
        let t = t.trim_end();
        !(t.ends_with("sst>") || t.ends_with("/>"))
    };
    let no_words = shared.is_some() && text.as_ref().is_none_or(cut);
    let no_looks = rels.of("styles").is_some_and(|p| pkg.text(p).is_none());
    let text = text.unwrap_or_default();
    let strings = shared_strings(&text, &colors, &sheets.normal);
    drop(text);
    let desk = Desk {
        pkg: &pkg,
        colors: &colors,
        sheets: &sheets,
        strings: &strings,
        digit: digit_width(&sheets.normal),
        indent: indent_width(&sheets.normal),
        people: rels
            .list()
            .filter(|(_, kind)| *kind == "person")
            .filter_map(|(path, _)| pkg.xml(path))
            .flat_map(|x| x.all("person").cloned().collect::<Vec<_>>())
            .filter_map(|p| Some((p.at("id")?.to_owned(), p.at("displayName")?.to_owned())))
            .collect(),
        inner: RefCell::default(),
    };

    let others: Vec<Option<String>> = book
        .kid("externalReferences")
        .iter()
        .flat_map(|e| e.all("externalReference"))
        .map(|e| pkg.rels(rels.target(e.at("r:id")?)?).file())
        .collect();
    let mut tabs = Vec::new();
    let mut hidden = Vec::new();
    let mut torn = Vec::new();
    for s in book.kid("sheets")?.all("sheet") {
        let Some(path) = s.at("r:id").and_then(|i| rels.target(i)) else {
            continue;
        };
        let name = s.at("name").unwrap_or("");
        let made = if path.contains("chartsheets/") {
            let x = pkg.xml(path)?;
            let drawing = x
                .kid("drawing")
                .and_then(|d| d.at("r:id"))
                .and_then(|i| pkg.rels(path).target(i).map(str::to_owned));
            let loose = Loose {
                drawing,
                ..Loose::default()
            };
            Some((
                Tab {
                    name: name.to_owned(),
                    chart: true,
                    ..Tab::default()
                },
                loose,
            ))
        } else {
            Some(desk.tab(path, name))
        };
        let Some(mut made) = made else { continue };
        if made.0.torn {
            torn.push(tf!("工作表“{name}”已损坏，内容可能缺失或有误", name));
            if made.0.rows.is_empty() {
                let text = Phrase::plain(t!("无法读取此工作表"));
                made.0.rows.push(Row {
                    cells: vec![Cell {
                        col: 0,
                        style: 0,
                        value: Value::Text(Arc::new(text)),
                    }],
                    ..Row::default()
                });
            }
        }
        if !others.is_empty() {
            for w in &mut made.0.formulas {
                if let Some(t) = called(&w.text, &others) {
                    w.text = t.into();
                }
            }
        }
        if s.at("state").is_some_and(|s| s != "visible") {
            hidden.push(made.0)
        } else {
            tabs.push(made)
        }
    }
    if tabs.is_empty() {
        return None;
    }

    // 定好格子的位置，再把图形放上去。
    let shelf = Shelf::new(&pkg, &rels);
    let mut lost = Vec::new();
    let mut done = Vec::new();
    let mut things = Vec::new();
    for (mut t, loose) in tabs {
        let list = all_floating(&mut t, &loose, &pkg, &shelf, &mut lost);
        if !t.chart {
            let floats: Vec<Anchor> = list.iter().map(|f| f.anchor).collect();
            t.lay_out(&sheets.styles, (0, 0), &floats);
        }
        done.push(t);
        things.push(list);
    }
    for t in &mut hidden {
        t.lay_out(&sheets.styles, (0, 0), &[]);
    }

    let mut inner = desk.inner.take();
    let names = book
        .kid("definedNames")
        .iter()
        .flat_map(|d| d.all("definedName"))
        .filter(|d| !d.at("name").is_some_and(|n| n.starts_with("_xlnm")))
        .filter_map(|d| Some((d.at("name")?.to_lowercase(), d.words())))
        .collect();
    let mut out = Book::of(done);
    let away: Vec<&str> = hidden.iter().map(|t| &*t.name).collect();
    if !away.is_empty() {
        out.about = tf!("隐藏的工作表：{names}", names = ariadne_lang::list(&away));
    }
    out.hidden = hidden;
    out.styles = sheets.styles;
    out.diffs = sheets.diffs;
    out.diffs.append(&mut inner);
    out.names = names;
    out.old_mac = book
        .kid("workbookPr")
        .and_then(|w| w.flag("date1904"))
        .unwrap_or(false);
    out.fill_sparks();

    // 图表可能要到格子里取数，所以图形放在最后。
    let out = Rc::new(out);
    let mut art = Art::default();
    let mut pictures: Vec<Picture> = Vec::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    let map = ColorMap::new();
    let mut kit = Kit::new(Some(pkg));
    for l in lost {
        kit.lack(l);
    }
    let cells = Rc::clone(&out);
    kit.cells = Some(Box::new(move |f| super::formula::cells(f, &cells)));
    let mut placed: Vec<Vec<Thing>> = Vec::new();
    for (t, list) in out.tabs.iter().zip(&things) {
        let mut v = Vec::new();
        for f in list {
            let at = if t.chart {
                sheet_of_chart(&f.anchor)
            } else {
                t.place(&f.anchor)
            };
            // 贴着格线放的图片会盖住格线。
            let at = if f.inside.is_some() {
                at.inset(-1.0)
            } else {
                at
            };
            if at.width() < 0.0 || at.height() < 0.0 {
                continue;
            }
            if let Some(mut what) = drawn(
                &f.e,
                at,
                &f.rels,
                &theme,
                &map,
                &mut kit,
                &mut art,
                &mut pictures,
                &mut known,
            ) {
                if let (Some(_), Drawn::Picture { fit, .. }) = (f.inside, &mut what) {
                    *fit = true;
                }
                let own = f.inside.and_then(|(r, c)| {
                    let l = t.links.iter().find(|(a, _)| a.has(r, c));
                    l.map(|(_, to)| to.clone())
                });
                let link = own.or_else(|| super::link::shape(&f.e, &f.rels).map(Into::into));
                let mut text = String::new();
                written(&f.e, &mut text);
                v.push(Thing {
                    at,
                    what,
                    link,
                    text,
                });
            }
        }
        placed.push(v);
    }
    if no_words {
        torn.push(t!("文字内容已损坏，部分单元格无法显示").to_owned());
    }
    if no_looks {
        torn.push(t!("格式信息缺失或已损坏，数字、颜色和边框可能显示有误").to_owned());
    }
    torn.extend(kit.torn(0));
    drop(kit);
    let mut out = Rc::into_inner(out)?;
    out.torn = torn;
    for (t, v) in out.tabs.iter_mut().zip(placed) {
        t.things = v;
    }
    out.pictures = pictures;
    out.art = Some(art);
    Some(out)
}

/// 文本框、形状和组合里写着的字。
fn written(e: &El, out: &mut String) {
    for k in &e.kids {
        if k.is("txBody") {
            let text = super::review::words(k);
            if !text.trim().is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text.trim_end());
            }
        } else {
            written(k, out);
        }
    }
}

/// 整页的图表：大小按写的来，没写就给一张横放的纸。
fn sheet_of_chart(a: &Anchor) -> Rect {
    match *a {
        Anchor::Fixed(_, _, w, h) if w > 50.0 && h > 50.0 => Rect::new(0.0, 0.0, w, h),
        _ => Rect::new(0.0, 0.0, 720.0, 470.0),
    }
}

#[allow(clippy::too_many_arguments, reason = "只在一处用")]
fn drawn(
    e: &El,
    at: Rect,
    rels: &Rels,
    theme: &Theme,
    map: &ColorMap,
    kit: &mut Kit,
    art: &mut Art,
    pictures: &mut Vec<Picture>,
    known: &mut HashMap<String, usize>,
) -> Option<Drawn> {
    let look = Look {
        theme,
        map,
        rels,
        ph: None,
        group: None,
        cast: None,
    };
    // 单纯的图片直接画，不绕一圈。
    if e.is("pic")
        && let Some(p) = plain_picture(e, rels, kit, pictures, known)
    {
        return Some(p);
    }
    let (w, h) = (at.width(), at.height());
    let ops = Studio { look: &look, kit }.object(e, w, h);
    (!ops.is_empty()).then(|| Drawn::Art(art.add(w, h, ops)))
}

fn plain_picture(
    e: &El,
    rels: &Rels,
    kit: &Kit,
    pictures: &mut Vec<Picture>,
    known: &mut HashMap<String, usize>,
) -> Option<Drawn> {
    let fill = e.kid("blipFill")?;
    let blip = fill.kid("blip")?;
    let props = e.kid("spPr")?;
    let square = props
        .kid("prstGeom")
        .is_none_or(|g| g.at("prst") == Some("rect"));
    let lined = props
        .kid("ln")
        .is_some_and(|l| l.kid("noFill").is_none() && !l.kids.is_empty());
    let dressed = props.kid("effectLst").is_some_and(|e| !e.kids.is_empty())
        || blip.kids.iter().any(|k| !k.is("extLst"));
    if !square || lined || dressed || e.kid("style").is_some() {
        return None;
    }
    let path = rels.target(blip.at("r:embed")?)?;
    let index = match known.get(path) {
        Some(i) => *i,
        None => {
            let bytes = kit.pkg.as_ref()?.read(path)?;
            // 认不出来的按一般的图形走一遍，在那边算进“没显示出来”。
            if !crate::pixels::known(&bytes) {
                return None;
            }
            pictures.push(Picture::new(bytes));
            known.insert(path.to_owned(), pictures.len() - 1);
            pictures.len() - 1
        }
    };
    let src = fill.kid("srcRect");
    let cut = |k: &str| src.and_then(|s| s.num(k)).unwrap_or(0.0) / 100_000.0;
    let x = props.kid("xfrm");
    Some(Drawn::Picture {
        index,
        crop: [cut("l"), cut("t"), cut("r"), cut("b")],
        turn: x.and_then(|x| x.num("rot")).unwrap_or(0.0) / 60000.0,
        flip: (
            x.and_then(|x| x.flag("flipH")).unwrap_or(false),
            x.and_then(|x| x.flag("flipV")).unwrap_or(false),
        ),
        fit: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_rows(s: &str) -> Vec<Row> {
        let theme = Theme::new(None);
        let colors = Colors {
            theme: &theme,
            palette: Vec::new(),
        };
        let strings = shared_strings(
            r#"<sst><si><t>甲 &amp; 乙</t></si><si><r><t>普通</t></r><r><rPr><b/><sz val="14"/></rPr><t>粗</t></r><rPh sb="0" eb="1"><t>注音</t></rPh></si></sst>"#,
            &colors,
            &Face::default(),
        );
        rows(s, &strings, &colors, &Face::default()).rows
    }

    /// 两张表的簿子，都不压缩；`harm` 把写好的文件弄坏。
    fn book(harm: impl Fn(&mut Vec<u8>)) -> Book {
        use std::io::{Cursor, Write};
        let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let to = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let rels = "http://schemas.openxmlformats.org/package/2006/relationships";
        let sheet = |word: &str| {
            let rows: String = (1..=9)
                .map(|n| format!(r#"<row r="{n}"><c r="A{n}" t="inlineStr"><is><t>{word}{n}</t></is></c><c r="B{n}" t="s"><v>0</v></c></row>"#))
                .collect();
            format!(r#"<worksheet xmlns="{main}"><sheetData>{rows}</sheetData></worksheet>"#)
        };
        let files = [
            (
                "_rels/.rels",
                format!(
                    r#"<Relationships xmlns="{rels}"><Relationship Id="r1" Type="{to}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/workbook.xml",
                format!(
                    r#"<workbook xmlns="{main}" xmlns:r="{to}"><sheets><sheet name="甲" sheetId="1" r:id="r1"/><sheet name="乙" sheetId="2" r:id="r2"/></sheets></workbook>"#
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    r#"<Relationships xmlns="{rels}"><Relationship Id="r1" Type="{to}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="r2" Type="{to}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="r3" Type="{to}/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#
                ),
            ),
            ("xl/worksheets/sheet1.xml", sheet("one")),
            ("xl/worksheets/sheet2.xml", sheet("two")),
            (
                "xl/sharedStrings.xml",
                format!(r#"<sst xmlns="{main}"><si><t>shared words</t></si></sst>"#),
            ),
        ];
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let plain = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, text) in files {
            out.start_file(name, plain).unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        let mut file = out.finish().unwrap().into_inner();
        harm(&mut file);
        read(Package::open(file).unwrap()).unwrap()
    }

    fn spoil(file: &mut [u8], word: &str) {
        let at = file.windows(word.len()).position(|w| w == word.as_bytes());
        file[at.unwrap()] ^= 1;
    }

    #[test]
    fn damaged_parts_are_told_and_the_rest_kept() {
        let whole = book(|_| ());
        assert_eq!(whole.tabs.len(), 2);
        assert!(whole.torn.is_empty(), "{:?}", whole.torn);
        // 第二张表里坏了一处：两张都在，说明是哪一张。
        let one = book(|f| spoil(f, "two5"));
        assert_eq!(one.tabs.len(), 2);
        assert!(one.torn[0].contains("乙"), "{:?}", one.torn);
        assert!(!one.torn[0].contains("甲"));
        assert!(!one.tabs[1].rows.is_empty());
        // 共用的文字坏了：表都在，也说明。
        let words = book(|f| spoil(f, "shared words"));
        assert_eq!(words.tabs.len(), 2);
        assert!(!words.torn.is_empty());
    }

    #[test]
    fn cells_stream() {
        let v = read_rows(
            r#"<row r="2" ht="20"><c r="B2" s="3" t="s"><v>0</v></c><c r="C2" t="s"><v>1</v></c><c><v>1.5</v></c></row><row r="5"><c r="A5" t="b"><v>1</v></c><c r="B5"><f>A1+1</f><v></v></c><c r="C5" t="inlineStr"><is><t>内联</t></is></c></row>"#,
        );
        assert_eq!(
            (v[0].n, v[0].height, v[0].cells[0].col, v[0].cells[0].style),
            (1, Some(20.0), 1, 3)
        );
        let Value::Text(t) = &v[0].cells[0].value else {
            panic!()
        };
        assert_eq!(&*t.text, "甲 & 乙");
        let Value::Text(t) = &v[0].cells[1].value else {
            panic!()
        };
        assert_eq!(
            (&*t.text, t.runs.len(), t.runs[1].1.as_ref().map(|f| f.bold)),
            ("普通粗", 2, Some(true))
        );
        assert!(matches!(
            v[0].cells[2],
            Cell {
                col: 3,
                value: Value::Number(1.5),
                ..
            }
        ));
        assert!(matches!(v[1].cells[0].value, Value::Bool(true)));
        assert!(matches!(&v[1].cells[1].value, Value::Formula(f) if f.text == "A1+1"));
        assert!(matches!(&v[1].cells[2].value, Value::Text(t) if &*t.text == "内联"));
    }

    #[test]
    fn finds_the_cells() {
        assert_eq!(
            &"<a><sheetData><row/></sheetData><b/></a>"
                [cells_of("<a><sheetData><row/></sheetData><b/></a>")],
            "<row/>"
        );
        assert!(cells_of("<a><sheetData/><b/></a>").is_empty());
    }

    #[test]
    fn widths_like_excel() {
        // Calibri 11：默认 64 像素，8.43 个字符。
        assert_eq!(default_width(8.0, 7.0), 48.0);
        assert_eq!(column_width(9.140625, 7.0), 48.0);
    }
}
