//! 文字文档：样式一层层算清楚，写成网页，由 `page.js` 分页。

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use super::depth::Depth;
use super::draw::{self, Color, ColorMap, EMU, Kit, Look, Theme, r2};
use super::numbers;
use super::review::{self, Mark, Review};
use super::shapes::{self, Host, TextSetup};
use super::xml::{El, Package, Rels, escape, number, truth};
use super::{Made, bend, link, vml};
use vml::length;

struct Style {
    kind: String,
    based: Option<String>,
    e: El,
}

#[derive(Clone, Default)]
struct Level {
    kind: String,
    text: String,
    start: i64,
    restart: Option<i64>,
    /// 上级编号一律写成阿拉伯数字。
    legal: bool,
    suff: String,
    p: Option<El>,
    r: Option<El>,
    /// 往左靠还是居中，写成样式的名字；平常的是空的。
    side: &'static str,
    picture: Option<String>,
}

struct Num {
    base: String,
    levels: Vec<Level>,
    /// 单独规定过从几开始的级别。
    starts: [bool; 9],
    begun: bool,
}

/// 一段文字身处哪里：表格样式给的属性、能用的宽度。
#[derive(Clone, Default)]
struct Place {
    table_r: Vec<El>,
    table_p: Vec<El>,
    in_table: bool,
    width: f64,
    /// 底色很深，“自动”颜色要用白的。
    dark: bool,
    color: Option<Color>,
    /// 目录只收正文里的标题。
    body: bool,
}

#[derive(Default)]
struct Flow {
    out: String,
    after: f64,
    style: String,
    contextual: bool,
    /// 上一段的边框和底纹；一样的话连成一片。
    frame: String,
    /// 等着放进下一段开头的东西（首字下沉、文本框）。
    lead: String,
}

struct Field {
    code: String,
    /// 旧式表单的那一格：打没打勾、选了第几项。
    form: Option<El>,
    /// 点一下去哪。
    link: Option<String>,
    shown: bool,
    hide: bool,
    /// 结果外面套了一层，结束时要合上。
    wrapped: bool,
}

struct Word {
    styles: HashMap<String, Style>,
    default_p: String,
    default_t: String,
    base_r: Option<El>,
    base_p: Option<El>,
    nums: HashMap<String, Num>,
    counts: HashMap<String, [Option<i64>; 9]>,
    /// 正在写的段落是几级标题，正文是 `None`；`AUTONUM` 这些域按它编号。
    outline: Option<usize>,
    grid: Option<f64>,
    char_space: f64,
    lang: String,
    tab: f64,
    old: bool,
    grid_in_tables: bool,
    cell_gap: bool,
    /// 从开放文档换来的。
    open: bool,
    /// 从 Hangul 换过来的。
    hangul: bool,
    add_space: bool,
    fields: Vec<Field>,
    /// 一层层套着的超链接指着哪。
    links: Vec<Option<String>>,
    /// 写在段落外面的书签，归下一段。
    marks: Vec<String>,
    foot: Vec<String>,
    notes: [HashMap<String, El>; 2],
    /// 脚注、尾注各用了哪些，按出现的先后。
    used: [Vec<String>; 2],
    note_kind: [String; 2],
    /// 注从几号起、要不要每节重来；现在数到几了；已经给出去的编号。
    note_from: [(i64, bool); 2],
    note_at: [i64; 2],
    labels: [Vec<String>; 2],
    /// 正在写第几条注的内容。
    inside: Option<(usize, usize)>,
    depth: usize,
    z: i64,
    /// 这一节的纸和边距（宽、高、左、右、上、下），按百分比定大小的图形要用。
    paper: [f64; 6],
    size: Option<(f64, f64)>,
    /// 旧式图形引用的样子（`shapetype`）。
    kinds: HashMap<String, El>,
    /// 行号的样子。
    line_class: String,
    /// 正在写页眉页脚。
    running: bool,
    /// 页眉页脚要引用的样式，正文里用到的地方作上记号。
    wanted: HashSet<String>,
    review: Review,
}

/// 开关属性：样式之间每多一层就翻一次。
const TOGGLES: [&str; 11] = [
    "b",
    "i",
    "bCs",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "vanish",
    "outline",
    "shadow",
];

/// 一个字的属性从哪儿来，越靠前越优先。
#[derive(Clone, Default)]
struct Run {
    direct: Option<El>,
    char_style: Vec<El>,
    para: Vec<El>,
    table: Vec<El>,
    base: Option<El>,
    /// 阿拉伯文、希伯来文、泰文这类字，另用一套字号、粗细和字体。
    complex: bool,
    /// 在目录里：Word 给每条套了超链接样式，但不照着画下划线。
    toc: bool,
}

impl Run {
    fn all(&self) -> impl Iterator<Item = &El> {
        self.direct
            .iter()
            .chain(&self.char_style)
            .chain(&self.para)
            .chain(&self.table)
            .chain(&self.base)
    }
    fn kid(&self, n: &str) -> Option<&El> {
        self.all().find_map(|e| e.kid(n))
    }
    fn val(&self, n: &str) -> Option<&str> {
        self.kid(n)?.at("val")
    }
    fn num(&self, n: &str) -> Option<f64> {
        number(self.val(n)?)
    }
    fn on(&self, n: &str) -> bool {
        let n = match n {
            "b" if self.complex => "bCs",
            "i" if self.complex => "iCs",
            _ => n,
        };
        if let Some(v) = self.direct.as_ref().and_then(|d| d.on(n)) {
            return v;
        }
        if !TOGGLES.contains(&n) {
            return self.all().find_map(|e| e.on(n)).unwrap_or(false);
        }
        let one = |v: &[El]| v.iter().find_map(|e| e.on(n)).unwrap_or(false);
        let base = self.base.as_ref().and_then(|b| b.on(n)).unwrap_or(false);
        base || one(&self.char_style) ^ one(&self.para) ^ one(&self.table)
    }
    fn size(&self) -> f64 {
        let own = if self.complex { "szCs" } else { "sz" };
        self.num(own).unwrap_or(20.0) / 2.0
    }
}

/// 段落属性，越靠前越优先。
struct Para(Vec<El>);

impl Para {
    fn kid(&self, n: &str) -> Option<&El> {
        self.0.iter().find_map(|e| e.kid(n))
    }
    fn on(&self, n: &str) -> Option<bool> {
        self.0.iter().find_map(|e| e.on(n))
    }
    fn at(&self, n: &str, a: &str) -> Option<&str> {
        self.0.iter().find_map(|e| e.kid(n)?.at(a))
    }
    fn num(&self, n: &str, a: &str) -> Option<f64> {
        number(self.at(n, a)?)
    }
}

fn twips(v: Option<f64>) -> f64 {
    v.unwrap_or(0.0) / 20.0
}

/// 一条边框写成 CSS；`None` 是没写，空串是写明了没有。
fn edge(e: Option<&El>, look: &Look<'_>, dark: bool) -> Option<String> {
    let e = e?;
    let kind = e.at("val").unwrap_or("nil");
    if matches!(kind, "nil" | "none") {
        return Some(String::new());
    }
    let w = (e.num("sz").unwrap_or(4.0) / 8.0).clamp(0.25, 12.0);
    let (style, w) = match kind {
        "double"
        | "triple"
        | "thinThickSmallGap"
        | "thickThinSmallGap"
        | "thinThickMediumGap"
        | "thickThinMediumGap"
        | "thinThickLargeGap"
        | "thickThinLargeGap"
        | "thinThickThinSmallGap"
        | "doubleWave" => ("double", (w * 3.0).max(1.5)),
        "dotted" => ("dotted", w),
        "dashed" | "dashSmallGap" | "dotDash" | "dotDotDash" | "dashDotStroked" => ("dashed", w),
        "threeDEmboss" | "outset" => ("outset", w),
        "threeDEngrave" | "inset" => ("inset", w),
        "thick" => ("solid", w.max(1.5)),
        _ => ("solid", w),
    };
    let color =
        color_of(e, "color", look).unwrap_or(if dark { Color::WHITE } else { Color::BLACK });
    Some(format!("{}pt {style} {}", r2(w), color.css()))
}

/// 颜色属性；自动的返回 `None`。
fn color_of(e: &El, key: &str, look: &Look<'_>) -> Option<Color> {
    let (theme, tint, shade) = if key == "fill" {
        ("themeFill", "themeFillTint", "themeFillShade")
    } else {
        ("themeColor", "themeTint", "themeShade")
    };
    // 两个都写了应当一样；有的程序只改主题颜色，旁边留着黑色没动。
    let stale = e.at(theme).is_some_and(|t| look.scheme(t).is_some());
    if let Some(c) = e
        .at(key)
        .filter(|c| *c != "auto" && !(stale && *c == "000000"))
    {
        return Color::hex(c).or_else(|| draw::named(c));
    }
    let c = look.scheme(e.at(theme)?)?;
    let hex = |n: &str| {
        e.at(n)
            .and_then(|v| u32::from_str_radix(v, 16).ok())
            .map(|v| f64::from(v) / 255.0)
    };
    let c = hex(tint).map_or(c, |t| c.tinted(1.0 - t));
    Some(hex(shade).map_or(c, |s| c.tinted(s - 1.0)))
}

fn shading(e: Option<&El>, look: &Look<'_>) -> Option<Color> {
    let e = e?;
    let back = color_of(e, "fill", look);
    let part = match e.at("val").unwrap_or("clear") {
        "clear" | "nil" => 0.0,
        "solid" => 1.0,
        v => v
            .strip_prefix("pct")
            .and_then(number)
            .map_or(0.25, |p| p / 100.0),
    };
    if part == 0.0 {
        return back;
    }
    let ink = color_of(e, "color", look).unwrap_or(Color::BLACK);
    let paper = back.unwrap_or(Color::WHITE);
    let mix = [0, 1, 2].map(|i| paper.rgb[i] + (ink.rgb[i] - paper.rgb[i]) * part);
    Some(Color { rgb: mix, a: 1.0 })
}

/// 字外面的圈：外面一层的样子，和垫在字下面的图。
fn ring(kind: u32, text: &str, color: &str) -> (String, String) {
    let dark = matches!(kind, 2 | 4 | 6 | 9);
    let line = match kind {
        1 | 2 => r#"<circle cx="50" cy="50" r="46"/>"#,
        5 | 6 => r#"<path d="M50 4L98 94H2Z"/>"#,
        // 太阳：一圈光芒。
        7 => {
            r#"<circle cx="50" cy="50" r="34"/><path d="M50 2V12M50 88V98M2 50H12M88 50H98M16 16L23 23M77 77L84 84M16 84L23 77M77 23L84 16"/>"#
        }
        8 | 9 => r#"<path d="M50 2L98 50L50 98L2 50Z"/>"#,
        10 => r#"<rect x="4" y="4" width="92" height="92" rx="20"/>"#,
        // 回收标志：三支首尾相接的箭头。
        11..=13 => {
            r#"<path d="M34 28L50 4L66 28M58 20L66 28L74 18M80 48L94 78H66M76 70L66 78L76 87M50 78H8L22 50M13 56L22 50L27 60"/>"#
        }
        _ => r#"<rect x="4" y="4" width="92" height="92"/>"#,
    };
    // 字多了缩小一些；三角形里面窄，再小一些。
    let wide: f64 = text
        .chars()
        .map(|c| if c.is_ascii() { 0.56 } else { 1.0 })
        .sum();
    let most = match kind {
        5..=9 => 0.52,
        11..=13 => 0.42,
        _ => 0.7,
    };
    let size = (most / wide.max(0.1)).clamp(0.2, most);
    // 圈的中心和旁边的字一样高：字的中心在基线上面三分之一多一点。
    let mut css = format!(
        "font-size:{size:.3}em;inline-size:{0:.3}em;line-height:{0:.3}em;vertical-align:{1:.3}em;",
        1.0 / size,
        0.36 / size - 0.36
    );
    if dark {
        css.push_str("color:#fff;");
    }
    if matches!(kind, 5 | 6) {
        let _ = write!(css, "padding-block-start:{:.2}em;", 0.12 / size);
    }
    let fill = if dark { color } else { "none" };
    (
        css,
        format!(
            r#"<svg viewBox="0 0 100 100" fill="{fill}" stroke="{color}" stroke-width="5">{line}</svg>"#
        ),
    )
}

/// 韩文按词断行，不从词的中间断开；以汉字、假名为主的照平常的办法。
fn korean(s: &str) -> bool {
    let (mut hangul, mut other) = (0, 0);
    for c in s.chars() {
        match c as u32 {
            0xAC00..=0xD7A3 | 0x3130..=0x318F => hangul += 1,
            0x3040..=0x30FF | 0x3400..=0x9FFF => other += 1,
            _ => {}
        }
    }
    hangul > other
}

fn json(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// 放进单引号属性里。
fn attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('\'', "&#39;")
        .replace('<', "&lt;")
}

impl Host for Word {
    fn size(&mut self) -> Option<(f64, f64)> {
        self.size.take()
    }

    fn text(&mut self, sp: &El, _: &TextSetup, look: &Look<'_>, kit: &mut Kit) -> Option<String> {
        // 连在一起的文本框：字都在第一个里，后面的只写着接第几个。
        let part = |id: &str, n: f64, s: &str| {
            let id: String = id.chars().filter(char::is_ascii_alphanumeric).collect();
            format!(r#"<div data-lk="{id},{n}">{s}</div>"#)
        };
        if let Some(l) = sp.kid("linkedTxbx") {
            return Some(part(l.at("id")?, l.num("seq").unwrap_or(1.0), ""));
        }
        let c = sp.down("txbx/txbxContent")?;
        let first = sp.kid("txbx").and_then(|t| t.at("id"));
        let color = sp.down("style/fontRef").and_then(|f| look.color_in(f));
        let w = sp
            .down("spPr/xfrm/ext")
            .and_then(|e| e.num("cx"))
            .unwrap_or(0.0)
            / EMU;
        let place = Place {
            width: (w - 14.4).max(20.0),
            color,
            ..Place::default()
        };
        let s = self.inner(c, &place, look, kit);
        let s = Some(s).filter(|s| !s.is_empty())?;
        Some(match first {
            Some(id) => part(id, 0.0, &s),
            None => s,
        })
    }

    fn bends(&mut self, sp: &El, look: &Look<'_>, kit: &mut Kit) -> Option<Vec<bend::Row>> {
        let c = sp.down("txbx/txbxContent")?;
        let color = sp.down("style/fontRef").and_then(|f| look.color_in(f));
        let mut out = Vec::new();
        for p in c.all("p") {
            let direct = p.kid("pPr");
            let id = direct.and_then(|d| d.val("pStyle"));
            let id = id.unwrap_or(&self.default_p);
            let base = Run {
                para: self.style_parts(id, "rPr"),
                base: self.base_r.clone(),
                ..Run::default()
            };
            let styles = self.style_parts(id, "pPr");
            let side = direct.into_iter().chain(&styles).find_map(|e| e.val("jc"));
            let mut row = bend::Row {
                spans: Vec::new(),
                side: match side {
                    Some("center" | "both" | "distribute") => 0.5,
                    Some("right" | "end") => 1.0,
                    _ => 0.0,
                },
                ..bend::Row::default()
            };
            let mut runs = Vec::new();
            p.find_all("r", &mut runs);
            for r in runs {
                let text: String = r.all("t").map(|t| t.text.as_str()).collect();
                let run = self.run(r.kid("rPr"), &base);
                let text = if run.on("caps") {
                    text.to_uppercase()
                } else {
                    text
                };
                let own = run.kid("color").and_then(|c| color_of(c, "val", look));
                let own = own.or(color).unwrap_or(Color::BLACK);
                let fill = ink(&run, look).unwrap_or(draw::Fill::Solid(own));
                for (east, s) in draw::split_word(&text, run.at_hint()) {
                    row.spans.push(bend::Span {
                        text: s,
                        families: self.font(&run, east, look).to_vec(),
                        bold: run.on("b"),
                        italic: run.on("i"),
                        size: run.size(),
                        spacing: twips(run.num("spacing")),
                        fill: fill.clone(),
                        line: rim(&run, look),
                        shadow: None,
                        under: false,
                        strike: false,
                    });
                }
            }
            out.push(row);
        }
        let _ = kit;
        Some(out).filter(|o| o.iter().any(|r| !r.spans.is_empty()))
    }
}

impl Word {
    /// 样式和它依据的样式，近的在前。
    fn chain(&self, id: &str) -> Vec<&El> {
        let mut out = Vec::new();
        let mut at = Some(id.to_owned());
        while let Some(s) = at.and_then(|a| self.styles.get(&a)) {
            if out.len() > 20 {
                break;
            }
            out.push(&s.e);
            at = s.based.clone();
        }
        out
    }

    fn style_parts(&self, id: &str, part: &str) -> Vec<El> {
        self.chain(id)
            .into_iter()
            .filter_map(|s| s.kid(part))
            .cloned()
            .collect()
    }

    fn run(&self, props: Option<&El>, para: &Run) -> Run {
        let mut r = para.clone();
        r.direct = props.cloned();
        r.char_style = props
            .and_then(|p| p.val("rStyle"))
            .filter(|s| {
                self.styles.get(*s).is_some_and(|s| {
                    s.kind == "character" && !(para.toc && s.e.val("name") == Some("Hyperlink"))
                })
            })
            .map(|s| self.style_parts(s, "rPr"))
            .unwrap_or_default();
        r
    }

    fn font(&self, r: &Run, east: bool, look: &Look<'_>) -> [String; 2] {
        let find = |east: bool| {
            let keys = if east {
                ("eastAsiaTheme", "eastAsia")
            } else {
                ("asciiTheme", "ascii")
            };
            for f in r.all().filter_map(|e| e.kid("rFonts")) {
                if let Some(t) = f.at(keys.0) {
                    let t = if t.starts_with("major") {
                        &look.theme.major
                    } else {
                        &look.theme.minor
                    };
                    let n = if east {
                        t.eastern(&self.lang)
                    } else {
                        &t.latin
                    };
                    if !n.is_empty() {
                        return n.to_owned();
                    }
                }
                if let Some(n) = f
                    .at(keys.1)
                    .or_else(|| if east { None } else { f.at("hAnsi") })
                {
                    return n.to_owned();
                }
            }
            if east {
                crate::home::home().serif.to_owned()
            } else {
                "Times New Roman".to_owned()
            }
        };
        if r.complex {
            let cs = r.all().filter_map(|e| e.kid("rFonts")).find_map(|f| {
                let theme = f.at("cstheme").map(|t| {
                    if t.starts_with("major") {
                        look.theme.major.cs.clone()
                    } else {
                        look.theme.minor.cs.clone()
                    }
                });
                theme
                    .filter(|n| !n.is_empty())
                    .or_else(|| f.at("cs").map(str::to_owned))
            });
            [cs.unwrap_or_else(|| "Times New Roman".into()), find(false)]
        } else if east {
            [find(true), find(false)]
        } else {
            [find(false), find(true)]
        }
    }

