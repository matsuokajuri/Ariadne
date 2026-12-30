//! OpenDocument（ODT、ODS、ODP，LibreOffice 的格式）：换成 Office 的零件，后面的排版和画图共用一套。
//!
//! 样式一级级继承，这里直接算出每段、每格最后的样子，写成直接的格式。

mod chart;
mod draw;
mod first;
mod formula;
mod sheet;
mod slides;
mod text;

pub(super) use draw::natural;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use specular_decode::DecodeError;

use super::link;
use super::old::Parts;
use super::xml::{El, Package, escape, number};

/// 一英寸、一厘米是多少点。
const CM: f64 = 72.0 / 2.54;
/// 一点是多少 EMU。
const EMU: f64 = 12700.0;

/// 正文里的自动样式，和 styles.xml（页眉、母版）里的自动样式：名字会重复，分开放。
const BODY: usize = 0;
const MASTER: usize = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Kind {
    #[default]
    Text,
    Sheet,
    Slides,
    Formula,
}

pub fn sniff(b: &[u8]) -> bool {
    let has = |n: usize, w: &[u8]| b[..b.len().min(n)].windows(w.len()).any(|x| x == w);
    if b.starts_with(b"PK") {
        return has(400, b"vnd.oasis.opendocument") || first::sniff(b) || declared(b).is_some();
    }
    has(1024, b"<office:document") && has(16384, b"names:tc:opendocument")
}

/// 重新打包过的：`mimetype` 被压缩了、不在最前面，或者没有了，要打开来看。
fn declared(b: &[u8]) -> Option<String> {
    // 文件目录在末尾。没有这一样东西的不必解开看。
    let tail = &b[b.len().saturating_sub(4 << 20)..];
    memchr::memmem::find(tail, b"content.xml")
        .or_else(|| memchr::memmem::find(tail, b"mimetype"))?;
    let pkg = Package::open(b.to_vec())?;
    let ours = |t: &String| t.contains("vnd.oasis.opendocument");
    pkg.text("mimetype").filter(ours).or_else(|| {
        let m = pkg.xml("META-INF/manifest.xml")?;
        let root = m
            .all("file-entry")
            .find(|e| e.at("full-path") == Some("/"))?;
        root.at("media-type").map(str::to_owned).filter(ours)
    })
}

const OPEN: &str = "<table:table-row";
const CLOSE: &str = "</table:table-row>";

/// 从 `at` 开始的这一行到哪里完；格子里的图表自带小表，行里会套着行。
fn row_end(text: &str, mut at: usize) -> Option<usize> {
    let mut depth = 1;
    loop {
        let close = at + text[at..].find(CLOSE)?;
        let mut from = at;
        while let Some(i) = text[from..close].find(OPEN).map(|i| from + i) {
            from = i + OPEN.len();
            let tag = from + text[from..].find('>')?;
            let row = !text[from..].starts_with(['s', '-']);
            depth += usize::from(row && !text[..tag].ends_with('/'));
        }
        depth -= 1;
        at = close + CLOSE.len();
        if depth == 0 {
            return Some(at);
        }
    }
}

/// 是不是表格。
pub fn is_sheet(b: &[u8]) -> bool {
    let head = &b[..b.len().min(400)];
    if b.starts_with(b"PK") {
        return head.windows(24).any(|w| w == b"opendocument.spreadsheet")
            || first::is_sheet(b)
            || !head.windows(12).any(|w| w == b"opendocument")
                && declared(b).is_some_and(|t| t.contains("opendocument.spreadsheet"));
    }
    // 不打包的，类型写在根元素里。
    b[..b.len().min(16384)]
        .windows(24)
        .any(|w| w == b"opendocument.spreadsheet")
}

pub fn convert(bytes: &[u8]) -> Result<Package, DecodeError> {
    let o = Odf::open(bytes)?;
    let kind = o.kind;
    let m = Maker::new(&o, kind);
    let made = match kind {
        Kind::Text | Kind::Formula => m.document(),
        Kind::Sheet => m.workbook(),
        Kind::Slides => m.show(),
    }
    .ok_or_else(broken)?;
    Ok(match &o.pkg {
        Some(old) => made.after(old),
        None => made,
    })
}

fn broken() -> DecodeError {
    DecodeError::Malformed("not an OpenDocument file".into())
}

type Table = HashMap<String, HashMap<String, El>>;

/// 只装着样式的模板没有正文：当成空白的一份。文件断在正文前面的不算。
fn empty(pkg: &Package) -> Option<String> {
    (!pkg.torn()).then_some(())?;
    pkg.text("styles.xml")?;
    let kind = pkg.text("mimetype")?;
    let kind = if kind.contains("spreadsheet") {
        "spreadsheet"
    } else if kind.contains("presentation") {
        "presentation"
    } else {
        "text"
    };
    Some(format!(
        "<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\">\
         <office:body><office:{kind}/></office:body></office:document-content>"
    ))
}