    fn run_css(&self, r: &Run, east: bool, place: &Place, look: &Look<'_>) -> String {
        let [a, b] = self.font(r, east, look);
        let full = r.size();
        let mut size = full;
        let mut css = String::new();
        let mut up = r.num("position").unwrap_or(0.0) / 2.0;
        if up != 0.0 {
            css.push_str("--up:1;");
        }
        match r.val("vertAlign") {
            Some("superscript") => {
                size *= 0.65;
                up += full * 0.34;
            }
            Some("subscript") => {
                size *= 0.65;
                up -= full * 0.12;
            }
            _ => {}
        }
        if up != 0.0 {
            let _ = write!(css, "vertical-align:{}pt;", r2(up));
        }
        let _ = write!(
            css,
            "font-family:{};font-size:{}pt;",
            draw::family(&[&a, &b]),
            r2(size)
        );
        if r.on("b") {
            css.push_str("font-weight:700;");
        }
        if r.on("i") {
            css.push_str("font-style:italic;");
        }
        let back = shading(r.kid("shd"), look);
        let mark = r
            .val("highlight")
            .filter(|h| *h != "none")
            .and_then(draw::named);
        let dark = back.map_or(place.dark, |b| b.light() < 0.35);
        let color = r.kid("color").and_then(|c| color_of(c, "val", look));
        let auto = place
            .color
            .unwrap_or(if dark { Color::WHITE } else { Color::BLACK });
        let _ = write!(css, "color:{};", color.unwrap_or(auto).css());
        if let Some(c) = mark.or(back) {
            let _ = write!(css, "background:{};", c.css());
        }
        let mut deco = Vec::new();
        if let Some(u) = r
            .kid("u")
            .filter(|u| u.at("val").unwrap_or("single") != "none")
        {
            deco.push(if u.flag("over") == Some(true) {
                "overline"
            } else {
                "underline"
            });
            let style = match u.at("val").unwrap_or("single") {
                "double" => "double",
                "wave" | "wavyHeavy" | "wavyDouble" => "wavy",
                "dotted" | "dottedHeavy" => "dotted",
                v if v.contains("ash") || v.starts_with("dotD") => "dashed",
                "thick" => {
                    css.push_str("text-decoration-thickness:.1em;");
                    ""
                }
                _ => "",
            };
            if !style.is_empty() {
                let _ = write!(css, "text-decoration-style:{style};");
            }
            if let Some(c) = color_of(u, "color", look) {
                let _ = write!(css, "text-decoration-color:{};", c.css());
            }
        }
        if r.on("strike") || r.on("dstrike") {
            deco.push("line-through");
            if r.on("dstrike") && deco.len() == 1 {
                css.push_str("text-decoration-style:double;");
            }
        }
        if !deco.is_empty() {
            // 下划线从头画到尾，不避开字母的尾巴。
            let _ = write!(
                css,
                "text-decoration-line:{};text-decoration-skip-ink:none;",
                deco.join(" ")
            );
        }
        let grid = if east && !place.in_table {
            self.char_space
        } else {
            0.0
        };
        let gap = twips(r.num("spacing")) + grid;
        if gap != 0.0 {
            let _ = write!(css, "letter-spacing:{}pt;", r2(gap));
        }
        if r.on("caps") {
            css.push_str("text-transform:uppercase;");
        } else if r.on("smallCaps") {
            css.push_str("font-variant-caps:small-caps;");
        }
        if r.on("outline") {
            css.push_str("-webkit-text-stroke:.4pt currentcolor;-webkit-text-fill-color:#fff;");
        }
        if r.on("emboss") {
            css.push_str("color:#fff;text-shadow:.05em .05em 0 #555,-.02em -.02em 0 #ccc;");
        } else if r.on("imprint") {
            css.push_str("color:#fff;text-shadow:-.05em -.05em 0 #555,.02em .02em 0 #ccc;");
        } else if r.on("shadow") {
            css.push_str("text-shadow:.07em .07em 0 #aaa;");
        }
        if let Some(e) = r.val("em").filter(|e| *e != "none") {
            let (mark, at) = match e {
                "comma" => ("sesame", "over"),
                "circle" => ("open", "over"),
                "underDot" => ("dot", "under"),
                "overDot" => ("dot", "over"),
                _ => (
                    "dot",
                    if self.lang.starts_with("zh") {
                        "under"
                    } else {
                        "over"
                    },
                ),
            };
            let _ = write!(
                css,
                "text-emphasis:{mark};text-emphasis-position:{at} right;"
            );
        }
        if let Some(b) = r
            .kid("bdr")
            .and_then(|b| edge(Some(b), look, dark))
            .filter(|b| !b.is_empty())
        {
            let _ = write!(css, "border:{b};");
        }
        css.push_str(&effects(r, look));
        css
    }

    fn put(
        &self,
        s: &str,
        r: &Run,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
        out: &mut String,
    ) {
        // 复杂文种的字单独一段一段地写；标明了是从右往左的，整截都算。
        if !r.complex {
            let mut turned = r.clone();
            turned.complex = true;
            if r.on("rtl") || r.on("cs") {
                return self.put(s, &turned, place, look, kit, out);
            }
            if s.chars().any(draw::complex) {
                let mut rest = s;
                while let Some(c) = rest.chars().next() {
                    let is = draw::complex(c);
                    // 中间的空格跟着前面走。
                    let end = rest.find(|c: char| c != ' ' && draw::complex(c) != is);
                    let (a, b) = rest.split_at(end.unwrap_or(rest.len()));
                    rest = b;
                    if is {
                        self.put(a, &turned, place, look, kit, out);
                    } else {
                        self.plain(a, r, place, look, kit, out);
                    }
                }
                return;
            }
        }
        self.plain(s, r, place, look, kit, out);
    }