#[derive(Default)]
struct Odf {
    pkg: Option<Package>,
    kind: Kind,
    /// 微软的 Office 存的：有几处写法和 LibreOffice 的意思不一样。
    microsoft: bool,
    /// 不带单位的角度是十分之一度，不是度。
    tenths: bool,
    body: El,
    common: Table,
    auto: [Table; 2],
    masters: Vec<El>,
    /// 绘图文档，不是演示文稿。
    drawing: bool,
    /// 不显示的图层。
    hidden: Vec<String>,
    /// 字体的代号 → 真名。
    fonts: HashMap<String, String>,
    settings: El,
    /// 表格的行不放进树里，用到时一行一行读：原文、根元素的开头、每行在哪。
    raw: String,
    /// 根元素里声明的前缀：前缀、整句声明。
    head: Vec<(String, String)>,
    rows: Vec<Range<usize>>,
}

impl Odf {
    fn open(bytes: &[u8]) -> Result<Odf, DecodeError> {
        let mut o = Odf::default();
        if !bytes.starts_with(b"PK") {
            let text = String::from_utf8_lossy(bytes).into_owned();
            let root = o.tree(text, is_sheet(bytes)).ok_or_else(broken)?;
            o.learn(&root, BODY);
            o.auto[MASTER] = o.auto[BODY].clone();
            o.settings = root.kid("settings").cloned().unwrap_or_default();
            return o.sorted(&root).ok_or_else(broken);
        }
        let mut pkg = Package::open(bytes.to_vec()).ok_or_else(broken)?;
        if first::sniff(bytes) {
            first::renew(&mut pkg);
        }
        let root = pkg
            .text("content.xml")
            .or_else(|| empty(&pkg))
            .and_then(|t| o.tree(t, is_sheet(bytes)))
            .ok_or_else(broken)?;
        if let Some(s) = pkg.xml("styles.xml") {
            o.learn(&s, MASTER);
        }
        o.learn(&root, BODY);
        o.settings = pkg
            .xml("settings.xml")
            .and_then(|s| s.kid("settings").cloned())
            .unwrap_or_default();
        let by = pkg.xml("meta.xml").or_else(|| root.kid("meta").cloned());
        let by = by.and_then(|m| m.find("generator").map(|g| g.words()));
        let by = by.unwrap_or_default();
        o.microsoft = by.contains("Microsoft");
        // LibreOffice 7 以前和 OpenOffice.org 把角度写成十分之一度，又不带单位。
        let old = by.split_once("LibreOffice/").map_or_else(
            || by.contains("OpenOffice.org") || by.contains("StarOffice"),
            |(_, v)| v.starts_with(['3', '4', '5', '6']),
        );
        o.tenths = old;
        o.pkg = Some(pkg);
        o.sorted(&root).ok_or_else(broken)
    }

    /// 正文是哪一种。
    fn sorted(mut self, root: &El) -> Option<Odf> {
        if root.is("math") {
            self.kind = Kind::Formula;
            self.body = root.clone();
            return Some(self);
        }
        let body = root.kid("body")?;
        let (kind, e) = body.kids.iter().find_map(|k| {
            let kind = match &*k.name {
                "text" => Kind::Text,
                "spreadsheet" => Kind::Sheet,
                "presentation" | "drawing" => Kind::Slides,
                _ => return None,
            };
            Some((kind, k.clone()))
        })?;
        self.drawing = e.is("drawing");
        (self.kind, self.body) = (kind, e);
        Some(self)
    }

    /// 大表格有几百万个格子，建成树太费内存：把行抠出来，树里只留一个位置。
    fn tree(&mut self, text: String, sheet: bool) -> Option<El> {
        if !sheet {
            return super::xml::parse(&text);
        }
        let mut shell = String::with_capacity(text.len() / 8);
        let mut at = 0;
        while let Some(i) = text[at..].find(OPEN).map(|i| at + i) {
            let after = text.as_bytes().get(i + OPEN.len()).copied().unwrap_or(b'>');
            if !matches!(after, b' ' | b'>' | b'/' | b'\n' | b'\r' | b'\t') {
                // `table-row-group` 之类的。
                shell.push_str(&text[at..i + OPEN.len()]);
                at = i + OPEN.len();
                continue;
            }
            let tag = i + text[i..].find('>')? + 1;
            let end = if text[..tag].ends_with("/>") {
                tag
            } else {
                row_end(&text, tag)?
            };
            shell.push_str(&text[at..i]);
            shell.push_str(&format!(
                "<table:table-row table:n=\"{}\"/>",
                self.rows.len()
            ));
            self.rows.push(i..end);
            at = end;
        }
        shell.push_str(&text[at..]);
        let start = text.find("<office:document")?;
        let head = &text[start..start + text[start..].find('>')?];
        self.head = head
            .split("xmlns:")
            .skip(1)
            .filter_map(|d| {
                let (name, rest) = d.split_once('=')?;
                let mark = rest.chars().next()?;
                let uri = rest[mark.len_utf8()..].split(mark).next()?;
                Some((
                    name.trim().to_owned(),
                    format!(" xmlns:{}={mark}{uri}{mark}", name.trim()),
                ))
            })
            .collect();
        let root = super::xml::parse(&shell);
        self.raw = text;
        root
    }

    /// 第 `n` 行，读成一棵小树。
    fn row(&self, n: usize) -> Option<El> {
        let raw = self.raw.get(self.rows.get(n)?.clone())?;
        // 声明有四五十句，一行里用到的没几个；几十万行都带上全部，时间全花在这上面。
        let mut used = vec![false; self.head.len()];
        for (i, _) in raw.match_indices(':') {
            let from = raw.as_bytes()[..i]
                .iter()
                .rposition(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
                .map_or(0, |p| p + 1);
            if let Some(k) = self.head.iter().position(|h| h.0 == raw[from..i]) {
                used[k] = true;
            }
        }
        let mut text = String::with_capacity(raw.len() + 1024);
        text.push_str("<x");
        for (h, _) in self.head.iter().zip(&used).filter(|h| *h.1) {
            text.push_str(&h.1);
        }
        text.push('>');
        text.push_str(raw);
        text.push_str("</x>");
        super::xml::parse(&text)?.kids.first().cloned()
    }

    fn learn(&mut self, root: &El, scope: usize) {
        for f in root
            .kid("font-face-decls")
            .iter()
            .flat_map(|d| d.all("font-face"))
        {
            if let (Some(n), Some(v)) = (f.at("name"), f.at("font-family")) {
                self.fonts.insert(n.to_owned(), first_font(v));
            }
        }
        for (part, common) in [("styles", true), ("automatic-styles", false)] {
            let table = if common {
                &mut self.common
            } else {
                &mut self.auto[scope]
            };
            let mut put = |family: &str, name: &str, e: &El| {
                table
                    .entry(family.to_owned())
                    .or_default()
                    .insert(name.to_owned(), e.clone());
            };
            for s in root.kid(part).iter().flat_map(|p| &p.kids) {
                let name = s.at("name").unwrap_or("");
                match &*s.name {
                    "style" => put(s.at("family").unwrap_or(""), name, s),
                    "default-style" => put(s.at("family").unwrap_or(""), "", s),
                    "list-style" => put("list", name, s),
                    "outline-style" => {
                        put("list", name, s);
                        put("list", OUTLINE, s);
                    }
                    "page-layout" => put("page", name, s),
                    "notes-configuration" => put("notes", s.at("note-class").unwrap_or(""), s),
                    n if n.ends_with("-style") => put("data", name, s),
                    n => put(n, name, s),
                }
            }
        }
        let layers = root.down("master-styles/layer-set");
        self.hidden.extend(
            layers
                .iter()
                .flat_map(|s| s.all("layer"))
                // 只打印的，屏幕上也不显示。
                .filter(|l| matches!(l.at("display"), Some("none" | "printer")))
                .filter_map(|l| l.at("name").map(str::to_owned)),
        );
        self.masters.extend(
            root.kid("master-styles")
                .iter()
                .flat_map(|m| m.all("master-page"))
                .cloned(),
        );
    }

    fn style(&self, scope: usize, family: &str, name: &str) -> Option<&El> {
        self.auto[scope]
            .get(family)
            .and_then(|f| f.get(name))
            .or_else(|| self.common.get(family)?.get(name))
    }

    /// 样式和它一级级的上级，近的在前，不含默认样式。
    fn chain(&self, scope: usize, family: &str, name: &str) -> Vec<El> {
        let mut out: Vec<El> = Vec::new();
        let mut name = name.to_owned();
        while !name.is_empty() && out.len() < 40 {
            let Some(s) = self.style(scope, family, &name) else {
                break;
            };
            out.push(s.clone());
            name = s.at("parent-style-name").unwrap_or("").to_owned();
        }
        out
    }

    fn defaults(&self, family: &str) -> Option<El> {
        self.common.get(family)?.get("").cloned()
    }

    /// 形状的样式：演示文稿里的和别处的分属两类。
    fn shape_chain(&self, scope: usize, name: &str) -> Vec<El> {
        let v = self.chain(scope, "graphic", name);
        if v.is_empty() {
            self.chain(scope, "presentation", name)
        } else {
            v
        }
    }

    fn master(&self, name: &str) -> Option<&El> {
        self.masters.iter().find(|m| m.at("name") == Some(name))
    }

    /// 设置里的一项。
    fn setting(&self, name: &str) -> Option<String> {
        let mut v = Vec::new();
        self.settings.find_all("config-item", &mut v);
        v.into_iter()
            .find(|i| i.at("name") == Some(name))
            .map(|i| i.words())
    }
}

/// 大纲编号的样式，名字各个软件不一样。
const OUTLINE: &str = "\u{1}outline";

fn first_font(v: &str) -> String {
    let v = v.trim();
    let v = match v.chars().next() {
        Some(q @ ('\'' | '"')) => v[1..].split(q).next().unwrap_or(""),
        _ => v.split([',', ';']).next().unwrap_or(""),
    };
    v.trim().to_owned()
}

/// 几级样式里同一类属性，近的在前。
#[derive(Clone, Default)]
struct Props(Vec<El>);

impl Props {
    fn of(chain: &[El], kind: &str) -> Props {
        Props(chain.iter().filter_map(|s| s.kid(kind)).cloned().collect())
    }