    /// 一截字，不用再分文种的。
    fn plain(
        &self,
        s: &str,
        r: &Run,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
        out: &mut String,
    ) {
        let hint = r.at_hint();
        let wide = r.num("w").filter(|w| (*w - 100.0).abs() > 1.0 && *w > 0.0);
        let small = r.on("smallCaps") && !r.on("caps");
        let mut parts = Vec::new();
        let words = r.val("u") == Some("words");
        for (east, s) in draw::split_word(s, hint) {
            let mut css = self.run_css(r, east, place, look);
            // “只给字加下划线”：空格底下不画。
            if words && s.contains(' ') {
                let bare = css.replace(
                    "text-decoration-line:underline",
                    "text-decoration-line:none",
                );
                for s in s.split_inclusive(' ') {
                    let (a, b) = s.split_at(s.trim_end_matches(' ').len());
                    for (css, s) in [(&css, a), (&bare, b)] {
                        if !s.is_empty() {
                            parts.push((east, css.clone(), s.to_owned()));
                        }
                    }
                }
                continue;
            }
            if small && !east {
                // 小型大写：Word 画成八成大小，不用字体自己的，也不用浏览器的七成。
                css = css.replace("font-variant-caps:small-caps;", "");
                let less = format!("{css}font-size:{}pt;", r2(r.size() * 0.8));
                let mut rest = s.as_str();
                while let Some(c) = rest.chars().next() {
                    let low = c.is_lowercase();
                    let end = rest
                        .find(|c: char| c.is_lowercase() != low)
                        .unwrap_or(rest.len());
                    let (a, b) = rest.split_at(end);
                    rest = b;
                    let (css, a) = if low {
                        (&less, a.to_uppercase())
                    } else {
                        (&css, a.to_owned())
                    };
                    parts.push((east, css.clone(), a));
                }
            } else {
                parts.push((east, css, s));
            }
        }
        for (east, css, s) in parts {
            let mut class = kit.class(&css);
            class.push('"');
            // 有底色的盖满整行高；东亚字体里的引号挨着别的标点要收窄。
            if css.contains("background:") {
                class.push_str(" data-h");
            }
            if east && s.contains(['“', '”', '‘', '’', '·']) {
                class.push_str(" data-e");
            }
            let s = shapes::tabs(&s);
            match wide {
                // 字符缩放：每个字单独压扁，还能照常换行。
                Some(w) if !s.contains('<') => {
                    let k = w / 100.0;
                    for c in s.chars().filter(|_| !s.contains('&')) {
                        let _ = write!(
                            out,
                            r#"<span class="t {class}><span class="nar" data-k="{}">{c}</span></span>"#,
                            r2(k)
                        );
                    }
                    if s.contains('&') {
                        let _ = write!(out, r#"<span class="t {class}>{s}</span>"#);
                    }
                }
                _ => {
                    let _ = write!(out, r#"<span class="t {class}>{s}</span>"#);
                }
            }
        }
    }

    /// 单元格、文本框、页眉里的内容。
    fn inner(&mut self, parent: &El, place: &Place, look: &Look<'_>, kit: &mut Kit) -> String {
        if self.depth > 24 {
            return String::new();
        }
        self.depth += 1;
        let fields = std::mem::take(&mut self.fields);
        let links = std::mem::take(&mut self.links);
        let mut flow = Flow::default();
        self.blocks(parent, &mut flow, place, look, kit, &mut |_, _, _| {});
        self.fields = fields;
        self.links = links;
        self.depth -= 1;
        // 单元格里最后一段的段后也占地方。
        if place.in_table && self.cell_gap && flow.after > 0.0 {
            let _ = write!(
                flow.out,
                r#"<div class="gap" style="block-size:{}pt"></div>"#,
                r2(flow.after)
            );
        }
        flow.out
    }

    fn blocks(
        &mut self,
        parent: &El,
        flow: &mut Flow,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
        section: &mut dyn FnMut(&mut Word, &mut Flow, &El),
    ) {
        let whole = (!self.review.markup)
            .then(|| review::joined(parent))
            .flatten();
        let parent = whole.as_ref().unwrap_or(parent);
        let mut i = 0;
        while let Some(k) = parent.kids.get(i) {
            i += 1;
            match &*k.name {
                "p" => {
                    if let Some(f) = k.down("pPr/framePr").cloned() {
                        // 同一个文本框的几段连在一起。
                        let mut inner = Flow::default();
                        let mut j = i - 1;
                        while let Some(p) = parent
                            .kids
                            .get(j)
                            .filter(|p| p.down("pPr/framePr").is_some_and(|g| g.attrs == f.attrs))
                        {
                            self.paragraph(p, &mut inner, place, look, kit);
                            j += 1;
                        }
                        i = j;
                        flow.lead.push_str(&self.frame(&f, &inner.out, place));
                        continue;
                    }
                    self.paragraph(k, flow, place, look, kit);
                    if let Some(s) = k.down("pPr/sectPr") {
                        section(self, flow, s);
                    }
                }
                "tbl" => {
                    self.lead_out(flow);
                    let t = self.table(k, place, look, kit);
                    if flow.after > 0.0 {
                        let _ = write!(
                            flow.out,
                            r#"<div class="gap" style="block-size:{}pt"></div>"#,
                            r2(flow.after)
                        );
                    }
                    flow.out.push_str(&t);
                    *flow = Flow {
                        out: std::mem::take(&mut flow.out),
                        ..Flow::default()
                    };
                }
                "sdt" => {
                    if let Some(c) = k.kid("sdtContent") {
                        self.blocks(c, flow, place, look, kit, section);
                    }
                }
                "customXml" | "ins" | "moveTo" | "smartTag" => {
                    self.blocks(k, flow, place, look, kit, section)
                }
                "altChunk" => flow.out.push_str(&shapes::note(
                    t!("嵌入文档，暂不支持显示"),
                    place.width.max(60.0),
                    40.0,
                )),
                "subDoc" => flow.out.push_str(&shapes::note(
                    t!("子文档，暂不支持显示"),
                    place.width.max(60.0),
                    40.0,
                )),
                "bookmarkStart" => self.marks.extend(k.at("name").map(link::name)),
                "commentRangeStart" => self.review.start(k.at("id")),
                "commentRangeEnd" => self.review.end(k.at("id")),
                "sectPr" => {
                    self.lead_out(flow);
                    section(self, flow, k);
                }
                _ => {}
            }
        }
        self.lead_out(flow);
    }

    /// 还没等到下一段的文本框，自己占一个空段。
    fn lead_out(&mut self, flow: &mut Flow) {
        if !flow.lead.is_empty() {
            let lead = std::mem::take(&mut flow.lead);
            let _ = write!(flow.out, r#"<div class="p">{lead}</div>"#);
        }
    }

    /// 图文框（`framePr`）：首字下沉，或者摆在页面某处的一块。
    fn frame(&mut self, f: &El, inner: &str, place: &Place) -> String {
        let t = |n: &str| f.num(n).map(|v| v / 20.0);
        if matches!(f.at("dropCap"), Some("drop" | "margin")) {
            return format!(
                r#"<span class="drop" style="margin-right:{}pt">{inner}</span>"#,
                r2(t("hSpace").unwrap_or(2.0))
            );
        }
        let w = t("w").unwrap_or(0.0);
        let h = |v: Option<&str>| {
            match v {
                Some("inside") => "left",
                Some("outside") => "right",
                Some(v) => match v {
                    "left" => "left",
                    "right" => "right",
                    _ => "center",
                },
                None => "",
            }
            .to_owned()
        };
        let x = f.at("xAlign").map_or_else(
            || r2(t("x").unwrap_or(0.0)).to_string(),
            |v| json(&h(Some(v))),
        );
        let y = match f.at("yAlign") {
            Some(v @ ("top" | "center" | "bottom")) => json(v),
            _ => r2(t("y").unwrap_or(0.0)).to_string(),
        };
        let hr = f
            .at("hAnchor")
            .unwrap_or("column")
            .replace("text", "column");
        let vr = f
            .at("vAnchor")
            .unwrap_or("paragraph")
            .replace("text", "paragraph");
        let wrap = if f.at("wrap") == Some("none") || f.at("wrap") == Some("notBeside") {
            "topAndBottom"
        } else {
            "square"
        };
        let (dh, dv) = (t("hSpace").unwrap_or(0.0), t("vSpace").unwrap_or(0.0));
        let style = if w > 0.0 {
            format!("width:{}pt", r2(w))
        } else {
            format!("width:max-content;max-width:{}pt", r2(place.width))
        };
        let height = t("h")
            .filter(|_| f.at("hRule").is_some())
            .map(|h| format!(";min-height:{}pt", r2(h)))
            .unwrap_or_default();
        self.anchor(
            &[&json(&hr), &x, &json(&vr), &y],
            wrap,
            (false, 0),
            [dv, dh, dv, dh],
            "both",
            &format!("{style}{height}"),
            inner,
        )
    }

    /// 浮动的东西叠在第几层：文件里写了的照写的，没写的按出现的先后。
    fn level(&mut self, given: Option<f64>) -> i64 {
        given.map_or_else(
            || {
                self.z += 1;
                self.z
            },
            // 浏览器的层次号是 32 位的。
            |z| z.clamp(0.0, 2e9) as i64,
        )
    }

    #[expect(clippy::too_many_arguments, reason = "都是锚点的参数，只有一处组装")]
    fn anchor(
        &mut self,
        at: &[&str; 4],
        wrap: &str,
        (behind, level): (bool, i64),
        gap: [f64; 4],
        side: &str,
        style: &str,
        inner: &str,
    ) -> String {
        let data = format!(
            r#"{{"hr":{},"x":{},"vr":{},"y":{},"wrap":"{wrap}","behind":{behind},"gap":[{},{},{},{}],"side":"{side}","z":{}}}"#,
            at[0],
            at[1],
            at[2],
            at[3],
            r2(gap[0]),
            r2(gap[1]),
            r2(gap[2]),
            r2(gap[3]),
            level
        );
        format!(
            r#"<span class="an" data-a='{}' style="{style}">{inner}</span>"#,
            attr(&data)
        )
    }

    fn paragraph(
        &mut self,
        p: &El,
        flow: &mut Flow,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
    ) {
        let direct = p.kid("pPr");
        let id = direct
            .and_then(|d| d.val("pStyle"))
            .filter(|s| self.styles.contains_key(*s))
            .unwrap_or(&self.default_p)
            .to_owned();
        // 编号自己的缩进，排在写着编号的那一层后面。
        let mut list: Option<(String, usize)> = None;
        let mut chain: Vec<El> = Vec::new();
        let mut sources: Vec<El> = direct.cloned().into_iter().collect();
        sources.extend(self.style_parts(&id, "pPr"));
        let level_of = |e: &El| e.down("numPr").and_then(|n| n.val_num("ilvl"));
        for (i, s) in sources.iter().enumerate() {
            chain.push(s.clone());
            if let (None, Some(n)) = (&list, s.kid("numPr")) {
                let num = n.val("numId").map(str::to_owned).or_else(|| {
                    sources[i..]
                        .iter()
                        .find_map(|s| s.down("numPr")?.val("numId").map(str::to_owned))
                });
                let Some(num) = num else { continue };
                let level = sources[i..]
                    .iter()
                    .find_map(level_of)
                    .unwrap_or(0.0)
                    .clamp(0.0, 8.0) as usize;
                if let Some(l) = self.nums.get(&num).and_then(|n| n.levels.get(level)) {
                    chain.extend(l.p.clone());
                }
                list = Some((num, level));
            }
        }
        chain.extend(place.table_p.iter().cloned());
        chain.extend(self.base_p.clone());
        let list = list.filter(|(n, _)| n != "0" && self.nums.contains_key(n));
        let props = Para(chain);
        let base = Run {
            para: self.style_parts(&id, "rPr"),
            toc: self
                .styles
                .get(&id)
                .and_then(|s| s.e.val("name"))
                .is_some_and(|n| n.starts_with("toc ")),
            table: place.table_r.clone(),
            base: self.base_r.clone(),
            ..Run::default()
        };
        let mark = self.run(direct.and_then(|d| d.kid("rPr")), &base);
        let em = {
            // 按“字符数”缩进时，用正文的字号算。
            let first = p.kids.iter().find(|k| k.is("r")).and_then(|r| r.kid("rPr"));
            self.run(first, &base).size()
        };

        let mut css = String::new();
        // 间距。
        let pitch = self.grid.unwrap_or(12.0);
        let space = |side: &str| {
            if props
                .at("spacing", &format!("{side}Autospacing"))
                .is_some_and(truth)
            {
                return 14.0;
            }
            match props
                .num("spacing", &format!("{side}Lines"))
                .filter(|v| *v > 0.0)
            {
                Some(l) => l / 100.0 * pitch,
                None => twips(props.num("spacing", side)),
            }
        };
        let contextual = props.on("contextualSpacing").unwrap_or(false);
        let same = flow.style == id;
        let mut before = if contextual && same {
            0.0
        } else {
            space("before")
        };
        let after = if flow.contextual && same {
            0.0
        } else {
            flow.after
        };
        // 上一段的段后和这一段的段前取大的那个；老文档写明了才相加。
        before = if self.add_space {
            before + after
        } else {
            before.max(after)
        };
        // 边框和底纹。
        let mut frame = String::new();
        let shade = shading(props.kid("shd"), look);
        if let Some(c) = shade {
            let _ = write!(frame, "background:{};", c.css());
        }
        let borders = props.kid("pBdr");
        let side = |n: &str| {
            borders
                // 单独的竖线也在段落的左边。
                .and_then(|b| b.kid(n).or_else(|| b.kid("bar").filter(|_| n == "left")))
                .and_then(|e| Some((edge(Some(e), look, false)?, e.num("space").unwrap_or(0.0))))
                .filter(|e| !e.0.is_empty())
        };
        let left = indent(&props, "left", "start", em);
        let right = indent(&props, "right", "end", em);
        let mut first = match props.num("ind", "firstLineChars").filter(|v| *v != 0.0) {
            Some(c) => c / 100.0 * em,
            None => twips(props.num("ind", "firstLine")),
        };
        let hanging = match props.num("ind", "hangingChars").filter(|v| *v != 0.0) {
            Some(c) => c / 100.0 * em,
            None => twips(props.num("ind", "hanging")),
        };
        // 直接写的首行缩进压过样式里的悬挂缩进，反过来也一样。
        let which = props.0.iter().find_map(|e| {
            let i = e.kid("ind")?;
            let h = i.at("hanging").or(i.at("hangingChars"));
            let f = i.at("firstLine").or(i.at("firstLineChars"));
            (h.is_some() || f.is_some()).then_some(h.is_some())
        });
        if which == Some(true) && hanging != 0.0 {
            first = -hanging;
        }
        // 缩进说的是行首、行尾，边框说的是左边、右边：从右往左的段落里两样正好对调。
        let rtl = props.on("bidi").unwrap_or(false);
        let ends = [
            ("start", left, if rtl { "right" } else { "left" }),
            ("end", right, if rtl { "left" } else { "right" }),
        ];
        let mut edges = String::new();
        for (k, inset, n) in ends {
            if let Some((b, s)) = side(n) {
                let _ = write!(
                    edges,
                    "border-inline-{k}:{b};margin-inline-{k}:{}pt;padding-inline-{k}:{}pt;",
                    r2(inset - s),
                    r2(s)
                );
            }
        }
        if self.open {
            // LibreOffice 的边框画在缩进的里面，Word 画在外面。
            edges.clear();
            for (k, d, n) in ends {
                if let Some((b, s)) = side(n) {
                    let _ = write!(
                        edges,
                        "border-inline-{k}:{b};margin-inline-{k}:{}pt;padding-inline-{k}:{}pt;",
                        r2(d),
                        r2(s)
                    );
                }
            }
        }
        let framed = !edges.is_empty();
        // 框的影子。
        if let Some((c, x, y)) = borders
            .and_then(|b| b.kid("cast"))
            .and_then(|c| Some((c.at("color")?, c.num("x")?, c.num("y")?)))
        {
            let _ = write!(
                frame,
                "box-shadow:{}pt {}pt 0 #{};",
                r2(x),
                r2(y),
                escape(c)
            );
        }
        let tops = [side("top"), side("bottom"), side("between")];
        let key = if tops.iter().any(Option::is_some) || framed || shade.is_some() {
            format!("{frame}{edges}{tops:?}{}{}", r2(left), r2(right))
        } else {
            String::new()
        };
        let joined = !key.is_empty() && key == flow.frame;
        css.push_str(&frame);
        css.push_str(&edges);
        if joined {
            // 连着的同样的框：上一段的下边框去掉，这一段不画上边框，间距也留在框里。
            if tops[1].is_some()
                && let Some(i) = flow.out.rfind("<div class=\"p ")
                && let Some(j) = flow.out[i..].find('>')
            {
                flow.out.insert_str(i + j, " data-j=\"\"");
            }
            if let Some((b, s)) = &tops[2] {
                let _ = write!(css, "border-block-start:{b};");
                before += s;
            }
            let _ = write!(css, "padding-block-start:{}pt;", r2(before));
            before = 0.0;
        } else if let Some((b, s)) = &tops[0] {
            let _ = write!(
                css,
                "border-block-start:{b};padding-block-start:{}pt;",
                r2(*s)
            );
        }
        if let Some((b, s)) = &tops[1] {
            let _ = write!(css, "border-block-end:{b};padding-block-end:{}pt;", r2(*s));
        }
        if before != 0.0 {
            let _ = write!(css, "margin-block-start:{}pt;", r2(before));
        }
        if !framed {
            // 有底纹的，缩进的地方不上色。
            let k = if shade.is_some() || tops[0].is_some() || tops[1].is_some() {
                "margin"
            } else {
                "padding"
            };
            if left != 0.0 {
                let _ = write!(css, "{k}-inline-start:{}pt;", r2(left));
            }
            if right != 0.0 {
                let _ = write!(css, "{k}-inline-end:{}pt;", r2(right));
            }
        }
        if first != 0.0 {
            let _ = write!(css, "text-indent:{}pt;", r2(first));
        }
        // “左对齐”说的是靠行首。
        css.push_str(match props.at("jc", "val").unwrap_or("left") {
            "center" => "text-align:center;",
            "right" | "end" => "text-align:end;",
            "both" | "lowKashida" | "mediumKashida" | "highKashida" => "text-align:justify;",
            "distributeSpace" => "text-align:justify;text-align-last:justify;",
            "distribute" => {
                "text-align:justify;text-align-last:justify;text-justify:inter-character;"
            }
            _ => "",
        });
        if rtl {
            css.push_str("direction:rtl;");
        }
        if props.on("autoSpaceDE") == Some(false) {
            css.push_str("text-autospace:no-autospace;");
        }
        // 行距。
        let line = props.num("spacing", "line");
        let snap = self.grid.filter(|_| {
            props.on("snapToGrid") != Some(false) && (!place.in_table || self.grid_in_tables)
        });
        let mut height = match (props.at("spacing", "lineRule"), line) {
            (Some("exact"), Some(v)) => format!("x{}", r2(v / 20.0)),
            (Some("atLeast"), Some(v)) => format!("a{}", r2(v / 20.0)),
            // 下面四种是 Hangul 的：字靠着行的上沿，多出来的都在下面。
            (Some("times"), Some(v)) => format!("h{}", r2(v / 1000.0)),
            (Some("between"), Some(v)) => format!("s{}", r2((v / 20.0).max(0.0))),
            (Some("fixed"), Some(v)) => format!("f{}", r2(v / 20.0)),
            (Some("least"), Some(v)) => format!("l{}", r2(v / 20.0)),
            (_, v) => format!("m{}", r2(v.unwrap_or(240.0) / 240.0)),
        };
        if let Some(g) = snap {
            let _ = write!(height, "g{}", r2(g));
        }
        let mut class = format!("p {}", kit.class(&css));
        let words = review::spoken(p, true);
        for (on, name) in [
            (props.on("wordWrap") != Some(false) && korean(&words), " ko"),
            (props.on("keepNext") == Some(true), " kn"),
            (props.on("keepLines") == Some(true), " kl"),
            (props.on("widowControl") == Some(false), " nw"),
            (props.on("overflowPunct") == Some(false), " nh"),
        ] {
            if on {
                class.push_str(name);
            }
        }
        let mut open = format!(r#"<div class="{class}" data-l="{height}""#);
        if props.on("suppressLineNumbers") == Some(true) {
            open.push_str(" data-u=\"\"");
        }
        if !key.is_empty() {
            open.push_str(" data-x=\"\"");
        }
        let marks = link::marks(&link::bookmarks(p, &mut self.marks));
        // 制表位，靠前的来源可以取消靠后的。
        let mut stops: Vec<(f64, String, String)> = Vec::new();
        // 竖线制表位不管字停在哪儿，只在那个地方画一条竖线。
        let mut bars: Vec<f64> = Vec::new();
        for t in props
            .0
            .iter()
            .rev()
            .filter_map(|e| e.kid("tabs"))
            .flat_map(|t| t.all("tab"))
        {
            let at = twips(t.num("pos"));
            stops.retain(|s| (s.0 - at).abs() > 0.3);
            bars.retain(|b| (b - at).abs() > 0.3);
            let kind = t.at("val").unwrap_or("left");
            if kind == "bar" {
                bars.push(at);
            } else if kind != "clear" {
                stops.push((at, kind.to_owned(), t.at("leader").unwrap_or("").to_owned()));
            }
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let stops: Vec<String> = stops
            .iter()
            .map(|(a, k, l)| format!("[{},\"{k}\",\"{l}\"]", r2(*a)))
            .collect();
        if !bars.is_empty() && !rtl {
            // 这一段的框从哪儿起，制表位却是从版心的边量的。
            let from = match side("left") {
                Some((_, s)) => left - if self.open { 0.0 } else { s },
                None if !framed && (shade.is_some() || tops[..2].iter().any(Option::is_some)) => {
                    left
                }
                None => 0.0,
            };
            let each = |f: &dyn Fn(f64) -> String| {
                let v: Vec<String> = bars.iter().map(|b| f(b - from)).collect();
                v.join(",")
            };
            let _ = write!(
                open,
                r#" style="background-image:{};background-position:{};background-size:.6pt 100%;background-repeat:no-repeat""#,
                each(&|_| "linear-gradient(#000,#000)".into()),
                each(&|x| format!("{}pt 0", r2(x)))
            );
        }
        let place = &Place {
            dark: shade.map_or(place.dark, |c| c.light() < 0.35),
            ..place.clone()
        };

        let mut html = std::mem::take(&mut flow.lead);
        let lead = html.len();
        let number = list
            .as_ref()
            .map(|(n, l)| self.number(n, *l, &mark, place, look, kit));
        if let Some(c) = direct.and_then(|d| d.kid("pPrChange")) {
            let what = review::differences(c.kid("pPr"), direct.unwrap_or(c));
            self.review.reshaped(c, what);
        }
        if props.on("columnBreakBefore") == Some(true) {
            flow.out
                .push_str(r#"<div class="brk" data-b="column"></div>"#);
        }
        if props.on("pageBreakBefore") == Some(true) {
            flow.out
                .push_str(r#"<div class="brk" data-b="before"></div>"#);
        }
        if let Some((h, _)) = &number {
            html.push_str(h);
        }
        let mut parts = vec![html];
        self.outline = props
            .kid("outlineLvl")
            .and_then(|o| o.num("val"))
            .filter(|v| *v < 9.0)
            .map(|v| v as usize);
        self.runs(p, &base, place, look, kit, &mut parts);
        self.review.settle(&mut parts);
        let outline = props
            .kid("outlineLvl")
            .and_then(|o| o.num("val"))
            .filter(|v| *v < 9.0 && place.body && !words.trim().is_empty());
        if let Some(o) = outline {
            let label = number.as_ref().map(|n| n.1.as_str()).unwrap_or("");
            let _ = write!(
                open,
                r#" data-o='{},{}'"#,
                o as u32,
                attr(&json(&format!(
                    "{label}{}",
                    words.split_whitespace().collect::<Vec<_>>().join(" ")
                )))
            );
        }
        if !self.running && self.wanted.contains(&id) {
            let label = number.as_ref().map_or("", |n| n.1.trim());
            let _ = write!(
                open,
                " data-y='{}'",
                attr(&format!("[{},{},{}]", json(&id), json(&words), json(label)))
            );
        }
        let count = parts.len();
        // 书签多半在字上：段落被分页符断开的，算最后有字的那一截。
        let full = |p: &String| !p.rsplit('\u{1}').next().unwrap_or("").is_empty();
        let main = parts.iter().rposition(full).unwrap_or(0);
        for (i, part) in parts.into_iter().enumerate() {
            let open = if i == main {
                format!("{open}{marks}")
            } else {
                open.clone()
            };
            let tail = i + 1 == count;
            let bare = part.len() == if i == 0 { lead } else { 0 };
            // 分页符后面什么都没有，就不在下一页留一个空行。
            if i > 0 && bare && tail && part.is_empty() {
                break;
            }
            if let Some(rest) = part.strip_prefix('\u{1}') {
                let (kind, rest) = rest.split_once('\u{1}').unwrap_or((rest, ""));
                let _ = write!(flow.out, r#"<div class="brk" data-b="{kind}"></div>"#);
                if rest.is_empty() && tail {
                    break;
                }
                let _ = write!(flow.out, r#"{open} data-c="""#);
                self.close(flow, rest, &mark, place, look, kit, &stops);
                continue;
            }
            flow.out.push_str(&open);
            self.close(flow, &part, &mark, place, look, kit, &stops);
        }
        flow.after = space("after");
        flow.style = id;
        flow.contextual = contextual;
        flow.frame = key;
    }

    #[expect(clippy::too_many_arguments, reason = "写完一段的收尾")]
    fn close(
        &self,
        flow: &mut Flow,
        part: &str,
        mark: &Run,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
        stops: &[String],
    ) {
        if part.contains(r#"class="tab"#) {
            let _ = write!(
                flow.out,
                r#" data-t='[{}]' data-d="{}""#,
                stops.join(","),
                r2(self.tab)
            );
        }
        flow.out.push('>');
        flow.out.push_str(part);
        // 空段落的高度由段落标记的字体定；末尾的换行后面也有一行。
        if !part.contains("class=\"t ") || part.ends_with("<br></span>") {
            let east = self.lang.starts_with("zh") || self.lang.starts_with("ja");
            let class = kit.class(&self.run_css(mark, east && mark.at_hint(), place, look));
            let _ = write!(flow.out, r#"<span class="t {class}">&#8203;</span>"#);
        }
        flow.out.push_str("</div>\n");
    }

    /// 段落的编号：网页和纯文字各一份。
    fn number(
        &mut self,
        num: &str,
        level: usize,
        mark: &Run,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
    ) -> (String, String) {
        let Some(n) = self.nums.get_mut(num) else {
            return (String::new(), String::new());
        };
        let counts = self.counts.entry(n.base.clone()).or_default();
        if !n.begun {
            // 同一套编号另起一份，写明了从头数的才从头数。
            n.begun = true;
            for (i, s) in n.starts.iter().enumerate() {
                if *s {
                    counts[i] = None;
                }
            }
        }
        let Some(l) = n.levels.get(level).cloned() else {
            return (String::new(), String::new());
        };
        counts[level] = Some(counts[level].map_or(l.start, |c| c + 1));
        for (i, count) in counts.iter_mut().enumerate().skip(level + 1) {
            let r = n.levels.get(i).and_then(|l| l.restart);
            if r != Some(0) && r.is_none_or(|r| (level as i64) < r) {
                *count = None;
            }
        }
        let mut text = String::new();
        let mut c = l.text.chars().peekable();
        while let Some(ch) = c.next() {
            if ch == '%'
                && let Some(d) = c.peek().and_then(|d| d.to_digit(10)).filter(|d| *d > 0)
            {
                c.next();
                let i = d as usize - 1;
                let Some(at) = n.levels.get(i) else { continue };
                let v = counts[i].unwrap_or(at.start);
                let kind = if l.legal && i != level {
                    "decimal"
                } else {
                    &at.kind
                };
                text.push_str(&numbers::count(v, kind));
            } else {
                text.push(ch);
            }
        }
        if l.kind == "none" && !l.text.contains('%') && l.text.is_empty() {
            text.clear();
        }
        // 编号的字体：编号自己写的，盖在段落标记的上面；下划线不跟着段落走。
        let mut r = mark.clone();
        if let Some(own) = &l.r {
            r.para.insert(0, own.clone());
            if let Some(d) = r.direct.take() {
                r.para.insert(1, d);
            }
        }
        let mut html = String::new();
        if let Some(p) = l.picture.as_ref().and_then(|p| kit.picture(p)) {
            let _ = write!(
                html,
                r#"<img data-p="{p}" style="height:{}pt">"#,
                r2(r.size() * 0.8)
            );
        } else if !text.is_empty() {
            if l.kind == "bullet" {
                text = draw::dingbats(&self.font(&r, false, look)[0], &text);
            }
            self.put(&text, &r, place, look, kit, &mut html);
        }
        html = html.replace("text-decoration", "x-text-decoration");
        if !l.side.is_empty() {
            html = format!(r#"<span class="{}"><span>{html}</span></span>"#, l.side);
        }
        if !html.is_empty() || !l.text.is_empty() {
            let class = kit.class(&self.run_css(&r, false, place, look));
            match l.suff.as_str() {
                "nothing" => {}
                "space" => {
                    let _ = write!(html, r#"<span class="t {class}"> </span>"#);
                }
                _ => {
                    // 编号正好顶到悬挂缩进，新版 Word 就接着写，老版要跳到下一个制表位。
                    let snug = if self.old { "" } else { " in" };
                    let _ = write!(
                        html,
                        r#"<span class="t {class}"><span class="tab num{snug}"></span></span>"#
                    );
                }
            }
        }
        let plain = if text.is_empty() || l.kind == "bullet" {
            String::new()
        } else {
            format!("{text} ")
        };
        (html, plain)
    }

    /// 正在写的字、图指着哪：最里面的一层说了算。
    fn link(&self) -> Option<&str> {
        let f = self.fields.iter().rev().find_map(|f| f.link.as_deref());
        f.or_else(|| self.links.iter().rev().find_map(|l| l.as_deref()))
    }

    fn visible(&self) -> bool {
        self.fields.iter().all(|f| f.shown && !f.hide)
    }

    /// 域的代码说完了，看看要不要自己写点什么。
    fn field(
        &mut self,
        run: &Run,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
        out: &mut String,
    ) {
        let Some(f) = self.fields.last_mut() else {
            return;
        };
        let code = f.code.trim().to_owned();
        f.link = link::field(&code);
        let name = code.split([' ', '\\']).next().unwrap_or("").to_uppercase();
        match name.as_str() {
            "PAGE" | "NUMPAGES" | "SECTIONPAGES" => {
                f.hide = true;
                let hidden = self.fields.len() > 1
                    && !self.fields[..self.fields.len() - 1]
                        .iter()
                        .all(|f| f.shown && !f.hide);
                if !hidden {
                    let class = kit.class(&self.run_css(run, false, place, look));
                    // 写明了用哪种数字的，不跟着这一节的页码格式走。
                    let kind = code
                        .split("\\*")
                        .skip(1)
                        .find_map(|s| numbers::switch(s.split_whitespace().next()?));
                    let names = kind.map_or(String::new(), |k| {
                        let most = if k == "decimal" { 0 } else { 400 };
                        let v: Vec<String> =
                            (1..=most).map(|i| json(&numbers::count(i, k))).collect();
                        format!(" data-n='[{}]'", attr(&v.join(",")))
                    });
                    let _ = write!(
                        out,
                        r#"<span class="t {class}"><span class="pg" data-f="{name}"{names}>0</span></span>"#
                    );
                }
            }
            "AUTONUM" | "AUTONUMLGL" | "AUTONUMOUT" | "LISTNUM" => {
                f.hide = true;
                let text = self.auto(&name, &code);
                self.put(&text, run, place, look, kit, out);
            }
            "MACROBUTTON" => {
                f.hide = true;
                let text = code.splitn(3, ' ').nth(2).unwrap_or("").to_owned();
                self.put(&text, run, place, look, kit, out);
            }
            "EQ" => {
                f.hide = true;
                self.equation(&code, run, place, look, kit, out);
            }
            "FORMCHECKBOX" => {
                let Some(b) = f.form.as_ref().and_then(|f| f.kid("checkBox")).cloned() else {
                    return;
                };
                f.hide = true;
                let on = b.on("checked").or(b.on("default")).unwrap_or(false);
                let mut run = run.clone();
                if let Some(v) = b.val("size") {
                    run.direct = Some(with(run.direct.as_ref(), "sz", v));
                }
                self.put(if on { "☒" } else { "☐" }, &run, place, look, kit, out);
            }
            "FORMDROPDOWN" => {
                let Some(l) = f.form.as_ref().and_then(|f| f.kid("ddList")).cloned() else {
                    return;
                };
                f.hide = true;
                let i = l.val_num("result").or(l.val_num("default")).unwrap_or(0.0);
                let text = l.all("listEntry").nth(i as usize);
                let text = text.and_then(|t| t.at("val")).unwrap_or("").to_owned();
                self.put(&text, run, place, look, kit, out);
            }
            "STYLEREF" if self.running => {
                // 每页不一样，分好页再填；填不上的用文件里存着的。
                if let Some((id, how)) = self.refers(&code) {
                    let class = kit.class(&self.run_css(run, false, place, look));
                    let _ = write!(
                        out,
                        r#"<span class="sr" data-y='{}' data-w="{how}" data-k="{class}">"#,
                        attr(&json(&id))
                    );
                    self.wanted.insert(id);
                    if let Some(f) = self.fields.last_mut() {
                        f.wrapped = true;
                    }
                }
            }
            _ => {}
        }
    }

    /// 自己数数的域写成什么：文件里不存结果，打开时才算。
    fn auto(&mut self, name: &str, code: &str) -> String {
        const OUTLINE: [(&str, &str, &str); 9] = [
            ("", "upperRoman", "."),
            ("", "upperLetter", "."),
            ("", "decimal", "."),
            ("", "lowerLetter", ")"),
            ("(", "decimal", ")"),
            ("(", "lowerLetter", ")"),
            ("(", "lowerRoman", ")"),
            ("(", "lowerLetter", ")"),
            ("(", "lowerRoman", ")"),
        ];
        const LIST: [(&str, &str, &str); 9] = [
            ("", "decimal", ")"),
            ("", "lowerLetter", ")"),
            ("", "lowerRoman", ")"),
            ("(", "decimal", ")"),
            ("(", "lowerLetter", ")"),
            ("(", "lowerRoman", ")"),
            ("", "decimal", "."),
            ("", "lowerLetter", "."),
            ("", "lowerRoman", "."),
        ];
        let switch = |k: char| {
            let mut parts = code.split('\\').skip(1);
            let s = parts.find(|s| s.starts_with(k))?;
            Some(s[k.len_utf8()..].trim().trim_matches('"').to_owned())
        };
        let list = name == "LISTNUM";
        let set = if list {
            let own = code.split('\\').next().unwrap_or("");
            let own = own.split_whitespace().nth(1).unwrap_or("NumberDefault");
            own.trim_matches('"').to_lowercase()
        } else {
            String::new()
        };
        let level = if list {
            let l = switch('l').and_then(|l| number(&l)).unwrap_or(1.0);
            (l.max(1.0) as usize - 1).min(8)
        } else {
            self.outline.map_or(8, |l| l.min(8))
        };
        let counts = self.counts.entry(format!("{name} {set}")).or_default();
        let start = list.then(|| switch('s').and_then(|s| number(&s))).flatten();
        let n = start.map_or(counts[level].unwrap_or(0) + 1, |s| s as i64);
        counts[level] = Some(n);
        counts[level + 1..].fill(None);
        let one = |(a, kind, b): (&str, &str, &str)| format!("{a}{}{b}", numbers::count(n, kind));
        if name == "AUTONUMLGL" || set == "legaldefault" {
            // 正文里的只写自己的数，标题连着上面几级。
            let from = if !list && self.outline.is_none() {
                8
            } else {
                0
            };
            let v: Vec<String> = counts[from..=level]
                .iter()
                .map(|c| c.unwrap_or(1).to_string())
                .collect();
            let mark = switch('s').filter(|s| !list && !s.is_empty());
            let end = if code.contains("\\e") { "" } else { "." };
            v.join(mark.as_deref().unwrap_or(".")) + end
        } else if name == "AUTONUMOUT" || set == "outlinedefault" {
            let body = !list && self.outline.is_none();
            one(OUTLINE[if body { 0 } else { level }])
        } else if list {
            one(LIST[level])
        } else {
            let mark = switch('s').filter(|s| !s.is_empty());
            format!("{n}{}", mark.as_deref().unwrap_or("."))
        }
    }

    /// `STYLEREF` 引用哪个样式，后面跟着哪几个开关。
    fn refers(&self, code: &str) -> Option<(String, String)> {
        let rest = code.get(8..)?.trim();
        let (name, rest) = match rest.strip_prefix(['"', '“']) {
            Some(r) => r.split_once(['"', '”'])?,
            None => rest.split_once(' ').unwrap_or((rest, "")),
        };
        let how: String = rest
            .split('\\')
            .skip(1)
            .filter_map(|s| s.chars().next())
            .filter(|c| c.is_ascii_alphabetic())
            .collect();
        // 只写一个数的是第几级标题；内置的标题，界面是什么语言就写成什么。
        let level = name.trim_start_matches(|c: char| !c.is_ascii_digit());
        let built = level.len() == 1
            && [
                "",
                "标题",
                "標題",
                "見出し",
                "제목",
                "heading",
                "überschrift",
                "titre",
            ]
            .contains(&name[..name.len() - 1].trim().to_lowercase().as_str());
        let name = if built {
            format!("heading {level}")
        } else {
            name.to_lowercase()
        };
        let mut found: Vec<&String> = self
            .styles
            .iter()
            .filter(|(id, s)| {
                let own = s.e.val("name").unwrap_or("").to_lowercase();
                let other = s.e.val("aliases").unwrap_or("").to_lowercase();
                own == name
                    || id.to_lowercase() == name
                    || other.split(',').any(|a| a.trim() == name)
            })
            .map(|s| s.0)
            .collect();
        found.sort();
        Some((found.first()?.to_string(), how))
    }

    /// `EQ` 域：分数、根号、带圈字和注音。
    fn equation(
        &self,
        code: &str,
        run: &Run,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
        out: &mut String,
    ) {
        let class = kit.class(&self.run_css(run, false, place, look));
        let s = super::field::to_html(&super::field::read(code), run.size(), &mut |t| {
            let mut s = String::new();
            self.put(t, run, place, look, kit, &mut s);
            s
        });
        let _ = write!(out, r#"<span class="t {class}">{s}</span>"#);
    }

    /// 一段里的文字和图。`parts` 里每多一项，就是被分页符、分栏符断开了一次。
    fn runs(
        &mut self,
        parent: &El,
        base: &Run,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
        parts: &mut Vec<String>,
    ) {
        let mut at = 0;
        while let Some(k) = parent.kids.get(at) {
            at += 1;
            match &*k.name {
                // “调整宽度”：编号相同的几截字，合起来正好这么宽。
                "r" if k
                    .down("rPr/fitText")
                    .is_some_and(|f| f.num("val").is_some()) =>
                {
                    let of = |k: &El| {
                        let f = k.down("rPr/fitText")?;
                        Some((f.at("id").map(str::to_owned), f.num("val")?.to_bits()))
                    };
                    let same = of(k);
                    let more = parent.kids[at..].iter();
                    at += more.take_while(|n| n.is("r") && of(n) == same).count();
                    let from = parent.kids[..at].iter().rposition(|n| std::ptr::eq(n, k));
                    let mut some = vec![String::new()];
                    for r in &parent.kids[from.unwrap_or(at - 1)..at] {
                        self.one_run(r, base, place, look, kit, &mut some);
                    }
                    let w = same.map_or(0.0, |s| f64::from_bits(s.1) / 20.0);
                    let s = some.concat();
                    if !s.is_empty() {
                        push(
                            parts,
                            &format!(r#"<span class="fw" data-w="{}">{s}</span>"#, r2(w)),
                        );
                    }
                }
                "subDoc" => push(
                    parts,
                    &shapes::note(t!("子文档，暂不支持显示"), place.width.max(60.0), 40.0),
                ),
                "r" => self.one_run(k, base, place, look, kit, parts),
                "hyperlink" => {
                    let to = match k.at("r:id").and_then(|id| look.rels.link(id)) {
                        Some(to) => link::join(&to, k.at("anchor")),
                        None => link::join(k.at("href").unwrap_or(""), k.at("anchor")),
                    };
                    self.links.push(to);
                    self.runs(k, base, place, look, kit, parts);
                    self.links.pop();
                }
                "smartTag" | "customXml" | "dir" | "bdo" => {
                    self.runs(k, base, place, look, kit, parts)
                }
                "ins" | "moveTo" | "del" | "moveFrom" => {
                    let mark = match &*k.name {
                        "ins" => Mark::Added,
                        "moveTo" => Mark::MovedHere,
                        "del" => Mark::Removed,
                        _ => Mark::MovedAway,
                    };
                    let gone = matches!(mark, Mark::Removed | Mark::MovedAway);
                    if gone && !self.review.markup {
                        self.review.gone(mark, k, k);
                    } else {
                        self.review.begin(mark, k);
                        self.runs(k, base, place, look, kit, parts);
                        self.review.finish();
                    }
                }
                "commentRangeStart" => self.review.start(k.at("id")),
                "commentRangeEnd" => self.review.end(k.at("id")),
                "changeStart" => self.review.enter(k),
                "changeEnd" => self.review.leave(k),
                "sdt" => {
                    if let Some(c) = k.kid("sdtContent") {
                        self.runs(c, base, place, look, kit, parts);
                    }
                }
                "fldSimple" => {
                    let run = self.run(k.find("rPr"), base);
                    self.fields.push(Field {
                        code: k.at("instr").unwrap_or("").to_owned(),
                        form: None,
                        link: None,
                        shown: true,
                        hide: false,
                        wrapped: false,
                    });
                    let mut s = String::new();
                    self.field(&run, place, look, kit, &mut s);
                    push(parts, &s);
                    if self.visible() {
                        self.runs(k, base, place, look, kit, parts);
                    }
                    if self.fields.pop().is_some_and(|f| f.wrapped) {
                        push(parts, "</span>");
                    }
                }
                "oMath" | "oMathPara" => {
                    let run = self.run(k.find("rPr").filter(|r| r.kid("rFonts").is_some()), base);
                    let class = kit.class(&self.run_css(&run, false, place, look));
                    let block = match k.down("oMathParaPr/jc").and_then(|j| j.at("val")) {
                        _ if !k.is("oMathPara") => "",
                        Some("left") => " mp ml",
                        Some("right") => " mp mr",
                        _ => " mp",
                    };
                    push(
                        parts,
                        &format!(
                            r#"<span class="t {class}{block}">{}</span>"#,
                            super::math::to_html(k)
                        ),
                    );
                }
                _ => {}
            }
        }
    }

    fn one_run(
        &mut self,
        r: &El,
        base: &Run,
        place: &Place,
        look: &Look<'_>,
        kit: &mut Kit,
        parts: &mut Vec<String>,
    ) {
        let run = self.run(r.kid("rPr"), base);
        let hidden = run.on("vanish");
        let called = r
            .down("rPr/rStyle")
            .and_then(|s| s.at("val"))
            .filter(|s| !self.running && self.wanted.contains(*s))
            .map(|id| attr(&json(id)));
        let change = r.kid("rPr").and_then(|p| Some((p, p.kid("rPrChange")?)));
        if let Some((now, c)) = change {
            let what = match c.kid("rPr") {
                Some(old) => review::differences(Some(old), now),
                None => t!("格式更改").into(),
            };
            self.review.restyle(c, what);
        }
        for k in &r.kids {
            // 域的开始和结束，藏起来的文字里也要认。
            match &*k.name {
                "fldChar" => {
                    let mut s = String::new();
                    match k.at("fldCharType") {
                        Some("begin") => self.fields.push(Field {
                            code: String::new(),
                            form: k.kid("ffData").cloned(),
                            link: None,
                            shown: false,
                            hide: false,
                            wrapped: false,
                        }),
                        Some("separate") => {
                            self.field(&run, place, look, kit, &mut s);
                            if let Some(f) = self.fields.last_mut() {
                                f.shown = true;
                            }
                        }
                        _ => {
                            if self.fields.last().is_some_and(|f| !f.shown) {
                                self.field(&run, place, look, kit, &mut s);
                            }
                            if self.fields.pop().is_some_and(|f| f.wrapped) {
                                s.push_str("</span>");
                            }
                        }
                    }
                    push(parts, &s);
                    continue;
                }
                "instrText" | "delInstrText" => {
                    if let Some(f) = self.fields.last_mut().filter(|f| !f.shown) {
                        f.code.push_str(&k.text);
                    }
                    continue;
                }
                "commentReference" => {
                    self.review.at(k.at("id"));
                    continue;
                }
                _ => {}
            }
            if hidden || !self.visible() {
                continue;
            }
            let mut s = String::new();
            match &*k.name {
                "t" | "delText" => match run.kid("eastAsianLayout") {
                    Some(l) if l.flag("combine") == Some(true) => {
                        // 两行小字占一行的高，外面可以有括号。
                        let (a, b) = match l.at("combineBrackets") {
                            Some("round") => ("（", "）"),
                            Some("square") => ("［", "］"),
                            Some("angle") => ("〈", "〉"),
                            Some("curly") => ("｛", "｝"),
                            _ => ("", ""),
                        };
                        let n = k.text.chars().count().div_ceil(2);
                        let (one, two): (String, String) = (
                            k.text.chars().take(n).collect(),
                            k.text.chars().skip(n).collect(),
                        );
                        let class = kit.class(&self.run_css(&run, true, place, look));
                        let _ = write!(
                            s,
                            r#"<span class="t {class}">{a}<span class="tw"><span>{}</span><span>{}</span></span>{b}</span>"#,
                            escape(&one),
                            escape(&two)
                        );
                    }
                    Some(l) if l.flag("vert") == Some(true) => {
                        let class = kit.class(&self.run_css(&run, false, place, look));
                        // “适应行宽”：太长的压进一个字高里。
                        let n = k.text.chars().map(|c| if c.is_ascii() { 0.5 } else { 1.0 });
                        let n: f64 = n.sum();
                        let small = if l.flag("vertCompress") == Some(true) && n > 1.0 {
                            format!(r#" style="font-size:{}em""#, r2(1.0 / n))
                        } else {
                            String::new()
                        };
                        let _ = write!(
                            s,
                            r#"<span class="t {class}"><span class="vt"{small}>{}</span></span>"#,
                            escape(&k.text)
                        );
                    }
                    _ => self.put(&k.text, &run, place, look, kit, &mut s),
                },
                "tab" => self.put("\t", &run, place, look, kit, &mut s),
                "ptab" => {
                    self.put("\t", &run, place, look, kit, &mut s);
                    let to = ["relativeTo", "alignment", "leader"].map(|n| {
                        let v = k.at(n).unwrap_or("");
                        v.chars()
                            .filter(char::is_ascii_alphabetic)
                            .collect::<String>()
                    });
                    s = s.replacen(
                        r#"class="tab""#,
                        &format!(r#"class="tab" data-pt="{}""#, to.join(",")),
                        1,
                    );
                }
                "noBreakHyphen" => self.put("\u{2011}", &run, place, look, kit, &mut s),
                "softHyphen" => self.put("\u{ad}", &run, place, look, kit, &mut s),
                "cr" => self.put("\n", &run, place, look, kit, &mut s),
                "br" => match k.at("type") {
                    Some(t @ ("page" | "column")) if place.body && !place.in_table => {
                        parts.push(format!("\u{1}{t}\u{1}"));
                    }
                    Some("page" | "column") => {}
                    _ => {
                        let class = kit.class(&self.run_css(&run, false, place, look));
                        let _ = write!(s, r#"<span class="t {class}">&#8203;<br></span>"#);
                    }
                },
                "sym" => {
                    let c = k
                        .at("char")
                        .and_then(|c| u32::from_str_radix(c, 16).ok())
                        .and_then(char::from_u32);
                    if let Some(c) = c {
                        let mut css = self.run_css(&run, false, place, look);
                        let font = k.at("font").unwrap_or("Symbol");
                        let _ = write!(css, "font-family:{};", draw::family(&[font]));
                        let _ = write!(
                            s,
                            r#"<span class="t {}">{}</span>"#,
                            kit.class(&css),
                            escape(&draw::dingbats(font, &c.to_string()))
                        );
                    }
                }
                "pgNum" => {
                    let class = kit.class(&self.run_css(&run, false, place, look));
                    let _ = write!(
                        s,
                        r#"<span class="t {class}"><span class="pg" data-f="PAGE">0</span></span>"#
                    );
                }
                "footnoteReference" | "endnoteReference" => {
                    let which = usize::from(k.is("endnoteReference"));
                    let custom = k.flag("customMarkFollows") == Some(true);
                    if let Some(id) = k.at("id").filter(|i| self.notes[which].contains_key(*i)) {
                        self.used[which].push(id.to_owned());
                        let n = self.used[which].len();
                        // 自己带记号的不占编号。
                        let text = if custom {
                            String::new()
                        } else {
                            let at = self.note_from[which].0 + self.note_at[which];
                            self.note_at[which] += 1;
                            numbers::count(at, &self.note_kind[which])
                        };
                        self.labels[which].push(text.clone());
                        let class = kit.class(&self.run_css(&run, false, place, look));
                        let kind = if which == 0 { "fn" } else { "en" };
                        let _ = write!(
                            s,
                            r#"<span class="t {class}"><span class="{kind}" data-n="{n}">{}</span></span>"#,
                            escape(&text)
                        );
                    }
                }
                "footnoteRef" | "endnoteRef" => {
                    if let Some((which, n)) = self.inside {
                        let text = self.labels[which].get(n - 1).cloned().unwrap_or_default();
                        let class = kit.class(&self.run_css(&run, false, place, look));
                        let _ = write!(
                            s,
                            r#"<span class="t {class}"><span class="fr">{}</span></span>"#,
                            escape(&text)
                        );
                    }
                }
                "ringed" => {
                    // Hangul 套着圈的字。
                    let kind = k.num("kind").unwrap_or(1.0) as u32;
                    let color = run
                        .kid("color")
                        .and_then(|c| color_of(c, "val", look))
                        .unwrap_or(Color::BLACK);
                    let (css, inner) = ring(kind, &k.text, &color.css());
                    let _ = write!(
                        s,
                        r#"<span class="t {}"><span class="rg" style="{css}">{inner}{}</span></span>"#,
                        kit.class(&self.run_css(&run, true, place, look)),
                        escape(&k.text)
                    );
                }
                "ruby" => {
                    let words = |w: &mut Word, n: &str, kit: &mut Kit| {
                        let mut v = vec![String::new()];
                        if let Some(e) = k.kid(n) {
                            w.runs(e, base, place, look, kit, &mut v);
                        }
                        v.concat()
                    };
                    let (b, t) = (words(self, "rubyBase", kit), words(self, "rt", kit));
                    let align = match k.down("rubyPr/rubyAlign").and_then(|a| a.at("val")) {
                        Some("left") => "start",
                        Some("distributeLetter") => "space-between",
                        Some("distributeSpace") => "space-around",
                        _ => "center",
                    };
                    let _ = write!(
                        s,
                        r#"<ruby style="ruby-align:{align}">{b}<rt>{t}</rt></ruby>"#
                    );
                }
                "drawing" => {
                    for d in &k.kids {
                        s.push_str(&self.drawing(d, look, kit));
                    }
                }
                "pict" | "object" => s = self.picture(k, look, kit),
                _ => {}
            }
            // 公式之类的图常常要往下放一点，和文字对齐。
            if let Some(up) = run
                .num("position")
                .filter(|v| *v != 0.0 && matches!(&*k.name, "drawing" | "pict" | "object"))
            {
                s = s.replacen(
                    r#"class="il" style=""#,
                    &format!(r#"class="il" style="vertical-align:{}pt;"#, r2(up / 2.0)),
                    1,
                );
            }
            if let Some(to) = self.link() {
                s = link::tie(&s, to);
            }
            if let Some(id) = called.as_ref().filter(|_| k.is("t")) {
                s = format!("<span data-y='[{id}]'>{s}</span>");
            }
            match &*k.name {
                "t" | "delText" => self.review.hear(&k.text),
                "tab" | "br" | "cr" => self.review.hear(" "),
                "drawing" | "pict" | "object" if !s.is_empty() => self.review.hear(t!("［图］")),
                _ => {}
            }
            let s = self.review.tie(s);
            push(parts, &s);
        }
        if change.is_some() {
            self.review.finish();
        }
    }

    fn drawing(&mut self, d: &El, look: &Look<'_>, kit: &mut Kit) -> String {
        if d.kid("docPr").and_then(|p| p.flag("hidden")) == Some(true) {
            return String::new();
        }
        let size = |n: &str| d.kid("extent").and_then(|e| e.num(n)).unwrap_or(0.0) / EMU;
        let (mut w, mut h) = (size("cx"), size("cy"));
        // “宽度是页面的 43%”这种，按现在的纸算。
        let [pw, ph, ml, mr, mt, mb] = self.paper;
        let part = |n: &str, k: &str| {
            let e = d.kid(n)?;
            let v = number(e.kid(k)?.text.trim()).filter(|v| *v > 0.0)? / 100_000.0;
            Some((e.at("relativeFrom").unwrap_or("margin").to_owned(), v))
        };
        if let Some((from, k)) = part("sizeRelH", "pctWidth") {
            w = k * match from.as_str() {
                "page" => pw,
                "leftMargin" | "insideMargin" => ml,
                "rightMargin" | "outsideMargin" => mr,
                _ => pw - ml - mr,
            };
            self.size = Some((w, h));
        }
        if let Some((from, k)) = part("sizeRelV", "pctHeight") {
            h = k * match from.as_str() {
                "page" => ph,
                "topMargin" | "insideMargin" => mt,
                "bottomMargin" | "outsideMargin" => mb,
                _ => ph - mt - mb,
            };
            self.size = Some((w, h));
        }
        let Some(data) = d.down("graphic/graphicData") else {
            return String::new();
        };
        let own = data
            .kids
            .iter()
            .any(|k| matches!(&*k.name, "chart" | "relIds"));
        let to = d
            .kid("docPr")
            .and_then(|p| link::click(p.kid("hlinkClick")?, look.rels))
            .or_else(|| self.link().map(str::to_owned));
        let mut inner = if own {
            shapes::graphic(data, w, h, look, kit, self)
        } else if let Some(c) = data.kid("wpc") {
            shapes::tree(c, None, look, kit, self)
        } else {
            shapes::tree(data, None, look, kit, self)
        };
        if inner.is_empty() && !data.kids.is_empty() && !own {
            inner = shapes::graphic(data, w, h, look, kit, self);
        }
        if !inner.contains(r#"role="img""#) {
            inner = shapes::tell(inner, d.kid("docPr").and_then(|p| shapes::said(p)));
        }
        if let Some(to) = to {
            inner.push_str(&link::cover(&to));
        }
        self.size = None;
        let style = format!("width:{}pt;height:{}pt", r2(w), r2(h));
        if d.is("inline") {
            // 影子、倒影要占的地方，Word 也算进这一行里。
            let extra = d
                .kid("effectExtent")
                .map(|e| ["t", "r", "b", "l"].map(|n| r2(e.num(n).unwrap_or(0.0).max(0.0) / EMU)));
            let extra = extra
                .filter(|e| e.iter().any(|v| *v > 0.0))
                .map(|[t, r, b, l]| format!(";margin:{t}pt {r}pt {b}pt {l}pt"))
                .unwrap_or_default();
            return format!(r#"<span class="il" style="{style}{extra}">{inner}</span>"#);
        }
        let place = |n: &str| {
            let e = d.kid(n);
            let from = e.and_then(|e| e.at("relativeFrom")).unwrap_or("column");
            let at = match e.and_then(|e| e.kid("align")) {
                Some(a) => json(a.text.trim()),
                None if e.is_some_and(|e| e.kids.iter().any(|k| k.name.starts_with("pctPos"))) => {
                    let v = e
                        .and_then(|e| e.kids.iter().find(|k| k.name.starts_with("pctPos")))
                        .and_then(|k| number(k.text.trim()));
                    json(&format!("%{}", v.unwrap_or(0.0) / 100_000.0))
                }
                None => r2(e
                    .and_then(|e| e.kid("posOffset"))
                    .and_then(|o| number(o.text.trim()))
                    .unwrap_or(0.0)
                    / EMU)
                .to_string(),
            };
            (json(from), at)
        };
        let ((hr, x), (vr, y)) = (place("positionH"), place("positionV"));
        let wrap = d
            .kids
            .iter()
            .find_map(|k| k.name.strip_prefix("wrap").map(|w| (w.to_owned(), k)));
        let (kind, side) = match &wrap {
            Some((w, _)) if w == "TopAndBottom" => ("topAndBottom", "both"),
            Some((w, e)) if w != "None" => ("square", e.at("wrapText").unwrap_or("bothSides")),
            _ => ("none", "both"),
        };
        let gap = ["distT", "distR", "distB", "distL"].map(|n| d.num(n).unwrap_or(0.0) / EMU);
        // 整页的底垫在所有东西下面。
        let level = if d.flag("paper") == Some(true) {
            -2
        } else {
            self.level(d.num("relativeHeight"))
        };
        let mut s = self.anchor(
            &[&hr, &x, &vr, &y],
            kind,
            (d.flag("behindDoc") == Some(true), level),
            gap,
            side,
            &style,
            &inner,
        );
        // 开放文档能写明放在第几页。
        if let Some(n) = d.num("onPage") {
            s = s.replacen("<span ", &format!("<span data-on=\"{n}\" "), 1);
        }
        s
    }

    /// 老的 VML 图形：图片、文本框、艺术字（水印）。
    fn picture(&mut self, e: &El, look: &Look<'_>, kit: &mut Kit) -> String {
        let mut out = String::new();
        // 嵌入的对象画出来的是它的预览图；没有图的，占着原来的大小写一句。
        let blank = e.is("object")
            && e.find("imagedata").is_none()
            && e.kid("drawing").is_none()
            && (e.find("OLEObject").is_some() || e.find("objectEmbed").is_some());
        for k in &e.kids {
            if vml::is_shape(&k.name) && !blank {
                out.push_str(&self.vml(k, None, look, kit));
            } else if k.is("drawing") {
                out.push_str(&self.drawing(k, look, kit));
            }
        }
        if blank {
            let side = |n: &str, d: f64| e.num(n).map_or(d, |v| v / 20.0).clamp(12.0, 1000.0);
            let (w, h) = (side("dxaOrig", 160.0), side("dyaOrig", 40.0));
            let _ = write!(
                out,
                r#"<span class="il" style="width:{}pt;height:{}pt">{}</span>"#,
                r2(w),
                r2(h),
                shapes::note(t!("嵌入对象，不支持显示"), w, h)
            );
        }
        out
    }

    /// 变了形的、立体的旧式艺术字；拉直撑满的那种返回 `None`。
    fn bent(
        &self,
        e: &El,
        text: &str,
        size: (f64, f64),
        fill: &draw::Fill,
        depth: &Depth,
        kit: &mut Kit,
    ) -> Option<String> {
        let kind = vml::kind(e)?;
        let adjust: Vec<Option<f64>> = e.at("adj").unwrap_or("").split(',').map(number).collect();
        let (name, adjust) = bend::old(kind, &adjust)?;
        let solid = depth.solid();
        if name == "textPlain" && !solid && matches!(fill, draw::Fill::Solid(_) | draw::Fill::None)
        {
            return None;
        }
        let adjust = adjust.into_iter().map(|(k, v)| (k, v as f64)).collect();
        let lines = bend::preset(name, &adjust, size.0, size.1)?;
        let style = e.kid("textpath").and_then(|t| t.at("style")).unwrap_or("");
        let style = style.replace("&quot;", "\"");
        let get = |n: &str| {
            let mut all = style.split(';').filter_map(|p| p.split_once(':'));
            all.find(|p| p.0.trim() == n).map(|p| p.1.trim())
        };
        let family = get("font-family").map_or("", |f| f.trim_matches('"'));
        // 写了边线的才描边。
        let edge = e
            .at("strokecolor")
            .filter(|_| e.at("stroked").is_none_or(truth))
            .and_then(|c| {
                let c = c.split([' ', '[']).next()?;
                Color::hex(c).or_else(|| draw::named(c))
            })
            .map(|c| {
                let w = e.at("strokeweight").and_then(length).unwrap_or(0.75);
                draw::Line::plain(c, w)
            });
        let row = |t: &str| bend::Row {
            spans: vec![bend::Span {
                text: t.to_owned(),
                families: vec![family.to_owned(), crate::home::home().serif.to_owned()],
                bold: get("font-weight") == Some("bold"),
                italic: get("font-style") == Some("italic"),
                size: 36.0,
                spacing: 0.0,
                fill: fill.clone(),
                line: edge.clone(),
                shadow: None,
                under: false,
                strike: false,
            }],
            side: 0.5,
            ..bend::Row::default()
        };
        let rows: Vec<bend::Row> = text.split(['\n', '\r']).map(row).collect();
        let solid = solid.then(|| bend::Solid {
            depth,
            place: draw::Place {
                w: size.0,
                h: size.1,
                ..draw::Place::default()
            },
            at: (0.0, 0.0),
        });
        let guides = bend::Guides { lines, full: true };
        bend::draw(&rows, &guides, size, None, solid.as_ref(), kit)
    }

    fn vml(
        &mut self,
        e: &El,
        within: Option<(f64, f64, f64, f64)>,
        look: &Look<'_>,
        kit: &mut Kit,
    ) -> String {
        let style: HashMap<String, String> = e
            .at("style")
            .unwrap_or("")
            .split(';')
            .filter_map(|p| p.split_once(':'))
            .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_owned()))
            .collect();
        let get = |n: &str| style.get(n).map(String::as_str);
        if get("visibility") == Some("hidden") {
            return String::new();
        }
        let len = |n: &str| get(n).and_then(length);
        // 组合里的坐标是没有单位的数。
        let raw = |n: &str| get(n).and_then(number).unwrap_or(0.0);
        let (mut x, mut y, mut w, mut h) = (
            len("margin-left").or(len("left")).unwrap_or(0.0),
            len("margin-top").or(len("top")).unwrap_or(0.0),
            len("width").unwrap_or(0.0),
            len("height").unwrap_or(0.0),
        );
        if let Some((kx, ky, ox, oy)) = within {
            (x, y, w, h) = (
                (raw("left") - ox) * kx,
                (raw("top") - oy) * ky,
                raw("width") * kx,
                raw("height") * ky,
            );
        }
        let pair = |s: Option<&str>| -> Option<(f64, f64)> {
            let (a, b) = s?.split_once(',')?;
            Some((
                number(a.trim()).or(length(a))?,
                number(b.trim()).or(length(b))?,
            ))
        };
        // 用点写的（直线、曲线、折线），框就是这些点占的地方。
        let points = vml::points(e, &|v, down| match within {
            Some((kx, ky, ox, oy)) => {
                let v = number(v).or_else(|| length(v)).unwrap_or(0.0);
                if down { (v - oy) * ky } else { (v - ox) * kx }
            }
            None => length(v).unwrap_or(0.0),
        });
        let points = points.map(|mut list| {
            let side = |f: fn(f64, f64) -> f64, from: f64| {
                list.iter()
                    .fold((from, from), |a, p| (f(a.0, p.0), f(a.1, p.1)))
            };
            let (a, b) = (side(f64::min, f64::MAX), side(f64::max, f64::MIN));
            (x, y, w, h) = (a.0, a.1, b.0 - a.0, b.1 - a.1);
            for p in &mut list {
                *p = (p.0 - a.0, p.1 - a.1);
            }
            list
        });
        let kind = vml::kind(e).unwrap_or(0);
        let image = e
            .kid("imagedata")
            .and_then(|i| i.at("r:id").or(i.at("relid")))
            .and_then(|id| look.rels.target(id))
            .map(str::to_owned);
        let named = e.kid("imagedata").and_then(|i| {
            ["r:id", "relid", "r:href"]
                .iter()
                .find_map(|k| i.at(k).filter(|v| !v.is_empty()))
        });
        let art = e
            .kid("textpath")
            .and_then(|t| t.at("string"))
            .filter(|s| !s.is_empty());
        let turn = get("rotation")
            .and_then(|r| number(r.trim_end_matches("fd")))
            .map_or(0.0, |r| if r.abs() > 720.0 { r / 65536.0 } else { r });
        let mut inner = String::new();
        // 文字离框多远，看形状。
        let mut room = [0.0; 4];
        if e.is("group") {
            let (cw, ch) = pair(e.at("coordsize")).unwrap_or((1000.0, 1000.0));
            let (ox, oy) = pair(e.at("coordorigin")).unwrap_or((0.0, 0.0));
            for k in &e.kids {
                if vml::is_shape(&k.name) {
                    inner.push_str(&self.vml(
                        k,
                        Some((w / cw.max(1.0), h / ch.max(1.0), ox, oy)),
                        look,
                        kit,
                    ));
                }
            }
        } else {
            let base = e
                .at("type")
                .and_then(|t| self.kinds.get(t.trim_start_matches('#')))
                .cloned();
            let props = vml::properties(e, base.as_ref(), (w, h), points.as_deref());
            let mut props = (*props.unwrap_or_default()).clone();
            let flip = get("flip").unwrap_or("");
            let flip = (flip.contains('x'), flip.contains('y'));
            props.kids.extend(super::xml::parse(&format!(
                "<xfrm rot=\"{:.0}\" flipH=\"{}\" flipV=\"{}\"/>",
                turn * 60000.0,
                flip.0,
                flip.1
            )));
            let props = El::from(props);
            let fill = look.shape_fill(&props, None, kit);
            let data = e.kid("imagedata");
            if let Some(p) = image.as_ref().and_then(|p| kit.tinted(p, data)) {
                let crop = e
                    .kid("imagedata")
                    .map(|i| {
                        ["cropleft", "croptop", "cropright", "cropbottom"].map(|n| {
                            i.at(n)
                                .and_then(|v| match v.strip_suffix('f') {
                                    Some(f) => number(f).map(|f| f / 65536.0),
                                    None => number(v),
                                })
                                .unwrap_or(0.0)
                        })
                    })
                    .unwrap_or_default();
                let alt = e.at("alt").map(str::trim).filter(|s| !s.is_empty());
                let alt = alt.map_or(String::new(), |s| format!(r#" alt="{}""#, escape(s)));
                let (iw, ih) = (
                    w / (1.0 - crop[0] - crop[2]).max(0.01),
                    h / (1.0 - crop[1] - crop[3]).max(0.01),
                );
                let _ = write!(
                    inner,
                    r#"<span class="s" style="left:0;top:0;width:{}pt;height:{}pt;overflow:hidden"><img data-p="{p}"{alt} style="position:absolute;left:{}pt;top:{}pt;width:{}pt;height:{}pt"></span>"#,
                    r2(w),
                    r2(h),
                    r2(-iw * crop[0]),
                    r2(-ih * crop[1]),
                    r2(iw),
                    r2(ih)
                );
            } else if let Some(id) = named {
                if image.is_none() {
                    kit.is_outside(look.rels, id);
                }
                inner.push_str(&shapes::no_picture(w, h));
            } else if let Some(bent) = art.and_then(|t| {
                let mut depth = Depth::read(look, &props, &props, None);
                depth.glyphs = true;
                self.bent(e, t, (w, h), &fill, &depth, kit)
            }) {
                inner.push_str(&bent);
            } else if let Some(t) = art {
                // 艺术字撑满整个框，水印就是这么做的。
                let family = e
                    .kid("textpath")
                    .and_then(|t| t.at("style"))
                    .and_then(|s| s.split("font-family:").nth(1))
                    .map(|f| {
                        f.split(';')
                            .next()
                            .unwrap_or("")
                            .trim_matches(['"', '&', ' '])
                            .replace("quot", "")
                    })
                    .unwrap_or_default();
                let c = match fill {
                    draw::Fill::Solid(c) => c,
                    _ => Color::BLACK,
                };
                let _ = write!(
                    inner,
                    r#"<svg class="g" width="{0}pt" height="{1}pt" viewBox="0 0 {0} {1}"><text class="art" data-w="{0}" data-h="{1}" x="0" y="0" font-size="100" fill="{2}" font-family="{3}">{4}</text></svg>"#,
                    r2(w),
                    r2(h),
                    c.css(),
                    draw::family(&[&family, crate::home::home().serif]),
                    escape(t)
                );
            } else {
                let outline = draw::outline(&props, w, h);
                room = outline.text;
                let q = draw::Place {
                    w,
                    h,
                    flip_h: flip.0,
                    flip_v: flip.1,
                    ..draw::Place::default()
                };
                let line = look.shape_line(&props, None, kit);
                let shadow = look.shadow(&props, None);
                // 没有图片可画的图片框，不要露出一个白方块。
                if kind != 75 || named.is_some() {
                    let depth = Depth::read(look, &props, &props, None);
                    let front =
                        draw::paint(&outline, &q, &fill, line.as_ref(), shadow.as_ref(), kit);
                    inner.push_str(&depth.sides(&outline, &q, &fill, line.as_ref()));
                    // 立体的形状转过去，里面的字不跟着转。
                    match depth.pose(&q) {
                        Some(p) => {
                            let _ = write!(inner, r#"<span class="s" style="{p}">{front}</span>"#);
                        }
                        None => inner.push_str(&front),
                    }
                }
            }
            if let Some(c) = e.down("textbox/txbxContent") {
                let p = Place {
                    width: (w - 14.4).max(20.0),
                    ..Place::default()
                };
                let text = self.inner(c, &p, look, kit);
                let pad: Vec<f64> = e
                    .kid("textbox")
                    .and_then(|t| t.at("inset"))
                    .map(|i| i.split(',').map(|v| length(v).unwrap_or(-1.0)).collect())
                    .unwrap_or_default();
                let pad = |i: usize, d: f64| pad.get(i).copied().filter(|v| *v >= 0.0).unwrap_or(d);
                let (l, t) = (room[0] + pad(0, 7.2), room[1] + pad(1, 3.6));
                let (r, b) = (room[2] + pad(2, 7.2), room[3] + pad(3, 3.6));
                let v = match get("v-text-anchor") {
                    Some("middle") => "justify-content:center;",
                    Some("bottom") => "justify-content:flex-end;",
                    _ => "",
                };
                let vertical = e
                    .kid("textbox")
                    .and_then(|t| t.at("style"))
                    .is_some_and(|s| s.contains("vertical"));
                let v = if vertical {
                    format!("{v}writing-mode:vertical-rl;")
                } else {
                    v.to_owned()
                };
                let _ = write!(
                    inner,
                    r#"<div class="tx" style="left:{}pt;top:{}pt;width:{}pt;height:{}pt;{v}"><div class="in">{text}</div></div>"#,
                    r2(l),
                    r2(t),
                    r2((w - l - r).max(1.0)),
                    r2((h - t - b).max(1.0))
                );
            }
        }
        if inner.is_empty() {
            return inner;
        }
        let turn = if turn == 0.0 {
            String::new()
        } else {
            format!(";transform:rotate({}deg)", r2(turn))
        };
        if within.is_some() {
            return format!(
                r#"<span class="s" style="left:{}pt;top:{}pt;width:{}pt;height:{}pt{turn}">{inner}</span>"#,
                r2(x),
                r2(y),
                r2(w),
                r2(h)
            );
        }
        let size = format!("width:{}pt;height:{}pt{turn}", r2(w), r2(h));
        if get("position") != Some("absolute") {
            return format!(r#"<span class="il" style="{size}">{inner}</span>"#);
        }
        let from = |n: &str, d: &str| {
            json(
                &get(n)
                    .unwrap_or(d)
                    .replace("text", d)
                    .replace("-area", "Margin")
                    .replace("char", "column")
                    .replace("line", "paragraph"),
            )
        };
        let at = |n: &str, v: f64| match get(n) {
            Some(a) if a != "absolute" => json(a),
            _ => r2(v).to_string(),
        };
        let wrap = match e.kid("wrap").and_then(|w| w.at("type")) {
            Some("topAndBottom") => "topAndBottom",
            Some("square" | "tight" | "through") => "square",
            _ => "none",
        };
        let gap = [("top", 0.0), ("right", 9.0), ("bottom", 0.0), ("left", 9.0)];
        let gap = gap.map(|(n, d)| len(&format!("mso-wrap-distance-{n}")).unwrap_or(d));
        let z = get("z-index").and_then(number);
        let behind = z.is_some_and(|z| z < 0.0);
        // 衬在字下面的写成负数，差一个固定的数就是 `relativeHeight`。
        let level = self.level(z.map(|z| if behind { z + 503_316_480.0 } else { z }));
        self.anchor(
            &[
                &from("mso-position-horizontal-relative", "column"),
                &at("mso-position-horizontal", x),
                &from("mso-position-vertical-relative", "paragraph"),
                &at("mso-position-vertical", y),
            ],
            wrap,
            (behind, level),
            gap,
            "both",
            &size,
            &inner,
        )
    }

    fn table(&mut self, t: &El, place: &Place, look: &Look<'_>, kit: &mut Kit) -> String {
        let empty = El::default();
        let props = t.kid("tblPr").unwrap_or(&empty);
        let id = props
            .val("tblStyle")
            .filter(|s| self.styles.contains_key(*s))
            .unwrap_or(&self.default_t)
            .to_owned();
        let styles: Vec<El> = self.chain(&id).into_iter().cloned().collect();
        let from_style = |f: &dyn Fn(&El) -> Option<El>| styles.iter().find_map(f);
        let get = |n: &str| {
            props
                .kid(n)
                .cloned()
                .or_else(|| from_style(&|s| s.down("tblPr")?.kid(n).cloned()))
        };

        // 行：每格从第几列起、占几列。
        struct Cell {
            col: usize,
            span: usize,
            merge: Option<bool>,
            e: El,
        }
        let mut rows: Vec<(El, Vec<Cell>)> = Vec::new();
        fn collect(e: &El, out: &mut Vec<El>, name: &str) {
            for k in &e.kids {
                if k.is(name) {
                    out.push(k.clone());
                } else if k.is("sdt") {
                    if let Some(c) = k.kid("sdtContent") {
                        collect(c, out, name);
                    }
                } else if matches!(&*k.name, "customXml" | "ins") {
                    collect(k, out, name);
                }
            }
        }
        let mut trs = Vec::new();
        collect(t, &mut trs, "tr");
        for tr in trs {
            let p = tr.kid("trPr");
            if p.is_some_and(|p| p.on("hidden") == Some(true)) {
                continue;
            }
            if let Some(d) = p.and_then(|p| p.kid("del"))
                && !self.review.markup
            {
                self.review.gone(Mark::Removed, d, &tr);
                continue;
            }
            let mut col = p.and_then(|p| p.val_num("gridBefore")).unwrap_or(0.0) as usize;
            let mut tcs = Vec::new();
            collect(&tr, &mut tcs, "tc");
            let mut cells = Vec::new();
            for tc in tcs {
                let q = tc.kid("tcPr");
                let span = q
                    .and_then(|q| q.val_num("gridSpan"))
                    .unwrap_or(1.0)
                    .clamp(1.0, 200.0) as usize;
                let merge = q
                    .and_then(|q| q.kid("vMerge"))
                    .map(|m| m.at("val") == Some("restart"));
                cells.push(Cell {
                    col,
                    span,
                    merge,
                    e: tc,
                });
                col += span;
            }
            rows.push((tr, cells));
        }
        if rows.is_empty() {
            return String::new();
        }
        let columns = rows
            .iter()
            .flat_map(|r| r.1.last().map(|c| c.col + c.span))
            .max()
            .unwrap_or(1);
        let mut widths: Vec<f64> = t
            .kid("tblGrid")
            .iter()
            .flat_map(|g| g.all("gridCol"))
            .map(|c| twips(c.num("w")))
            .collect();
        let total = match get("tblW").as_ref().map(|w| {
            (
                w.at("type").unwrap_or("dxa").to_owned(),
                w.at("w").unwrap_or("0").to_owned(),
            )
        }) {
            Some((k, v)) if k == "pct" || v.ends_with('%') => {
                let v = v
                    .strip_suffix('%')
                    .and_then(number)
                    .map(|p| p / 100.0)
                    .or_else(|| number(&v).map(|p| p / 5000.0));
                v.map(|p| p * place.width).filter(|w| *w > 0.0)
            }
            Some((k, v)) if k == "dxa" => number(&v).map(|v| v / 20.0).filter(|w| *w > 0.0),
            _ => None,
        };
        if widths.len() < columns || widths.iter().sum::<f64>() < 1.0 {
            // 没写列宽：从格子的宽度里找，再不行就平分。
            widths.resize(columns, 0.0);
            for (_, cells) in &rows {
                for c in cells.iter().filter(|c| c.span == 1) {
                    if let Some(w) =
                        c.e.down("tcPr/tcW")
                            .filter(|w| w.at("type") != Some("pct"))
                            .and_then(|w| w.num("w"))
                            .filter(|w| *w > 0.0)
                    {
                        widths[c.col] = widths[c.col].max(w / 20.0);
                    }
                }
            }
            let known: f64 = widths.iter().sum();
            let missing = widths.iter().filter(|w| **w < 1.0).count();
            let share = ((total.unwrap_or(place.width) - known) / missing.max(1) as f64).max(12.0);
            widths
                .iter_mut()
                .filter(|w| **w < 1.0)
                .for_each(|w| *w = share);
        }
        widths.truncate(columns);
        // 每列都存成一样宽，格子上写的却不一样：程序生成的文件常这样，以格子写的为准。
        let even = widths.len() > 1 && widths.iter().all(|w| (w - widths[0]).abs() < 1.0);
        if even && !self.open {
            let mut own = vec![0.0_f64; columns];
            for c in rows.iter().flat_map(|r| &r.1).filter(|c| c.span == 1) {
                let w = c.e.down("tcPr/tcW").filter(|w| w.at("type") != Some("pct"));
                let w = w.and_then(|w| w.num("w")).unwrap_or(0.0) / 20.0;
                own[c.col] = own[c.col].max(w);
            }
            if own.iter().all(|w| *w > 1.0) {
                widths = own;
            }
        }
        let sum: f64 = widths.iter().sum();
        // 百分比宽度跟着页面走，存下来的列宽只当比例。
        if let Some(w) = total.filter(|w| {
            get("tblW").and_then(|t| t.at("type").map(|t| t == "pct")) == Some(true)
                && (w - sum).abs() > 1.0
        }) {
            widths.iter_mut().for_each(|c| *c *= w / sum);
        }
        let sum: f64 = widths.iter().sum();

        let margin = |e: Option<&El>, n: &str, m: &str| {
            e.and_then(|e| e.kid(n).or_else(|| e.kid(m)))
                .filter(|e| e.at("type") != Some("nil"))
                .and_then(|e| e.num("w"))
                .map(|w| w / 20.0)
        };
        let all = get("tblCellMar");
        let pad = [
            margin(all.as_ref(), "top", "top").unwrap_or(0.0),
            margin(all.as_ref(), "right", "end").unwrap_or(0.0),
            margin(all.as_ref(), "bottom", "bottom").unwrap_or(0.0),
            margin(all.as_ref(), "left", "start").unwrap_or(0.0),
        ];
        let tables: Vec<El> = props.kid("tblBorders").cloned().into_iter().collect();
        let base: Vec<El> = styles
            .iter()
            .filter_map(|s| s.down("tblPr/tblBorders"))
            .cloned()
            .collect();
        let bands = |n: &str| {
            from_style(&|s| s.down("tblPr")?.kid(n).cloned())
                .and_then(|b| b.num("val"))
                .unwrap_or(1.0)
                .max(1.0) as usize
        };
        let (band_r, band_c) = (bands("tblStyleRowBandSize"), bands("tblStyleColBandSize"));
        let on = {
            let l = props.kid("tblLook");
            let bits = l
                .and_then(|l| l.at("val"))
                .and_then(|v| u32::from_str_radix(v, 16).ok())
                .unwrap_or(0x04A0);
            move |n: &str, bit: u32| {
                props
                    .kid("tblLook")
                    .and_then(|l| l.flag(n))
                    .unwrap_or(bits & bit != 0)
            }
        };
        let flags = [
            on("firstRow", 0x20),
            on("lastRow", 0x40),
            on("firstColumn", 0x80),
            on("lastColumn", 0x100),
            !on("noHBand", 0x200),
            !on("noVBand", 0x400),
        ];
        let height = rows.len();
        // 这一格适用的条件样式，越靠前越优先。
        let regions = |r: usize, c: usize, span: usize| -> Vec<El> {
            let (first, last) = (
                flags[0] && r == 0,
                flags[1] && r + 1 == height && height > 1,
            );
            let (left, right) = (
                flags[2] && c == 0,
                flags[3] && c + span >= columns && columns > 1,
            );
            let mut names = Vec::new();
            for (hit, n) in [
                (first && left, "nwCell"),
                (first && right, "neCell"),
                (last && left, "swCell"),
                (last && right, "seCell"),
                (first, "firstRow"),
                (last, "lastRow"),
                (left, "firstCol"),
                (right, "lastCol"),
            ] {
                if hit {
                    names.push(n);
                }
            }
            if flags[4] && !first && !last {
                let i = (r - usize::from(flags[0])) / band_r;
                names.push(if i.is_multiple_of(2) {
                    "band1Horz"
                } else {
                    "band2Horz"
                });
            }
            if flags[5] && !left && !right {
                let i = (c - usize::from(flags[2]).min(c)) / band_c;
                names.push(if i.is_multiple_of(2) {
                    "band1Vert"
                } else {
                    "band2Vert"
                });
            }
            names
                .into_iter()
                .flat_map(|n| {
                    styles
                        .iter()
                        .filter_map(move |s| s.all("tblStylePr").find(|p| p.at("type") == Some(n)))
                })
                .cloned()
                .collect()
        };

        let mut html = String::from("<colgroup>");
        // 开放文档里按比例的表格，跟着所在的那一栏走；每栏可以不一样宽。
        let loose = self.open
            && !place.in_table
            && get("tblW").is_some_and(|t| t.at("type") == Some("pct"));
        for w in &widths {
            let _ = if loose {
                write!(
                    html,
                    r#"<col style="inline-size:{}%">"#,
                    r2(*w / sum * 100.0)
                )
            } else {
                write!(html, r#"<col style="inline-size:{}pt">"#, r2(*w))
            };
        }
        html.push_str("</colgroup>");
        let spacing = get("tblCellSpacing")
            .and_then(|s| s.num("w"))
            .filter(|w| *w > 0.0)
            .map(|w| w / 10.0);
        for (r, (tr, cells)) in rows.iter().enumerate() {
            let p = tr.kid("trPr");
            let tall = p.and_then(|p| p.kid("trHeight"));
            let h = tall.and_then(|h| h.num("val")).map(|v| v / 20.0);
            let exact = h.filter(|_| tall.and_then(|t| t.at("hRule")) == Some("exact"));
            let mut class = String::new();
            if p.is_some_and(|p| p.on("tblHeader") == Some(true)) {
                class.push_str("th ");
            }
            if p.is_some_and(|p| p.on("cantSplit") == Some(true)) || exact.is_some() {
                class.push_str("cs");
            }
            let _ = write!(html, r#"<tr class="{class}""#);
            if let Some(h) = h {
                let _ = write!(html, r#" style="block-size:{}pt""#, r2(h));
            }
            html.push('>');
            // 这一行自己的边框和边距；前后几行写的一样，就当作一张小表。
            let except = |i: usize| rows.get(i).and_then(|r| r.0.kid("tblPrEx"));
            let own_edges = except(r).and_then(|e| e.kid("tblBorders"));
            let apart = |i: Option<usize>| {
                let other = i.and_then(except).and_then(|e| e.kid("tblBorders"));
                // 比内容：同样的几行各有各的一份。
                format!("{other:?}") != format!("{own_edges:?}")
            };
            let own_pad = except(r).and_then(|e| e.kid("tblCellMar"));
            // Word 里一行的上边距是一样的，取最大的那个。
            let head = cells
                .iter()
                .map(|c| {
                    let own = c.e.down("tcPr/tcMar");
                    margin(own, "top", "top")
                        .or(margin(own_pad, "top", "top"))
                        .unwrap_or(pad[0])
                })
                .fold(0.0, f64::max);
            let mut at = 0;
            for c in cells {
                if c.col > at {
                    let _ = write!(html, r#"<td data-c="{at}" colspan="{}"></td>"#, c.col - at);
                }
                at = c.col + c.span;
                if c.merge == Some(false)
                    && r > 0
                    && rows[..r]
                        .iter()
                        .any(|r| r.1.iter().any(|d| d.col == c.col && d.merge == Some(true)))
                {
                    continue;
                }
                let down = if c.merge == Some(true) {
                    1 + rows[r + 1..]
                        .iter()
                        .take_while(|n| {
                            n.1.iter().any(|d| d.col == c.col && d.merge == Some(false))
                        })
                        .count()
                } else {
                    1
                };
                let own = c.e.kid("tcPr");
                let parts = regions(r, c.col, c.span);
                let (top, bottom, left, right) = (
                    r == 0,
                    r + down >= height,
                    c.col == 0,
                    c.col + c.span >= columns,
                );
                let side = |name: &str, alt: &str, outer: bool, inside: &str| -> Option<String> {
                    let own = own.and_then(|o| o.kid("tcBorders"));
                    if let Some(b) = own.and_then(|b| b.kid(name).or_else(|| b.kid(alt))) {
                        return edge(Some(b), look, false);
                    }
                    let n = if outer { name } else { inside };
                    let of = |b: &El| {
                        b.kid(n)
                            .or_else(|| if outer { b.kid(alt) } else { None })
                            .cloned()
                    };
                    // 条件样式里的上下左右是那一块的外边。
                    for p in &parts {
                        let kind = p.at("type").unwrap_or("");
                        let row = kind.ends_with("Row") || kind.ends_with("Horz");
                        let col = kind.ends_with("Col") || kind.ends_with("Vert");
                        let edge_of = match name {
                            "top" | "bottom" => row || kind.ends_with("Cell") || outer,
                            _ => col || kind.ends_with("Cell") || outer,
                        };
                        let b = p.down("tcPr/tcBorders");
                        let k = if edge_of {
                            b.and_then(|b| b.kid(name).or_else(|| b.kid(alt)))
                        } else {
                            b.and_then(|b| b.kid(inside))
                        };
                        if k.is_some() {
                            return edge(k, look, false);
                        }
                    }
                    let whole = match name {
                        "top" => outer || apart(r.checked_sub(1)),
                        "bottom" => outer || apart(Some(r + down)),
                        _ => outer,
                    };
                    let here = own_edges.and_then(|b| {
                        b.kid(if whole { name } else { inside })
                            .or_else(|| b.kid(alt).filter(|_| whole))
                    });
                    if here.is_some() {
                        return edge(here, look, false);
                    }
                    let b = tables.iter().chain(&base).find_map(of);
                    edge(b.as_ref(), look, false)
                };
                let mut css = String::new();
                let mut slant = Vec::new();
                let mut thin: f64 = 0.0;
                for (n, alt, outer, inside) in [
                    ("top", "top", top, "insideH"),
                    ("right", "end", right, "insideV"),
                    ("bottom", "bottom", bottom, "insideH"),
                    ("left", "start", left, "insideV"),
                ] {
                    if let Some(b) = side(n, alt, outer, inside).filter(|b| !b.is_empty()) {
                        let _ = write!(css, "border-{}:{b};", flowing(n));
                        // 浏览器的线宽只有整像素，多占少占的从里面补回来，不然每行都差一点。
                        let w = b.split("pt").next().and_then(|w| w.parse::<f64>().ok());
                        if let Some(w) = w.filter(|_| n == "top") {
                            thin = (w / 0.75).floor().max(1.0) * 0.75 - w;
                        }
                    }
                }
                // 斜线表头。
                for (n, line) in [("tl2br", "0 0L1 1"), ("tr2bl", "1 0L0 1")] {
                    let b = own.and_then(|o| o.kid("tcBorders")?.kid(n));
                    let from = |p: &El| p.down("tcPr/tcBorders")?.kid(n).cloned();
                    let b = b.cloned().or_else(|| parts.iter().find_map(from));
                    if let Some(l) = edge(b.as_ref(), look, false).filter(|l| !l.is_empty()) {
                        let mut l = l.splitn(3, ' ');
                        let w = l.next().and_then(|w| number(w.trim_end_matches("pt")));
                        let dash = match l.next() {
                            Some("dashed") => " stroke-dasharray='4 3'",
                            Some("dotted") => " stroke-dasharray='1 1.5'",
                            _ => "",
                        };
                        let line = format!(
                            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1 1' preserveAspectRatio='none'><path d='M{line}' stroke='{}' stroke-width='{}'{dash} vector-effect='non-scaling-stroke'/></svg>",
                            l.next().unwrap_or("#000"),
                            r2(w.unwrap_or(0.5) / 0.75)
                        );
                        slant.push(format!(
                            "{} 0 0/100% 100% no-repeat",
                            draw::inline_svg(&line)
                        ));
                    }
                }
                let mar = own.and_then(|o| o.kid("tcMar"));
                let pads = [
                    ("top", "top"),
                    ("right", "end"),
                    ("bottom", "bottom"),
                    ("left", "start"),
                ];
                let mut pads: Vec<f64> = pads
                    .iter()
                    .zip(pad)
                    .map(|((n, a), d)| margin(mar, n, a).or(margin(own_pad, n, a)).unwrap_or(d))
                    .collect();
                if !self.open && !self.hangul {
                    pads[0] = head;
                }
                let _ = write!(
                    css,
                    "padding-block:{}pt {}pt;padding-inline:{}pt {}pt;",
                    r2(pads[0]),
                    r2(pads[2]),
                    r2(pads[3]),
                    r2(pads[1])
                );
                let shade = own
                    .and_then(|o| shading(o.kid("shd"), look))
                    .or_else(|| parts.iter().find_map(|p| shading(p.down("tcPr/shd"), look)))
                    .or_else(|| {
                        styles
                            .iter()
                            .find_map(|s| shading(s.down("tcPr/shd"), look))
                    });
                // 开放文档的单元格底图：铺满、平铺，或者只放一张。
                if let Some(i) = own.and_then(|o| o.kid("cellImage"))
                    && let Some(path) = i.at("r:embed").and_then(|id| look.rels.target(id))
                    && let Some(n) = kit.picture(path)
                {
                    slant.push(match i.at("how") {
                        Some("stretch") => format!("var(--p{n}) 0 0/100% 100% no-repeat"),
                        Some("no-repeat") => format!(
                            "var(--p{n}) {} no-repeat",
                            escape(i.at("at").unwrap_or("center"))
                        ),
                        _ => format!("var(--p{n})"),
                    });
                }
                if let Some(c) = shade {
                    slant.push(c.css());
                }
                if !slant.is_empty() {
                    let _ = write!(css, "background:{};", slant.join(","));
                }
                // 渐变、花纹和图片的底。
                let mut under = String::new();
                if let Some(f) = own
                    .and_then(|o| o.kid("cellFill"))
                    .and_then(|f| look.fill(f, kit))
                {
                    let (more, html) = draw::cell_back(&f, kit);
                    css.push_str(&more);
                    under = html;
                }
                let v = own
                    .and_then(|o| o.val("vAlign"))
                    .or_else(|| parts.iter().find_map(|p| p.down("tcPr")?.val("vAlign")))
                    .or_else(|| styles.iter().find_map(|s| s.down("tcPr")?.val("vAlign")));
                let turned = match own.and_then(|o| o.val("textDirection")) {
                    Some("tbRl" | "tbRlV" | "tbV" | "rl" | "rlV") => "writing-mode:vertical-rl;",
                    Some("btLr" | "lr") => "writing-mode:sideways-lr;",
                    _ => "",
                };
                // 竖排的格子里，“上中下”说的是从一侧到另一侧，由里面那一层来摆。
                match v {
                    _ if !turned.is_empty() => {}
                    Some("center") => css.push_str("vertical-align:middle;"),
                    Some("bottom") => css.push_str("vertical-align:bottom;"),
                    _ => {}
                }
                let w: f64 = widths
                    .get(c.col..(c.col + c.span).min(columns))
                    .map_or(0.0, |w| w.iter().sum());
                let of = |n: &str| -> Vec<El> {
                    parts
                        .iter()
                        .filter_map(|p| p.kid(n))
                        .chain(styles.iter().filter_map(|s| s.kid(n)))
                        .cloned()
                        .collect()
                };
                let inner = Place {
                    table_r: of("rPr"),
                    table_p: of("pPr"),
                    in_table: true,
                    width: (w - pads[1] - pads[3]).max(4.0),
                    dark: shade.map_or(place.dark, |c| c.light() < 0.35),
                    color: place.color,
                    body: place.body,
                };
                let mut text = self.inner(&c.e, &inner, look, kit);
                if let Some(h) = exact.filter(|_| down == 1 && turned.is_empty()) {
                    text = format!(
                        r#"<div style="height:{}pt;overflow:hidden">{text}</div>"#,
                        r2(h - pads[0] - pads[2])
                    );
                }
                if !turned.is_empty() {
                    let side = match v {
                        Some("center") => "justify-content:center",
                        Some("bottom") => "justify-content:flex-end",
                        _ => "",
                    };
                    let fixed = if exact.is_some() { " fixed" } else { "" };
                    text =
                        format!(r#"<div class="turn{fixed}" style="{turned}{side}">{text}</div>"#);
                }
                let fine = if thin.abs() > 0.02 {
                    let _ = write!(css, "--b:{}pt;", r2(-thin));
                    " fine"
                } else {
                    ""
                };
                let class = kit.class(&css);
                let _ = write!(html, r#"<td class="{class}{fine}" data-c="{}""#, c.col);
                if c.span > 1 {
                    let _ = write!(html, r#" colspan="{}""#, c.span);
                }
                if down > 1 {
                    let _ = write!(html, r#" rowspan="{down}""#);
                }
                let _ = write!(html, ">{under}{text}</td>");
            }
            if at < columns {
                let _ = write!(
                    html,
                    r#"<td data-c="{at}" colspan="{}"></td>"#,
                    columns - at
                );
            }
            html.push_str("</tr>\n");
        }
        let float = props.kid("tblpPr");
        let indent = get("tblInd")
            .filter(|i| i.at("type") != Some("pct"))
            .and_then(|i| i.num("w"))
            .map_or(0.0, |w| w / 20.0);
        let jc = get("jc")
            .and_then(|j| j.at("val").map(str::to_owned))
            .unwrap_or_default();
        let shift = match jc.as_str() {
            _ if float.is_some() => 0.0,
            "center" => (place.width - sum) / 2.0,
            "right" | "end" => place.width - sum,
            // 老版本里表格往左伸出一个边距，让格子里的字和正文对齐。
            _ => {
                indent
                    - if self.old || place.in_table {
                        pad[3]
                    } else {
                        0.0
                    }
            }
        };
        let mut css = if loose {
            format!("inline-size:{}%;", r2(sum / place.width * 100.0))
        } else {
            format!("inline-size:{}pt;", r2(sum))
        };
        if shift != 0.0 {
            let _ = write!(css, "margin-inline-start:{}pt;", r2(shift));
        }
        // 从右往左的表格：第一列在最右边，整张表也靠右。
        let back = get("bidiVisual").is_some_and(|b| b.flag("val") != Some(false));
        let dir = if back { r#" dir="rtl""# } else { "" };
        if let Some(s) = spacing {
            let _ = write!(css, "border-collapse:separate;border-spacing:{}pt;", r2(s));
        }
        let table = format!(r#"<table class="tb"{dir} style="{css}">{html}</table>"#);
        let Some(f) = float else { return table };
        let t = |n: &str| f.num(n).unwrap_or(0.0) / 20.0;
        let x = f
            .at("tblpXSpec")
            .map_or_else(|| r2(t("tblpX")).to_string(), json);
        let y = f
            .at("tblpYSpec")
            .map_or_else(|| r2(t("tblpY")).to_string(), json);
        let hr = json(
            &f.at("horzAnchor")
                .unwrap_or("column")
                .replace("text", "column"),
        );
        let vr = json(
            &f.at("vertAnchor")
                .unwrap_or("page")
                .replace("text", "paragraph"),
        );
        let gap = [
            t("topFromText"),
            t("rightFromText"),
            t("bottomFromText"),
            t("leftFromText"),
        ];
        let a = self.anchor(
            &[&hr, &x, &vr, &y],
            f.at("wrap").unwrap_or("square"),
            (false, f.num("z").map_or(0, |z| z as i64)),
            gap,
            f.at("side").unwrap_or("both"),
            &format!("width:{}pt", r2(sum)),
            &table,
        );
        format!(r#"<div class="p ft">{a}</div>"#)
    }

    /// 一节：纸张、边距、分栏、页眉页脚，写成 `page.js` 要的样子。
    fn section(
        &self,
        s: &El,
        look: &Look<'_>,
        heads: &[HashMap<String, usize>; 2],
        even: bool,
        mirror: bool,
        notes: &El,
    ) -> String {
        let list = |m: &HashMap<String, usize>| {
            let v: Vec<String> = m.iter().map(|(k, v)| format!("{}:{v}", json(k))).collect();
            format!("{{{}}}", v.join(","))
        };
        let pn = s.kid("pgNumType");
        let fmt = pn.and_then(|p| p.at("fmt")).unwrap_or("decimal");
        let names = |kind: &str, n: i64| -> String {
            if kind == "decimal" {
                return "null".into();
            }
            let v: Vec<String> = (1..=n).map(|i| json(&numbers::count(i, kind))).collect();
            format!("[{}]", v.join(","))
        };
        let rule = |n: &str| note_rule(s, notes, "footnotePr", n);
        format!(
            r#"{{{},"lead":{},"sep":{},"level":{},"type":{},"title":{},"even":{even},"mirror":{mirror},"head":{},"foot":{},"start":{},"names":{},"va":{},"marks":{},"each":{},"from":{},"rtl":{}{}}}"#,
            self.sheet(s, look),
            s.kid("first")
                .map_or("null".into(), |f| format!("{{{}}}", self.sheet(f, look))),
            s.kid("cols").and_then(|c| c.flag("sep")).unwrap_or(false),
            s.kid("cols").and_then(|c| c.flag("level")).unwrap_or(true),
            json(s.val("type").unwrap_or("nextPage")),
            s.on("titlePg").unwrap_or(false),
            list(&heads[0]),
            list(&heads[1]),
            pn.and_then(|p| p.num("start"))
                .map_or("null".into(), |v| v.to_string()),
            names(fmt, 1200),
            json(s.val("vAlign").unwrap_or("top")),
            names(rule("numFmt").unwrap_or("decimal"), 99),
            rule("numRestart") == Some("eachPage"),
            rule("numStart").and_then(number).unwrap_or(1.0),
            s.on("bidi") == Some(true),
            self.line_numbers(s),
        )
    }

    /// 行号：隔几行写一个、从几起、离正文多远、什么时候重来。
    fn line_numbers(&self, s: &El) -> String {
        let Some((l, by)) = s
            .kid("lnNumType")
            .and_then(|l| Some((l, l.num("countBy")?)))
            .filter(|l| l.1 >= 1.0)
        else {
            return String::new();
        };
        format!(
            r#","ln":{{"by":{by},"from":{},"gap":{},"mode":{},"class":{},"names":{}}}"#,
            l.num("start").unwrap_or(0.0) + 1.0,
            l.num("distance")
                .filter(|d| *d > 0.0)
                .map_or("null".into(), |d| r2(d / 20.0).to_string()),
            json(l.at("restart").unwrap_or("newPage")),
            json(&self.line_class),
            l.at("fmt").map_or("null".into(), |f| {
                let v: Vec<String> = (1..=999).map(|i| json(&numbers::count(i, f))).collect();
                format!("[{}]", v.join(","))
            }),
        )
    }

    /// 纸张、边距、分栏和页面边框，写成 JSON 里的几项。
    fn sheet(&self, s: &El, look: &Look<'_>) -> String {
        let size = s.kid("pgSz");
        let get = |n: &str, d: f64| size.and_then(|s| s.num(n)).unwrap_or(d) / 20.0;
        let (w, h) = (get("w", 11906.0), get("h", 16838.0));
        let m = s.kid("pgMar");
        let mar = |n: &str, d: f64| m.and_then(|m| m.num(n)).unwrap_or(d) / 20.0;
        let (gutter, left, right) = (
            mar("gutter", 0.0),
            mar("left", 1800.0),
            mar("right", 1800.0),
        );
        let room = if upright(s) {
            h - mar("top", 1440.0).abs() - mar("bottom", 1440.0).abs()
        } else {
            w - left - right - gutter
        };
        let columns = columns(s, room);
        let cols: Vec<String> = columns
            .iter()
            .map(|c| format!("[{},{}]", r2(c.0), r2(c.1)))
            .collect();
        let mut edges = String::new();
        if let Some(b) = s.kid("pgBorders") {
            let text = b.at("offsetFrom") != Some("page");
            for (n, base) in [
                ("top", mar("top", 1440.0)),
                ("right", right),
                ("bottom", mar("bottom", 1440.0)),
                ("left", left),
            ] {
                if let Some(e) = b.kid(n) {
                    let line = edge(Some(e), look, false).unwrap_or_default();
                    let gap = e.num("space").unwrap_or(0.0);
                    let at = if text { (base - gap).max(0.0) } else { gap };
                    let _ = write!(edges, "border-{n}:{line};{n}:{}pt;", r2(at));
                }
            }
        }
        // 只围首页，或者除了首页都围。
        let only = match s.kid("pgBorders").and_then(|b| b.at("display")) {
            Some("firstPage") => 1,
            Some("notFirstPage") => 2,
            _ => 0,
        };
        format!(
            r#""w":{},"h":{},"mt":{},"mr":{},"mb":{},"ml":{},"hd":{},"ft":{},"cols":[{}],"edges":{},"only":{only},"tb":{}"#,
            r2(w),
            r2(h),
            r2(mar("top", 1440.0)),
            r2(right),
            r2(mar("bottom", 1440.0)),
            r2(left + gutter),
            r2(mar("header", 720.0)),
            r2(mar("footer", 720.0)),
            cols.join(","),
            json(&edges),
            upright(s),
        )
    }
}

/// Word 2010 起的文字效果，名字前面都带 `w14:`：去掉以后和图形的写法一样，
/// 只是透明度说的是“透掉多少”，正好反过来。
fn modern(e: &El) -> El {
    let own = |n: &str| n.trim_start_matches("w14:").to_owned();
    let mut n = super::xml::Node {
        name: own(&e.name).into(),
        attrs: e
            .attrs
            .iter()
            .map(|(k, v)| (own(k).into(), v.clone()))
            .collect(),
        kids: e.kids.iter().map(modern).collect(),
        ..Default::default()
    };
    if &*n.name == "alpha"
        && let Some((_, v)) = n.attrs.iter_mut().find(|a| &*a.0 == "val")
        && let Some(p) = number(v)
    {
        *v = (100_000.0 - p).to_string().into();
    }
    n.into()
}

/// 字的填充，不管是哪一代的写法。
fn ink(r: &Run, look: &Look<'_>) -> Option<draw::Fill> {
    let f = modern(r.kid("w14:textFill")?);
    look.fill(&f, &mut Kit::new(None))
}

/// 字的轮廓。
fn rim(r: &Run, look: &Look<'_>) -> Option<draw::Line> {
    let l = modern(r.kid("w14:textOutline")?);
    look.line(Some((&l, look)), None, &mut Kit::new(None))
}

/// 渐变、轮廓、发光、阴影，写成样式。
fn effects(r: &Run, look: &Look<'_>) -> String {
    let mut css = String::new();
    let fill = ink(r, look);
    match &fill {
        Some(draw::Fill::None) => css.push_str("-webkit-text-fill-color:transparent;"),
        Some(draw::Fill::Solid(c)) => {
            let _ = write!(css, "color:{};", c.css());
        }
        Some(f) => css.push_str(&draw::ink(f).unwrap_or_default()),
        None => {}
    }
    if let Some(l) = rim(r, look) {
        let _ = write!(
            css,
            "-webkit-text-stroke:{}pt {};",
            r2(l.width),
            l.color.css()
        );
    }
    let mut shades = Vec::new();
    if let Some(g) = r.kid("w14:glow").map(modern)
        && let Some(c) = look.color_in(&g)
    {
        let w = g.num("rad").unwrap_or(0.0) / EMU;
        // 一层太淡，叠两层才像。
        for k in [0.5, 1.0] {
            shades.push(format!("0 0 {}pt {}", r2(w * k), c.css()));
        }
    }
    // 渐变是垫在底下透出来的，影子会盖在它上面；这时不画影子。
    if let Some(s) = r.kid("w14:shadow").map(modern)
        && !matches!(fill, Some(draw::Fill::Gradient { .. }))
        && let Some(c) = look.color_in(&s)
    {
        let d = s.num("dist").unwrap_or(0.0) / EMU;
        let a = (s.num("dir").unwrap_or(0.0) / 60000.0).to_radians();
        shades.push(format!(
            "{}pt {}pt {}pt {}",
            r2(d * a.cos()),
            r2(d * a.sin()),
            r2(s.num("blurRad").unwrap_or(0.0) / EMU),
            c.css()
        ));
    }
    if !shades.is_empty() {
        let _ = write!(css, "text-shadow:{};", shades.join(","));
    }
    css
}

/// 上下左右换成跟着文字走的说法：从右往左的表格里，“左”是第一列那边。
fn flowing(side: &str) -> &'static str {
    match side {
        "top" => "block-start",
        "bottom" => "block-end",
        "right" => "inline-end",
        _ => "inline-start",
    }
}

/// 注的一条规矩：这一节写了的照这一节的，没写的看整份文档的。
fn note_rule<'a>(s: &'a El, all: &'a El, kind: &str, n: &str) -> Option<&'a str> {
    [s, all].into_iter().find_map(|e| e.kid(kind)?.val(n))
}

/// 这一节是竖排的。
fn upright(s: &El) -> bool {
    matches!(
        s.val("textDirection"),
        Some("tbRl" | "tbRlV" | "rl" | "rlV")
    )
}

/// 添上一个属性，压过原来的。
fn with(props: Option<&El>, name: &str, val: &str) -> El {
    let mut n = props.map(|p| (**p).clone()).unwrap_or_default();
    let own = super::xml::Node {
        name: name.into(),
        attrs: vec![("val".into(), val.into())],
        ..Default::default()
    };
    n.kids.insert(0, own.into());
    n.into()
}

impl Run {
    /// 两可的标点归不归东亚字体。
    fn at_hint(&self) -> bool {
        self.all().find_map(|e| e.kid("rFonts")?.at("hint")) == Some("eastAsia")
    }
}

fn push(parts: &mut [String], s: &str) {
    if let Some(p) = parts.last_mut() {
        p.push_str(s);
    }
}

fn indent(p: &Para, a: &str, b: &str, em: f64) -> f64 {
    for e in &p.0 {
        let Some(i) = e.kid("ind") else { continue };
        if let Some(c) = i
            .num(&format!("{a}Chars"))
            .or_else(|| i.num(&format!("{b}Chars")))
            .filter(|c| *c != 0.0)
        {
            return c / 100.0 * em;
        }
        if let Some(v) = i.num(a).or_else(|| i.num(b)) {
            return v / 20.0;
        }
    }
    0.0
}

/// 每一栏的宽度，和它后面的空。
fn columns(s: &El, room: f64) -> Vec<(f64, f64)> {
    let Some(c) = s.kid("cols") else {
        return vec![(room, 0.0)];
    };
    let n = c.num("num").unwrap_or(1.0).clamp(1.0, 20.0);
    if c.flag("equalWidth") == Some(false) {
        let v: Vec<(f64, f64)> = c
            .all("col")
            .map(|c| (twips(c.num("w")), twips(c.num("space"))))
            .filter(|c| c.0 > 1.0)
            .collect();
        if !v.is_empty() {
            return v;
        }
    }
    let gap = c.num("space").unwrap_or(720.0) / 20.0;
    let w = ((room - gap * (n - 1.0)) / n).max(10.0);
    (0..n as usize)
        .map(|i| (w, if i + 1 < n as usize { gap } else { 0.0 }))
        .collect()
}

fn numbering(root: Option<&El>, rels: &Rels) -> HashMap<String, Num> {
    let Some(root) = root else {
        return HashMap::new();
    };
    let pictures: HashMap<&str, String> = root
        .all("numPicBullet")
        .filter_map(|b| {
            Some((
                b.at("numPicBulletId")?,
                rels.target(b.find("imagedata")?.at("r:id")?)?.to_owned(),
            ))
        })
        .collect();
    let level = |l: &El| Level {
        kind: l.val("numFmt").unwrap_or("decimal").to_owned(),
        text: l.val("lvlText").unwrap_or("").to_owned(),
        start: l.val_num("start").unwrap_or(1.0) as i64,
        restart: l.val_num("lvlRestart").map(|v| v as i64),
        legal: l.on("isLgl").unwrap_or(false),
        suff: l.val("suff").unwrap_or("tab").to_owned(),
        p: l.kid("pPr").cloned(),
        r: l.kid("rPr").cloned(),
        side: match l.val("lvlJc") {
            Some("right" | "end") => "nr",
            Some("center") => "nr nc",
            _ => "",
        },
        picture: l
            .val("lvlPicBulletId")
            .and_then(|i| pictures.get(i).cloned()),
    };
    let levels = |e: &El| -> Vec<Level> {
        let mut v = vec![Level::default(); 9];
        for l in e.all("lvl") {
            if let Some(i) = l.num("ilvl").filter(|i| *i < 9.0) {
                v[i as usize] = level(l);
            }
        }
        v
    };
    let bases: HashMap<&str, &El> = root
        .all("abstractNum")
        .filter_map(|a| Some((a.at("abstractNumId")?, a)))
        .collect();
    // 指向另一套列表样式的，用那一套。
    let real = |id: &str| -> Option<(String, &El)> {
        let a = *bases.get(id)?;
        let Some(link) = a.val("numStyleLink") else {
            return Some((id.to_owned(), a));
        };
        let to = bases.iter().find(|(_, b)| b.val("styleLink") == Some(link));
        Some(to.map_or((id.to_owned(), a), |(i, b)| ((*i).to_owned(), *b)))
    };
    let mut out = HashMap::new();
    for n in root.all("num") {
        let (Some(id), Some((base, a))) = (n.at("numId"), n.val("abstractNumId").and_then(real))
        else {
            continue;
        };
        let mut num = Num {
            base,
            levels: levels(a),
            starts: [false; 9],
            begun: false,
        };
        for o in n.all("lvlOverride") {
            let Some(i) = o.num("ilvl").filter(|i| *i < 9.0).map(|i| i as usize) else {
                continue;
            };
            if let Some(l) = o.kid("lvl") {
                num.levels[i] = level(l);
            }
            if let Some(s) = o.val_num("startOverride") {
                num.levels[i].start = s as i64;
                num.starts[i] = true;
            }
        }
        out.insert(id.to_owned(), num);
    }
    out
}

fn notes(root: Option<&El>, name: &str) -> HashMap<String, El> {
    root.iter()
        .flat_map(|r| r.all(name))
        .filter(|n| n.at("type").is_none_or(|t| t == "normal"))
        .filter_map(|n| Some((n.at("id")?.to_owned(), n.clone())))
        .collect()
}

pub fn convert(pkg: Package) -> Option<Made> {
    let main = pkg
        .rels("")
        .of("officeDocument")
        .unwrap_or("word/document.xml")
        .to_owned();
    let mut doc = pkg.xml(&main)?;
    if doc.at("conformance") == Some("strict") {
        pkg.strict();
        doc = pkg.xml(&main)?;
    }
    let body = doc.kid("body")?.clone();
    let rels = pkg.rels(&main);
    let part = |kind: &str| rels.of(kind).and_then(|p| pkg.xml(p));
    let theme = Theme::new(part("theme").as_ref());
    let settings = part("settings").unwrap_or_default();
    let map: ColorMap = settings
        .kid("clrSchemeMapping")
        .iter()
        .flat_map(|m| m.attrs.iter())
        .map(|(k, v)| {
            let short = |s: &str| {
                s.replace("background", "bg")
                    .replace("text", "tx")
                    .replace("light", "lt")
                    .replace("dark", "dk")
            };
            (
                match &**k {
                    "bg1" => "background1",
                    "t1" => "text1",
                    "bg2" => "background2",
                    "t2" => "text2",
                    k => k,
                }
                .to_owned(),
                short(v),
            )
        })
        .collect();
    let sheet = part("styles").unwrap_or_default();
    let mut styles = HashMap::new();
    let (mut default_p, mut default_t) = (String::new(), String::new());
    for s in sheet.all("style") {
        let Some(id) = s.at("styleId") else { continue };
        let kind = s.at("type").unwrap_or("paragraph").to_owned();
        if s.flag("default") == Some(true) {
            match kind.as_str() {
                "paragraph" => id.clone_into(&mut default_p),
                "table" => id.clone_into(&mut default_t),
                _ => {}
            }
        }
        styles.insert(
            id.to_owned(),
            Style {
                kind,
                based: s.val("basedOn").map(str::to_owned),
                e: s.clone(),
            },
        );
    }
    let number_part = rels.of("numbering").map(str::to_owned);
    let number_rels = number_part
        .as_ref()
        .map(|p| pkg.rels(p))
        .unwrap_or_default();
    let compat = settings.kid("compat");
    let mode = compat
        .iter()
        .flat_map(|c| c.all("compatSetting"))
        .find(|c| c.at("name") == Some("compatibilityMode"))
        .and_then(|c| c.num("val"))
        .unwrap_or(12.0);
    let foot_rels = rels
        .of("footnotes")
        .map(|p| pkg.rels(p))
        .unwrap_or_default();
    let end_rels = rels.of("endnotes").map(|p| pkg.rels(p)).unwrap_or_default();
    let lang = settings
        .kid("themeFontLang")
        .and_then(|l| l.at("eastAsia"))
        .map(str::to_owned);
    let lang = lang
        .or_else(|| {
            sheet
                .down("docDefaults/rPrDefault/rPr")?
                .kid("lang")?
                .at("eastAsia")
                .map(str::to_owned)
        })
        .unwrap_or_else(|| crate::home::home().tag.into());
    let mut w = Word {
        default_p,
        default_t,
        base_r: sheet.down("docDefaults/rPrDefault/rPr").cloned(),
        base_p: sheet.down("docDefaults/pPrDefault/pPr").cloned(),
        nums: numbering(part("numbering").as_ref(), &number_rels),
        counts: HashMap::new(),
        outline: None,
        grid: None,
        char_space: 0.0,
        lang,
        tab: settings.val_num("defaultTabStop").unwrap_or(720.0) / 20.0,
        old: mode < 15.0,
        add_space: compat
            .and_then(|c| c.on("doNotUseHTMLParagraphAutoSpacing"))
            .unwrap_or(false),
        open: compat.and_then(|c| c.on("openDocument")).unwrap_or(false),
        hangul: compat.and_then(|c| c.on("hangulDocument")).unwrap_or(false),
        cell_gap: compat.and_then(|c| c.on("noCellGap")) != Some(true),
        grid_in_tables: compat
            .and_then(|c| c.on("adjustLineHeightInTable"))
            .unwrap_or(false),
        fields: Vec::new(),
        links: Vec::new(),
        marks: Vec::new(),
        foot: Vec::new(),
        notes: [
            notes(part("footnotes").as_ref(), "footnote"),
            notes(part("endnotes").as_ref(), "endnote"),
        ],
        used: [Vec::new(), Vec::new()],
        note_kind: Default::default(),
        note_from: [(1, false); 2],
        note_at: [0; 2],
        labels: Default::default(),
        inside: None,
        depth: 0,
        z: 0,
        paper: [595.3, 841.9, 90.0, 90.0, 72.0, 72.0],
        size: None,
        kinds: HashMap::new(),
        line_class: String::new(),
        running: false,
        wanted: HashSet::new(),
        review: Review::read(&pkg, &rels),
        styles,
    };
    // 先把各节找出来，段落的行距要看它在哪一节。
    fn sections(e: &El, out: &mut Vec<El>) {
        for k in &e.kids {
            match &*k.name {
                "p" => out.extend(k.down("pPr/sectPr").cloned()),
                "sectPr" => out.push(k.clone()),
                "sdt" | "sdtContent" | "customXml" | "ins" => sections(k, out),
                _ => {}
            }
        }
    }
    let mut list = Vec::new();
    sections(&body, &mut list);
    let loose = !body.kids.last().is_some_and(|k| k.is("sectPr"));
    if loose {
        list.push(El::default());
    }
    let mut kit = Kit::new(None);
    kit.lang.clone_from(&w.lang);
    // 页眉页脚：没写的沿用上一节的。
    let mut heads: [HashMap<String, usize>; 2] = Default::default();
    let mut parts: Vec<String> = Vec::new();
    let mut per_section = Vec::new();
    for s in &list {
        for (i, n) in ["headerReference", "footerReference"].iter().enumerate() {
            for r in s.all(n) {
                if let Some(p) = r.at("r:id").and_then(|id| rels.target(id)) {
                    let at = parts.iter().position(|x| x == p).unwrap_or_else(|| {
                        parts.push(p.to_owned());
                        parts.len() - 1
                    });
                    heads[i].insert(r.at("type").unwrap_or("default").to_owned(), at);
                }
            }
        }
        per_section.push(heads.clone());
    }
    let read: Vec<(El, Rels)> = parts
        .iter()
        .map(|p| (pkg.xml(p).unwrap_or_default(), pkg.rels(p)))
        .collect();
    for e in read.iter().map(|r| &r.0).chain([&body]) {
        vml::types(e, &mut w.kinds);
    }
    kit.pkg = Some(pkg);
    let look = |rels| Look {
        theme: &theme,
        map: &map,
        rels,
        ph: None,
        group: None,
        cast: None,
    };
    let room = |s: &El| {
        let get = |a: &str, b: &str, d: f64| s.kid(a).and_then(|e| e.num(b)).unwrap_or(d) / 20.0;
        if upright(s) {
            return get("pgSz", "h", 16838.0)
                - get("pgMar", "top", 1440.0).abs()
                - get("pgMar", "bottom", 1440.0).abs();
        }
        get("pgSz", "w", 11906.0)
            - get("pgMar", "left", 1800.0)
            - get("pgMar", "right", 1800.0)
            - get("pgMar", "gutter", 0.0)
    };
    let set_grid = |w: &mut Word, s: &El| {
        for (i, (n, d)) in [("footnotePr", "decimal"), ("endnotePr", "lowerRoman")]
            .into_iter()
            .enumerate()
        {
            let rule = |k: &str| note_rule(s, &settings, n, k);
            rule("numFmt").unwrap_or(d).clone_into(&mut w.note_kind[i]);
            let from = rule("numStart").and_then(number).unwrap_or(1.0) as i64;
            let again = rule("numRestart") == Some("eachSect");
            w.note_from[i] = (from, again);
            if again {
                w.note_at[i] = 0;
            }
        }
        let get = |a: &str, b: &str, d: f64| s.kid(a).and_then(|e| e.num(b)).unwrap_or(d) / 20.0;
        w.paper = [
            get("pgSz", "w", 11906.0),
            get("pgSz", "h", 16838.0),
            get("pgMar", "left", 1800.0),
            get("pgMar", "right", 1800.0),
            get("pgMar", "top", 1440.0),
            get("pgMar", "bottom", 1440.0),
        ];
        let g = s.kid("docGrid");
        let kind = g.and_then(|g| g.at("type")).unwrap_or("default");
        w.grid = g
            .filter(|_| kind != "default")
            .and_then(|g| g.num("linePitch"))
            .map(|p| p / 20.0)
            .filter(|p| *p > 4.0);
        w.char_space = if matches!(kind, "linesAndChars" | "snapToChars") {
            g.and_then(|g| g.num("charSpace")).unwrap_or(0.0) / 4096.0
        } else {
            0.0
        };
    };
    if let Some(s) = list.first() {
        set_grid(&mut w, s);
    }
    let rule = |s: &&Style| {
        s.e.val("name")
            .is_some_and(|n| n.eq_ignore_ascii_case("line number"))
    };
    let run = Run {
        char_style: w
            .styles
            .values()
            .find(rule)
            .and_then(|s| s.e.kid("rPr").cloned())
            .into_iter()
            .collect(),
        para: w.style_parts(&w.default_p, "rPr"),
        base: w.base_r.clone(),
        ..Run::default()
    };
    w.line_class = kit.class(&w.run_css(&run, false, &Place::default(), &look(&rels)));
    let mut html = String::new();
    if !w.open {
        // 标点怎么收窄、行末怎么挤，由脚本按这几样来办。
        let squeeze = settings
            .val("characterSpacingControl")
            .is_some_and(|v| v.to_lowercase().starts_with("compress"));
        let _ = write!(
            html,
            r#"<i id="set" hidden data-kern="{}" data-squeeze="{}" data-lean="{}" data-ja="{}"></i>"#,
            u8::from(settings.on("noPunctuationKerning") != Some(true)),
            u8::from(squeeze),
            u8::from(!w.old),
            u8::from(w.lang.starts_with("ja")),
        );
    }
    for (e, r) in &read {
        let p = Place {
            width: list.first().map_or(400.0, room),
            ..Place::default()
        };
        w.running = true;
        let mut inner = w.inner(e, &p, &look(r), &mut kit);
        w.running = false;
        // 开放文档的页眉页脚是一个框：有最小高度、底色和边框。
        if let Some(b) = e.kid("band") {
            let n = |k: &str| r2(b.num(k).unwrap_or(0.0) / 20.0);
            let mut css = format!(
                "position:relative;display:flow-root;box-sizing:border-box;min-height:{}pt;margin:0 {}pt 0 {}pt;",
                n("min"),
                n("right"),
                n("left")
            );
            if let Some(c) = color_of(b, "fill", &look(r)) {
                let _ = write!(css, "background:{};", c.css());
            }
            if let Some(v) = b.at("vert").filter(|v| matches!(*v, "center" | "end")) {
                let _ = write!(css, "align-content:{v};");
            }
            for s in ["top", "right", "bottom", "left"] {
                if let Some(k) = b.kid(s) {
                    let _ = write!(
                        css,
                        "border-{s}:{};padding-{s}:{}pt;",
                        edge(Some(k), &look(r), false).unwrap_or_default(),
                        r2(k.num("space").unwrap_or(0.0))
                    );
                }
            }
            let gap = format!(
                r#"<div class="gap" style="block-size:{}pt"></div>"#,
                n("gap")
            );
            inner = format!(r#"<div class="band" style="{css}">{inner}</div>"#);
            inner = if b.flag("after") == Some(true) {
                inner + &gap
            } else {
                gap + &inner
            };
        }
        let _ = write!(html, r#"<template class="hf">{inner}</template>"#);
    }
    let even = settings.on("evenAndOddHeaders").unwrap_or(false);
    let mirror = settings.on("mirrorMargins").unwrap_or(false);
    let here = look(&rels);
    let mut at = 0;
    let width = |i: usize| {
        list.get(i).map_or(400.0, |s| {
            columns(s, room(s)).first().map_or(400.0, |c| c.0)
        })
    };
    // 每一节宽度可能不同，表格的百分比宽度要用到，所以一节一节来。
    let mut flow = Flow::default();
    let mut done = String::new();
    let mut current = 0;
    let all: Vec<El> = body.kids.clone();
    let mut start = 0;
    // 已经放好了几条尾注，和占着位子的。
    let (mut noted, mut held) = (0, Vec::new());
    let wrap = |w: &Word, flow: &mut Flow, i: usize, s: &El| {
        let data = w.section(
            s,
            &here,
            &per_section[i.min(per_section.len() - 1)],
            even,
            mirror,
            &settings,
        );
        let out = std::mem::take(&mut flow.out);
        *flow = Flow::default();
        format!(
            "<template class=\"sec\" data-s='{}'>{out}</template>\n",
            attr(&data)
        )
    };
    while start < all.len() {
        let end = all[start..]
            .iter()
            .position(|k| {
                let mut v = Vec::new();
                sections(
                    &super::xml::Node {
                        kids: vec![k.clone()],
                        ..Default::default()
                    }
                    .into(),
                    &mut v,
                );
                !v.is_empty()
            })
            .map_or(all.len(), |i| start + i + 1);
        let some: El = super::xml::Node {
            kids: all[start..end].to_vec(),
            ..Default::default()
        }
        .into();
        let place = Place {
            width: width(at),
            body: true,
            ..Place::default()
        };
        w.blocks(
            &some,
            &mut flow,
            &place,
            &here,
            &mut kit,
            &mut |w, flow, s| {
                // 尾注要放在每一节后面的，先占个位子。
                if note_rule(s, &settings, "endnotePr", "pos") == Some("sectEnd")
                    && noted < w.used[1].len()
                {
                    let _ = write!(flow.out, "<!--{noted} {} {current}-->", w.used[1].len());
                    held.push((noted, w.used[1].len(), current));
                    noted = w.used[1].len();
                }
                done.push_str(&wrap(w, flow, current, s));
                current += 1;
                if let Some(n) = list.get(current) {
                    set_grid(w, n);
                }
            },
        );
        at = current;
        start = end;
    }
    let mut ends = |w: &mut Word, from: usize, to: usize, at: usize| {
        let mut out = String::from(r#"<div class="rule"></div>"#);
        for i in from..to {
            let id = &w.used[1][i];
            if let Some(n) = w.notes[1].get(id).cloned() {
                w.inside = Some((1, i + 1));
                let p = Place {
                    width: width(at),
                    ..Place::default()
                };
                out.push_str(&w.inner(&n, &p, &look(&end_rels), &mut kit));
            }
        }
        w.inside = None;
        out
    };
    for (a, b, at) in held {
        let out = ends(&mut w, a, b, at);
        done = done.replacen(&format!("<!--{a} {b} {at}-->"), &out, 1);
    }
    // 别的尾注放在最后。
    let last = w.used[1].len();
    if noted < last {
        let out = ends(&mut w, noted, last, at);
        if let Some(i) = done.rfind("</template>") {
            done.insert_str(i, &out);
        } else {
            flow.out.push_str(&out);
        }
    }
    if !flow.out.is_empty() || current == 0 {
        done.push_str(&wrap(&w, &mut flow, current, list.last().unwrap_or(&body)));
    }
    let mut i = 0;
    while i < w.used[0].len() {
        let id = w.used[0][i].clone();
        i += 1;
        let n = w.notes[0].get(&id).cloned().unwrap_or_default();
        w.inside = Some((0, i));
        let p = Place {
            width: width(0),
            ..Place::default()
        };
        let s = w.inner(&n, &p, &look(&foot_rels), &mut kit);
        w.foot.push(s);
    }
    for n in &w.foot {
        let _ = write!(html, r#"<template class="note">{n}</template>"#);
    }
    if let Some(b) = doc
        .kid("background")
        .filter(|_| settings.on("displayBackgroundShape") == Some(true))
    {
        if let Some(c) = color_of(b, "color", &here) {
            let _ = write!(html, r#"<style>.page{{background:{}}}</style>"#, c.css());
        }
        // 图片、纹理、渐变铺满整张纸。
        let [pw, ph, ..] = w.paper;
        let fill = b
            .kid("background")
            .filter(|v| v.kid("fill").is_some_and(|f| f.at("type").is_some()))
            .and_then(|v| look(&rels).fill(&vml::properties(v, None, (pw, ph), None)?, &mut kit))
            .filter(|f| !matches!(f, draw::Fill::Solid(_) | draw::Fill::None));
        if let Some(f) = fill {
            let q = draw::Place {
                w: pw,
                h: ph,
                ..draw::Place::default()
            };
            let whole = draw::outline(&El::default(), pw, ph);
            let paper = draw::paint(&whole, &q, &f, None, None, &mut kit);
            let _ = write!(html, r#"<template class="paper">{paper}</template>"#);
        }
    }
    html.push_str(&done);
    let open = settings
        .kid("compat")
        .and_then(|c| c.on("openDocument"))
        .unwrap_or(false);
    Some(Made {
        html,
        kit,
        size: (595.3, 841.9),
        pages: Vec::new(),
        flow: true,
        drawing: false,
        open,
        review: w.review,
    })
}

#[cfg(test)]
mod tests {
    use super::super::old::Parts;
    use super::*;

    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    /// 只有正文（和样式）的文档，转成的网页。
    fn page(body: &str, styles: &str) -> String {
        let mut p = Parts::default();
        p.link("", "officeDocument", "word/document.xml");
        p.put(
            "word/document.xml",
            format!(r#"<document xmlns="{W}"><body>{body}<sectPr/></body></document>"#),
        );
        p.link("word/document.xml", "styles", "word/styles.xml");
        p.put(
            "word/styles.xml",
            format!(r#"<styles xmlns="{W}">{styles}</styles>"#),
        );
        let made = convert(p.finish()).unwrap();
        format!("{}{}", made.kit.css(), made.html)
    }

    #[test]
    fn form_boxes_show_what_was_chosen() {
        let field = |kind: &str, data: &str| {
            format!(
                r#"<p><r><fldChar fldCharType="begin"><ffData>{data}</ffData></fldChar></r><r><instrText> {kind} </instrText></r><r><fldChar fldCharType="end"/></r></p>"#
            )
        };
        let h = page(
            &[
                field("FORMCHECKBOX", r#"<checkBox><checked/></checkBox>"#),
                field("FORMCHECKBOX", r#"<checkBox><default val="0"/></checkBox>"#),
                field(
                    "FORMDROPDOWN",
                    r#"<ddList><result val="1"/><listEntry val="甲"/><listEntry val="乙"/></ddList>"#,
                ),
            ]
            .concat(),
            "",
        );
        assert!(h.contains('☒') && h.contains('☐'), "{h}");
        assert!(h.contains(">乙<") && !h.contains('甲'), "{h}");
    }

    #[test]
    fn numbers_the_file_does_not_keep() {
        let f = |code: &str| {
            format!(
                r#"<r><fldChar fldCharType="begin"/></r><r><instrText> {code} </instrText></r><r><fldChar fldCharType="end"/></r>"#
            )
        };
        let h = page(
            &format!(
                r#"<p>{}{}{}</p><p>{}{}</p><p>{}</p>"#,
                f("AUTONUM"),
                f("LISTNUM"),
                f("LISTNUM \\l 2"),
                f("AUTONUM"),
                f("LISTNUM LegalDefault \\l 2"),
                f("PAGE \\* ROMAN"),
            ),
            "",
        );
        for w in [
            ">1.<",
            ">1)<",
            ">a)<",
            ">2.<",
            ">1.1.<",
            r#"data-n='["I","II""#,
        ] {
            assert!(h.contains(w), "{w}: {h}");
        }
    }

    #[test]
    fn bars_and_rows_that_differ() {
        let h = page(
            r#"<p><pPr><pBdr><bar val="single" sz="24" space="0" color="FF0000"/></pBdr><tabs><tab val="bar" pos="2000"/></tabs></pPr><r><t>字</t></r></p>
            <tbl><tblPr><tblBorders><top val="single" sz="4"/><insideV val="single" sz="4"/></tblBorders></tblPr><tblGrid><gridCol w="2000"/><gridCol w="2000"/></tblGrid>
            <tr><tblPrEx><tblBorders><top val="single" sz="16" color="00FF00"/><insideV val="nil"/></tblBorders></tblPrEx><tc><tcPr><tcMar><top w="200"/></tcMar></tcPr><p/></tc><tc><p/></tc></tr>
            <tr><tc><p/></tc><tc><p/></tc></tr></tbl>"#,
            "",
        );
        assert!(h.contains("border-inline-start:3pt solid #ff0000"), "{h}");
        assert!(h.contains("background-position:100pt 0"), "{h}");
        assert!(h.contains("2pt solid #00ff00"), "{h}");
        assert_eq!(h.matches("padding-block:10pt 0pt").count(), 1, "{h}");
    }

    /// 尾注放在每一节后面的，各节跟着自己的；只写在全文设置里的也算。
    #[test]
    fn endnotes_after_each_section() {
        let text = |pos: &str| {
            let mut p = Parts::default();
            p.link("", "officeDocument", "word/document.xml");
            let one = |n: u32, w: &str| {
                format!(r#"<p><r><t>{w}</t><endnoteReference id="{n}"/></r></p>"#)
            };
            p.put(
                "word/document.xml",
                format!(
                    r#"<document xmlns="{W}"><body>{}<p><pPr><sectPr/></pPr></p>{}<sectPr/></body></document>"#,
                    one(1, "甲"),
                    one(2, "乙")
                ),
            );
            for (name, body) in [
                (
                    "endnotes",
                    [(1, "丙"), (2, "丁")]
                        .map(|(n, w)| {
                            format!(r#"<endnote id="{n}"><p><r><t>{w}</t></r></p></endnote>"#)
                        })
                        .concat(),
                ),
                ("settings", format!("<endnotePr>{pos}</endnotePr>")),
            ] {
                let path = format!("word/{name}.xml");
                p.link("word/document.xml", name, &path);
                p.put(&path, format!(r#"<{name} xmlns="{W}">{body}</{name}>"#));
            }
            let h = convert(p.finish()).unwrap().html;
            assert!(!h.contains("<!--"), "{h}");
            let mut v = ["甲", "乙", "丙", "丁"].map(|w| (h.find(w).unwrap(), w));
            v.sort_unstable();
            v.map(|v| v.1).concat()
        };
        assert_eq!(text(r#"<pos val="sectEnd"/>"#), "甲丙乙丁");
        assert_eq!(text(""), "甲乙丙丁");
    }

    #[test]
    fn arabic_takes_its_own_size() {
        let h = page(
            r#"<p><pPr><bidi/></pPr><r><rPr><rtl/><sz val="20"/><szCs val="40"/><rFonts ascii="Arial" cs="Sakkal Majalla"/></rPr><t>مرحبا</t></r></p>"#,
            "",
        );
        assert!(h.contains("20pt") && h.contains("Sakkal Majalla"), "{h}");
    }

    #[test]
    fn words_squeezed_into_a_width() {
        let h = page(
            r#"<p><r><rPr><fitText val="1200" id="7"/></rPr><t>姓</t></r><r><rPr><fitText val="1200" id="7"/></rPr><t>名</t></r><r><t>：</t></r></p>"#,
            "",
        );
        assert_eq!(
            h.matches(r#"<span class="fw" data-w="60">"#).count(),
            1,
            "{h}"
        );
    }

    #[test]
    fn headers_quote_the_heading_of_their_page() {
        let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let mut p = Parts::default();
        p.link("", "officeDocument", "word/document.xml");
        let id = p.link("word/document.xml", "header", "word/header1.xml");
        p.put(
            "word/document.xml",
            format!(
                r#"<document xmlns="{W}" xmlns:r="{r}"><body><p><pPr><pStyle val="1"/></pPr><r><t>第一章</t></r></p><sectPr><headerReference type="default" r:id="{id}"/></sectPr></body></document>"#
            ),
        );
        p.put(
            "word/header1.xml",
            format!(
                r#"<hdr xmlns="{W}"><p><r><fldChar fldCharType="begin"/></r><r><instrText> STYLEREF "标题 1" \n \* MERGEFORMAT </instrText></r><r><fldChar fldCharType="separate"/></r><r><t>旧的</t></r><r><fldChar fldCharType="end"/></r></p></hdr>"#
            ),
        );
        p.link("word/document.xml", "styles", "word/styles.xml");
        p.put(
            "word/styles.xml",
            format!(
                r#"<styles xmlns="{W}"><style type="paragraph" styleId="1"><name val="heading 1"/></style></styles>"#
            ),
        );
        let h = convert(p.finish()).unwrap().html;
        assert!(
            h.contains(r#"<span class="sr" data-y='"1"' data-w="n""#),
            "{h}"
        );
        assert!(h.contains(r#"data-y='["1","第一章",""]'"#), "{h}");
    }
}