    fn at(&self, name: &str) -> Option<&str> {
        self.0.iter().find_map(|e| e.at(name))
    }

    fn len(&self, name: &str) -> Option<f64> {
        self.at(name).and_then(length)
    }

    fn on(&self, name: &str) -> bool {
        self.at(name) == Some("true")
    }

    /// 某一边的值：`margin-left`，没有就看 `margin`；同一级里具体的优先。
    fn side(&self, name: &str, side: &str) -> Option<&str> {
        let one = format!("{name}-{side}");
        self.0
            .iter()
            .find_map(|e| e.at(&one).or_else(|| e.at(name)))
    }

    fn kid(&self, name: &str) -> Option<&El> {
        self.0.iter().find_map(|e| e.kid(name))
    }
}

/// `1.2cm` → 点。百分数不是长度。
fn length(s: &str) -> Option<f64> {
    let s = s.trim();
    let n = s
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(s.len());
    // `1em` 的 e 会被当成数字的一部分。
    let (v, unit) = s.split_at(n);
    let (v, unit) = if v.ends_with(['e', 'E']) {
        (&v[..v.len() - 1], "em")
    } else {
        (v, unit)
    };
    let k = match unit.trim() {
        "pt" => 1.0,
        "cm" => CM,
        "mm" => CM / 10.0,
        "in" | "inch" => 72.0,
        "pc" => 12.0,
        "px" => 0.75,
        "" => return number(v).filter(|v| *v == 0.0),
        _ => return None,
    };
    // 坏了的文件里会有几百公里长的边框。
    Some((number(v)? * k).clamp(-200_000.0, 200_000.0))
}

fn percent(s: &str) -> Option<f64> {
    number(s.trim().strip_suffix('%')?).map(|v| v / 100.0)
}

/// `#4472c4` → `4472C4`；透明的没有颜色。
fn ink(s: &str) -> Option<String> {
    let h = s.trim().strip_prefix('#')?;
    (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| h.to_ascii_uppercase())
}

fn twips(v: f64) -> i64 {
    (v * 20.0).round() as i64
}

fn emu(v: f64) -> i64 {
    (v * EMU).round() as i64
}

/// 边框 `0.5pt solid #000000`：粗细、线型、颜色；没有边框是 `None`。
fn border(s: &str) -> Option<(f64, &str, String)> {
    let (mut w, mut kind, mut color) = (0.75, "", "000000".to_owned());
    for p in s.split_whitespace() {
        if let Some(v) = length(p) {
            w = v;
        } else if let Some(c) = ink(p) {
            color = c;
        } else {
            match p {
                "thin" => w = 0.5,
                "medium" => w = 1.5,
                "thick" => w = 2.5,
                k => kind = k,
            }
        }
    }
    (!matches!(kind, "" | "none" | "hidden") && w > 0.0).then_some((w, kind, color))
}

/// 一段字最后的样子。
#[derive(Clone, Debug)]
struct Face {
    latin: String,
    ea: String,
    size: f64,
    bold: bool,
    italic: bool,
    color: Option<String>,
    back: Option<String>,
    under: Option<(String, Option<String>)>,
    strike: bool,
    /// 抬高多少（占字号的比例），缩到多小。
    up: f64,
    shrink: f64,
    caps: bool,
    small: bool,
    space: f64,
    lang: String,
    hidden: bool,
    outline: bool,
    /// 字宽（百分比）、着重号、字的边框：只有文字文档用。
    wide: f64,
    mark: Option<&'static str>,
    edge: Option<(f64, String)>,
    /// 只有一个标签的效果：双删除线、阳文、阴文、阴影。
    tags: Vec<&'static str>,
    /// 双行合一、转了方向的字：`eastAsianLayout` 的属性。
    lay: String,
    /// 阿拉伯文这些复杂文种的字体、大小、粗、斜。
    complex: (String, Option<f64>, Option<bool>, Option<bool>),
}

impl Odf {
    /// 字的样子。`east` 用中日韩文字的那一套大小和粗细。
    fn face(&self, p: &Props, east: bool, size: f64) -> Face {
        let font = |real: &str, coded: &str| {
            p.0.iter()
                .find_map(|e| match (e.at(real), e.at(coded)) {
                    // 微软的 Office 把“主题字体”的代号也写了进来，ODF 里没有主题可查。
                    (Some(v), _) if v.starts_with("+m") => None,
                    (Some(v), _) => Some(first_font(v)),
                    (None, Some(n)) => {
                        Some(self.fonts.get(n).cloned().unwrap_or_else(|| n.to_owned()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    if p.at(real).is_some() && real == "font-family" {
                        "Calibri".into()
                    } else {
                        String::new()
                    }
                })
        };
        let pick = |a: &'static str, b: &'static str| {
            if east {
                p.at(b).or_else(|| p.at(a))
            } else {
                p.at(a)
            }
        };
        let measure = |n: &str| {
            let mut k = 1.0;
            for v in p.0.iter().filter_map(|e| e.at(n)) {
                if let Some(v) = length(v) {
                    return Some(v * k);
                }
                k *= percent(v).unwrap_or(1.0);
            }
            None.or((k != 1.0).then_some(size * k))
        };
        let size = if east {
            measure("font-size-asian").or_else(|| measure("font-size"))
        } else {
            measure("font-size")
        }
        .unwrap_or(size);
        let heavy = |v: &str| v == "bold" || number(v).is_some_and(|n| n >= 600.0);
        let color =
            p.0.iter()
                .find_map(|e| match (e.at("color"), e.at("use-window-font-color")) {
                    (_, Some("true")) => Some(None),
                    (Some(c), _) => Some(ink(c)),
                    _ => None,
                });
        let style = p
            .at("text-underline-style")
            .or_else(|| p.at("text-underline"))
            .unwrap_or("none");
        let under = (style != "none").then(|| {
            let kind = match (
                style,
                p.at("text-underline-type"),
                p.at("text-underline-width"),
            ) {
                (_, Some("double"), _) | ("double", ..) => "double",
                ("dotted", ..) => "dotted",
                ("dash", ..) => "dash",
                ("long-dash", ..) => "dashLong",
                ("dot-dash", ..) => "dotDash",
                ("dot-dot-dash", ..) => "dotDotDash",
                ("wave", ..) => "wave",
                (_, _, Some("bold" | "thick")) => "thick",
                _ if p.at("text-underline-mode") == Some("skip-white-space") => "words",
                _ => "single",
            };
            (kind.to_owned(), p.at("text-underline-color").and_then(ink))
        });
        let struck = p
            .at("text-line-through-style")
            .or_else(|| p.at("text-crossing-out"))
            .is_some_and(|s| s != "none")
            || p.at("text-line-through-type").is_some_and(|s| s != "none");
        let mut tags = Vec::new();
        if struck && p.at("text-line-through-type") == Some("double") {
            tags.push("dstrike");
        }
        match p.at("font-relief") {
            Some("embossed") => tags.push("emboss"),
            Some("engraved") => tags.push("imprint"),
            _ => {}
        }
        if p.at("text-shadow").is_some_and(|s| s != "none") {
            tags.push("shadow");
        }
        let lay = match (p.at("text-combine"), p.at("text-rotation-angle")) {
            (Some("lines" | "letters"), _) => {
                let kind = match p
                    .at("text-combine-start-char")
                    .and_then(|c| c.chars().next())
                {
                    Some('(' | '（') => "round",
                    Some('[' | '［' | '〔') => "square",
                    Some('<' | '〈' | '＜') => "angle",
                    Some('{' | '｛') => "curly",
                    _ => "none",
                };
                format!(" combine=\"1\" combineBrackets=\"{kind}\"")
            }
            (_, Some("90" | "270")) => {
                let fit = p.at("text-rotation-scale") == Some("line-height");
                format!(" vert=\"1\" vertCompress=\"{}\"", u8::from(fit))
            }
            _ => String::new(),
        };
        let (mut up, mut shrink) = (0.0, 1.0);
        if let Some(v) = p.at("text-position") {
            let mut v = v.split_whitespace();
            up = match v.next() {
                Some("super") => 0.33,
                Some("sub") => -0.33,
                Some(k) => percent(k).unwrap_or(0.0),
                None => 0.0,
            };
            shrink = v
                .next()
                .and_then(percent)
                .unwrap_or(if up == 0.0 { 1.0 } else { 0.58 });
        }
        let lang = |l: &str, c: &str| {
            let (l, c) = (p.at(l).unwrap_or("none"), p.at(c).unwrap_or("none"));
            match (l, c) {
                ("none", _) => String::new(),
                (l, "none") => l.to_owned(),
                (l, c) => format!("{l}-{c}"),
            }
        };
        let latin = font("font-family", "font-name");
        Face {
            ea: Some(font("font-family-asian", "font-name-asian"))
                .filter(|f| !f.is_empty())
                .unwrap_or_else(|| latin.clone()),
            latin,
            size,
            bold: pick("font-weight", "font-weight-asian").is_some_and(heavy),
            italic: pick("font-style", "font-style-asian")
                .is_some_and(|s| s == "italic" || s == "oblique"),
            color: color.flatten(),
            back: p.at("background-color").and_then(ink),
            under,
            strike: struck && !tags.contains(&"dstrike"),
            tags,
            lay,
            complex: (
                font("font-family-complex", "font-name-complex"),
                measure("font-size-complex"),
                p.at("font-weight-complex").map(heavy),
                p.at("font-style-complex")
                    .map(|s| s == "italic" || s == "oblique"),
            ),
            up,
            shrink,
            caps: p.at("text-transform") == Some("uppercase"),
            small: p.at("font-variant") == Some("small-caps"),
            space: p.len("letter-spacing").unwrap_or(0.0),
            lang: lang("language-asian", "country-asian"),
            hidden: p.at("display") == Some("none"),
            outline: p.on("text-outline"),
            wide: p.at("text-scale").and_then(percent).unwrap_or(1.0),
            mark: p
                .at("text-emphasize")
                .filter(|m| !m.starts_with("none"))
                .map(|m| {
                    match (
                        m.contains("below"),
                        m.contains("circle"),
                        m.contains("accent"),
                    ) {
                        (_, _, true) => "comma",
                        (_, true, _) => "circle",
                        (true, ..) => "underDot",
                        // 写明了在上面的，不按语言猜。
                        _ if m.contains("above") => "overDot",
                        _ => "dot",
                    }
                }),
            edge: p.at("border").and_then(border).map(|b| (b.0, b.2)),
        }
    }
}

impl Face {
    fn word(&self) -> String {
        let mut o = format!(
            "<rPr><rFonts ascii=\"{0}\" hAnsi=\"{0}\" eastAsia=\"{1}\" cs=\"{4}\"/><b val=\"{2}\"/><i val=\"{3}\"/>",
            escape(&self.latin),
            escape(&self.ea),
            u8::from(self.bold),
            u8::from(self.italic),
            escape(if self.complex.0.is_empty() {
                &self.latin
            } else {
                &self.complex.0
            })
        );
        o.push_str(&format!(
            "<bCs val=\"{}\"/><iCs val=\"{}\"/><szCs val=\"{}\"/>",
            u8::from(self.complex.2.unwrap_or(self.bold)),
            u8::from(self.complex.3.unwrap_or(self.italic)),
            self.complex.1.unwrap_or(self.size) * 2.0
        ));
        for t in &self.tags {
            o.push_str(&format!("<{t}/>"));
        }
        if !self.lay.is_empty() {
            o.push_str(&format!("<eastAsianLayout{}/>", self.lay));
        }
        let mut size = self.size;
        if self.up != 0.0 {
            // 常见的上下标交给排版那边，奇怪的比例自己算。
            if (self.shrink - 0.62).abs() < 0.08 && self.up.abs() > 0.05 {
                o.push_str(&format!(
                    "<vertAlign val=\"{}\"/>",
                    if self.up > 0.0 {
                        "superscript"
                    } else {
                        "subscript"
                    }
                ));
            } else {
                o.push_str(&format!(
                    "<position val=\"{}\"/>",
                    (self.up * size * 2.0).round()
                ));
                size *= self.shrink;
            }
        }
        o.push_str(&format!(
            "<sz val=\"{}\"/>",
            (size * 2.0 * 100.0).round() / 100.0
        ));
        if let Some(c) = &self.color {
            o.push_str(&format!("<color val=\"{c}\"/>"));
        }
        if let Some(c) = &self.back {
            o.push_str(&format!("<shd val=\"clear\" fill=\"{c}\"/>"));
        }
        if let Some((k, c)) = &self.under {
            o.push_str(&format!(
                "<u val=\"{k}\"{}/>",
                c.as_ref()
                    .map(|c| format!(" color=\"{c}\""))
                    .unwrap_or_default()
            ));
        }
        for (on, tag) in [
            (self.strike, "strike"),
            (self.caps, "caps"),
            (self.small, "smallCaps"),
            (self.hidden, "vanish"),
            (self.outline, "outline"),
        ] {
            if on {
                o.push_str(&format!("<{tag}/>"));
            }
        }
        if (self.wide - 1.0).abs() > 0.01 {
            o.push_str(&format!("<w val=\"{}\"/>", (self.wide * 100.0).round()));
        }
        if let Some(m) = self.mark {
            o.push_str(&format!("<em val=\"{m}\"/>"));
        }
        if let Some((w, c)) = &self.edge {
            o.push_str(&format!(
                "<bdr val=\"single\" sz=\"{}\" color=\"{c}\"/>",
                (w * 8.0).round().max(1.0)
            ));
        }
        if self.space != 0.0 {
            o.push_str(&format!("<spacing val=\"{}\"/>", twips(self.space)));
        }
        if !self.lang.is_empty() {
            o.push_str(&format!("<lang eastAsia=\"{}\"/>", escape(&self.lang)));
        }
        o.push_str("</rPr>");
        o
    }

    /// 图形和幻灯片里的写法。`tag` 是 `rPr` 或 `endParaRPr`。
    fn slide(&self, tag: &str) -> String {
        let mut o = format!(
            "<{tag} sz=\"{}\" b=\"{}\" i=\"{}\" lang=\"{}\"",
            (self.size * 100.0).round(),
            u8::from(self.bold),
            u8::from(self.italic),
            escape(&self.lang)
        );
        if let Some((k, _)) = &self.under {
            let k = match k.as_str() {
                "double" => "dbl",
                "dotted" => "dotted",
                "wave" => "wavy",
                "thick" => "heavy",
                "single" => "sng",
                _ => "dash",
            };
            o.push_str(&format!(" u=\"{k}\""));
        }
        if self.strike {
            o.push_str(" strike=\"sngStrike\"");
        }
        if self.up != 0.0 {
            o.push_str(&format!(" baseline=\"{}\"", (self.up * 100_000.0).round()));
        }
        if self.caps {
            o.push_str(" cap=\"all\"");
        } else if self.small {
            o.push_str(" cap=\"small\"");
        }
        if self.space != 0.0 {
            o.push_str(&format!(" spc=\"{}\"", (self.space * 100.0).round()));
        }
        o.push_str(&format!(
            "><solidFill><srgbClr val=\"{}\"/></solidFill>",
            self.color.as_deref().unwrap_or("000000")
        ));
        if let Some(c) = &self.back {
            o.push_str(&format!("<highlight><srgbClr val=\"{c}\"/></highlight>"));
        }
        for (k, f) in [("latin", &self.latin), ("ea", &self.ea)] {
            if !f.is_empty() {
                o.push_str(&format!("<{k} typeface=\"{}\"/>", escape(f)));
            }
        }
        o.push_str(&format!("</{tag}>"));
        o
    }
}

/// 正在写的零件。
struct Maker<'a> {
    o: &'a Odf,
    kind: Kind,
    parts: Parts,
    /// 现在写的是哪个零件：图片的编号跟着它走。
    part: String,
    scope: usize,
    /// 正在写的形状左右、上下翻过来没有：渐变不跟着翻，要先反着写。
    mirror: (bool, bool),
    /// 图片原来的路径 → 零件的路径。
    media: HashMap<String, Option<String>>,
    count: u32,
    text: text::State,
    slides: slides::State,
}

impl<'a> Maker<'a> {
    fn new(o: &'a Odf, kind: Kind) -> Maker<'a> {
        Maker {
            o,
            kind,
            parts: Parts::default(),
            part: String::new(),
            scope: BODY,
            mirror: (false, false),
            media: HashMap::new(),
            count: 0,
            text: text::State::default(),
            slides: slides::State::default(),
        }
    }

    fn next(&mut self) -> u32 {
        self.count += 1;
        self.count
    }

    /// 图片：`href` 指着的，或者直接写在里面的。
    fn picture(&mut self, e: &El) -> Option<String> {
        let path = match e.at("href").filter(|h| !h.is_empty()) {
            Some(h) => {
                let h = h.trim_start_matches("./");
                match self.media.get(h) {
                    Some(p) => p.clone(),
                    None => {
                        let bytes = self.o.pkg.as_ref().and_then(|p| p.read(h));
                        let p = bytes.map(|b| self.store(b));
                        self.media.insert(h.to_owned(), p.clone());
                        p
                    }
                }?
            }
            None => {
                use base64::Engine;
                let t: String = e.kid("binary-data")?.words().split_whitespace().collect();
                let b = base64::engine::general_purpose::STANDARD.decode(t).ok()?;
                self.store(b)
            }
        };
        Some(self.parts.link(&self.part, "image", &path))
    }

    /// 图片原来有多大（点）。
    fn natural(&self, e: &El) -> Option<(f64, f64)> {
        let b = match e.at("href").filter(|h| !h.is_empty()) {
            Some(h) => self.o.pkg.as_ref()?.read(h.trim_start_matches("./"))?,
            None => {
                use base64::Engine;
                let t: String = e.kid("binary-data")?.words().split_whitespace().collect();
                base64::engine::general_purpose::STANDARD.decode(t).ok()?
            }
        };
        draw::natural(&b)
    }

    fn store(&mut self, b: Vec<u8>) -> String {
        let p = format!("media/image{}", self.next());
        self.parts.put(&p, b);
        p
    }

    /// 嵌着的对象：公式或者图表的正文，和它自己的样式。
    fn object(&self, e: &El) -> Option<(El, Option<El>)> {
        if let Some(k) = e.kids.iter().find(|k| k.is("math") || k.is("document")) {
            return Some((k.clone(), None));
        }
        let h = e.at("href")?.trim_start_matches("./").trim_end_matches('/');
        let pkg = self.o.pkg.as_ref()?;
        Some((
            pkg.xml(&format!("{h}/content.xml"))?,
            pkg.xml(&format!("{h}/styles.xml")),
        ))
    }
}

// ---- 一段里的字 ----

/// 走在一段里：身上的样式，一层套一层，近的在前。
#[derive(Clone, Default)]
struct Walk {
    props: Props,
    /// 样式的名字串起来，认得见过的样子。
    key: String,
    /// 前面刚好是空白：再来的空白不要了。
    blank: bool,
    /// 连着的空格都要（表格的格子里）。
    raw: bool,
    /// 点一下去哪。
    link: Option<Arc<str>>,
}

/// 段落里不显示的东西。
fn is_mark(n: &str) -> bool {
    matches!(
        n,
        "annotation"
            | "annotation-end"
            | "change"
            | "change-start"
            | "change-end"
            | "soft-page-break"
            | "script"
            | "forms"
            | "desc"
    ) || n.starts_with("bookmark") && !n.ends_with("ref")
        || n.starts_with("reference-mark")
        || n.contains("index-mark")
        || n.starts_with("toc-mark")
}

/// 一条批注：谁、什么时候、说了什么。
fn said(e: &El) -> (String, String, String) {
    fn line(e: &El, out: &mut String) {
        out.push_str(&e.text);
        for k in &e.kids {
            match &*k.name {
                "s" => out.push(' '),
                "tab" => out.push('\t'),
                "line-break" => out.push('\n'),
                _ => line(k, out),
            }
        }
    }
    fn lines(e: &El, out: &mut Vec<String>) {
        for k in &e.kids {
            match &*k.name {
                "p" | "h" => {
                    let mut s = String::new();
                    line(k, &mut s);
                    out.push(s);
                }
                "creator" | "date" | "creator-initials" | "change-info" => {}
                _ => lines(k, out),
            }
        }
    }
    let get = |n: &str| e.find(n).map(|c| c.words().trim().to_owned());
    let mut v = Vec::new();
    lines(e, &mut v);
    (
        get("creator").unwrap_or_default(),
        get("date").unwrap_or_default(),
        v.join("\n"),
    )
}

/// 谁来接这段里的东西。
trait Sink {
    fn text(&mut self, w: &Walk, s: &str);
    /// 其他的东西：换行、制表、域、图、脚注……
    fn thing(&mut self, w: &Walk, e: &El);
    /// 批注和修订的头尾。
    fn review(&mut self, _: &Walk, _: &El) {}
}

impl Odf {
    fn inline(&self, scope: usize, e: &El, w: &mut Walk, out: &mut dyn Sink) {
        if !e.text.is_empty() {
            put(&e.text, w, out);
        }
        for k in &e.kids {
            match &*k.name {
                "" => put(&k.text, w, out),
                "span" | "a" => {
                    let mut inner = w.clone();
                    let name = k.at("style-name").unwrap_or("");
                    let mut v = Props::of(&self.chain(scope, "text", name), "text-properties").0;
                    v.append(&mut inner.props.0);
                    inner.props.0 = v;
                    inner.key = format!("{}|{name}", inner.key);
                    if k.is("a") {
                        inner.link = k.at("href").and_then(link::odf).map(Into::into);
                    }
                    self.inline(scope, k, &mut inner, out);
                    w.blank = inner.blank;
                }
                "s" => {
                    let n = k.num("c").unwrap_or(1.0).clamp(1.0, 2000.0) as usize;
                    out.text(w, &" ".repeat(n));
                    w.blank = false;
                }
                "hidden-text" | "hidden-paragraph" if k.at("is-hidden") == Some("true") => {}
                "bookmark" | "bookmark-start" => out.thing(w, k),
                // 交叉引用：点了跳到书签那里。
                "bookmark-ref" => {
                    let mut inner = w.clone();
                    if let Some(n) = k.at("ref-name").filter(|_| w.link.is_none()) {
                        inner.link = link::odf(&format!("#{n}")).map(Into::into);
                    }
                    self.inline(scope, k, &mut inner, out);
                    w.blank = inner.blank;
                }
                "annotation" | "annotation-end" | "change" | "change-start" | "change-end" => {
                    out.review(w, k);
                }
                n if is_mark(n) => {}
                "tab" | "line-break" | "page-number" | "page-count" | "note" | "frame" | "ruby"
                | "g" | "control" | "header" | "footer" | "date-time" => {
                    out.thing(w, k);
                    w.blank = k.is("line-break");
                }
                n if draw::is_shape(n) => out.thing(w, k),
                _ => self.inline(scope, k, w, out),
            }
        }
    }
}

/// 连着的空白只算一个空格，开头的不算。
fn put(s: &str, w: &mut Walk, out: &mut dyn Sink) {
    // LibreOffice 的表格把行首的空格照原样写着。
    if w.raw && !s.contains(['\n', '\r']) {
        w.blank = s.ends_with(' ');
        if !s.is_empty() {
            out.text(w, s);
        }
        return;
    }
    let mut t = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r') {
            if !w.blank {
                t.push(' ');
            }
            w.blank = true;
        } else {
            t.push(c);
            w.blank = false;
        }
    }
    if !t.is_empty() {
        out.text(w, &t);
    }
}

#[cfg(test)]
mod tests;
