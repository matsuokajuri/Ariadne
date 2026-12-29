//! XML 写的 .hwpx：和 Word 一样是一个压缩包，正文一节一个文件。

use std::collections::HashMap;

use specular_decode::DecodeError;

use super::super::xml::{El, Package};
use super::five::{cut, hatch, quarter, target};
use super::{
    Bin, Bit, Bullet, Cell, CharLook, Columns, Count, Counted, Doc, Edge, Form, Frame, Image,
    Level, Line, Listed, NoteLook, Object, Page, PageNumber, Paint, Para, ParaLook, Pen, Rgb,
    Shape, Spot, Step, Table, Tabs, Thing, Way, What, Words, counting, smooth,
};

/// 表格套表格最多几层。
const DEEPEST: usize = 40;

pub fn sniff(b: &[u8]) -> bool {
    let has = |b: &[u8], w: &[u8]| memchr::memmem::find(b, w).is_some();
    b.starts_with(b"PK")
        && (has(&b[..b.len().min(400)], b"application/hwp+zip")
            || has(
                &b[b.len().saturating_sub(1 << 16)..],
                b"Contents/content.hpf",
            ))
}

pub fn read(b: &[u8]) -> Result<Doc, DecodeError> {
    let broken = || DecodeError::Malformed("not a Hangul document".into());
    let pkg = Package::open(b.to_vec()).ok_or_else(broken)?;
    let list = pkg.xml("Contents/content.hpf");
    let mut r = Reader {
        pkg: &pkg,
        doc: Doc::default(),
        bins: HashMap::new(),
        deep: 0,
        masters: HashMap::new(),
        change: None,
    };
    let mut texts: Vec<String> = Vec::new();
    if let Some(l) = &list {
        let mut items = Vec::new();
        l.find_all("item", &mut items);
        let href: HashMap<&str, &str> = items
            .iter()
            .filter_map(|i| Some((i.at("id")?, i.at("href")?)))
            .collect();
        for i in &items {
            let (Some(id), Some(at)) = (i.at("id"), i.at("href")) else {
                continue;
            };
            if i.at("media-type").is_some_and(|m| m.contains("xml")) {
                continue;
            }
            let outside = i.flag("isEmbeded") == Some(false);
            let data = r.file(at).unwrap_or_default();
            r.bins.insert(id.to_owned(), r.doc.bins.len());
            r.doc.bins.push(Bin {
                link: (outside && data.is_empty()).then(|| at.to_owned()),
                data,
            });
        }
        let mut order = Vec::new();
        l.find_all("itemref", &mut order);
        texts = order
            .iter()
            .filter_map(|o| href.get(o.at("idref")?))
            .filter(|h| h.contains("section"))
            .map(|h| (*h).to_owned())
            .collect();
    }
    if texts.is_empty() {
        texts = (0..)
            .map(|i| format!("Contents/section{i}.xml"))
            .take_while(|n| pkg.has(n))
            .collect();
    }
    if let Some(h) = pkg.xml("Contents/header.xml") {
        r.header(&h);
    }
    for t in &texts {
        let Some(e) = r.file(t).and_then(|b| {
            let s = super::super::old::xml_text(&b);
            super::super::xml::parse(&s)
        }) else {
            continue;
        };
        let v = r.paras(&e);
        r.doc.sections.push(v);
    }
    if r.doc.sections.iter().all(Vec::is_empty) {
        return Err(broken());
    }
    Ok(r.doc)
}

struct Reader<'a> {
    pkg: &'a Package,
    doc: Doc,
    bins: HashMap<String, usize>,
    deep: usize,
    /// 底版：编号、哪几页、内容。
    masters: HashMap<String, (u8, Vec<Para>)>,
    /// 正在读的这一段改动。
    change: Option<(bool, usize)>,
}

/// 里面所有的字，连同夹在中间的元素里的。
fn words(e: &El) -> String {
    let mut out = e.text.clone();
    for k in &e.kids {
        out.push_str(&words(k));
    }
    out
}

fn long(e: &El, n: &str) -> f64 {
    // 有的程序把负数写成了无符号的。
    let v = e.num(n).unwrap_or(0.0);
    (if v > 2_147_483_647.0 {
        v - 4_294_967_296.0
    } else {
        v
    }) / 100.0
}

fn id(e: &El, n: &str) -> usize {
    e.num(n)
        .filter(|v| *v >= 0.0 && *v < 1e9)
        .map_or(0, |v| v as usize)
}

/// 没有的写成 4294967295。
fn some(e: &El, n: &str) -> Option<usize> {
    e.num(n)
        .filter(|v| *v >= 0.0 && *v < 1e9)
        .map(|v| v as usize)
}

fn ink(s: Option<&str>) -> Option<Rgb> {
    let h = s?.trim().strip_prefix('#')?;
    // 有的前面多写了不透明的程度。
    let h = h.get(h.len().checked_sub(6)?..)?;
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn stroke(s: Option<&str>) -> &'static str {
    match s.unwrap_or("NONE") {
        "NONE" | "3D" => "",
        "DASH" | "LONG_DASH" => "dashed",
        "DOT" | "CIRCLE" => "dotted",
        "DASH_DOT" => "dotDash",
        "DASH_DOT_DOT" => "dotDotDash",
        "DOUBLE_SLIM" => "double",
        "SLIM_THICK" => "thinThickSmallGap",
        "THICK_SLIM" => "thickThinSmallGap",
        "SLIM_THICK_SLIM" => "thinThickThinSmallGap",
        "WAVE" => "wave",
        "DOUBLE_WAVE" | "DOUBLEWAVE" => "doubleWave",
        _ => "single",
    }
}

/// 字底下的线，叫法和边框的不一样。
fn under(s: Option<&str>) -> &'static str {
    match stroke(s) {
        "dashed" => "dash",
        "thinThickSmallGap" | "thickThinSmallGap" | "thinThickThinSmallGap" => "double",
        s => s,
    }
}

/// 粗细写成“0.12 mm”，或者七千二百分之几英寸。
fn width(e: &El) -> f64 {
    let s = e.at("width").unwrap_or("0");
    match s.trim().strip_suffix("mm") {
        Some(v) => v.trim().parse::<f64>().unwrap_or(0.1) * 72.0 / 25.4,
        None => s.trim().parse::<f64>().unwrap_or(0.0) / 100.0,
    }
}

fn edge(e: Option<&El>) -> Edge {
    e.map_or_else(Edge::default, |e| Edge {
        kind: stroke(e.at("type").or(e.at("style"))),
        width: width(e),
        color: ink(e.at("color")).unwrap_or_default(),
    })
}

fn format(s: Option<&str>) -> &'static str {
    const NAMES: [&str; 17] = [
        "DIGIT",
        "CIRCLED_DIGIT",
        "ROMAN_CAPITAL",
        "ROMAN_SMALL",
        "LATIN_CAPITAL",
        "LATIN_SMALL",
        "CIRCLED_LATIN_CAPITAL",
        "CIRCLED_LATIN_SMALL",
        "HANGUL_SYLLABLE",
        "CIRCLED_HANGUL_SYLLABLE",
        "HANGUL_JAMO",
        "CIRCLED_HANGUL_JAMO",
        "HANGUL_PHONETIC",
        "IDEOGRAPH",
        "CIRCLED_IDEOGRAPH",
        "DECAGON_CIRCLE",
        "DECAGON_CIRCLE_HANJA",
    ];
    let s = s.unwrap_or("DIGIT");
    counting(NAMES.iter().position(|n| *n == s).unwrap_or(0) as u32)
}

fn align(s: Option<&str>) -> &'static str {
    match s {
        Some("LEFT") => "left",
        Some("RIGHT") => "right",
        Some("CENTER") => "center",
        Some("DISTRIBUTE") => "distribute",
        Some("DISTRIBUTE_SPACE") => "distributeSpace",
        _ => "both",
    }
}

fn vert(s: Option<&str>) -> u8 {
    match s {
        Some("CENTER") => 1,
        Some("BOTTOM") => 2,
        _ => 0,
    }
}

fn on(e: &El, n: &str) -> bool {
    e.flag(n) == Some(true)
}

const SCRIPTS: [&str; 7] = [
    "hangul", "latin", "hanja", "japanese", "other", "symbol", "user",
];

fn seven(e: Option<&El>, or: f64) -> [f64; 7] {
    SCRIPTS.map(|n| e.and_then(|e| e.num(n)).map_or(or, |v| v / 100.0))
}

fn sides(e: Option<&El>) -> [f64; 4] {
    e.map_or([0.0; 4], |e| {
        ["left", "right", "top", "bottom"].map(|n| long(e, n))
    })
}

fn which(s: Option<&str>) -> u8 {
    match s {
        Some("EVEN") => 1,
        Some("ODD") => 2,
        _ => 0,
    }
}

/// 可以换着写的几份里挑一份：新的那份长度是真的，老的存成两倍。
fn chosen<'a>(e: &'a El, n: &str) -> Option<(&'a El, f64)> {
    if let Some(v) = e.kid(n) {
        return Some((v, 0.5));
    }
    e.all("switch").find_map(|s| {
        s.down(&format!("case/{n}"))
            .map(|v| (v, 1.0))
            .or_else(|| Some((s.down(&format!("default/{n}"))?, 0.5)))
    })
}

impl Reader<'_> {
    /// 清单里的路径有的从 `Contents` 量起，有的从最外面。
    fn file(&self, at: &str) -> Option<Vec<u8>> {
        self.pkg
            .read(at)
            .or_else(|| self.pkg.read(&format!("Contents/{at}")))
    }

    fn header(&mut self, h: &El) {
        let every = |n: &str| {
            let mut v = Vec::new();
            h.find_all(n, &mut v);
            v
        };
        const LANGS: [&str; 7] = [
            "HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER",
        ];
        for f in every("fontface") {
            if let Some(i) = LANGS.iter().position(|l| f.at("lang") == Some(l)) {
                self.doc.faces[i] = by_id(f.all("font").map(|x| {
                    let name = x.at("face").unwrap_or("").to_owned();
                    (id(x, "id"), name)
                }));
            }
        }
        self.doc.start = h.kid("beginNum").map_or(0, |b| id(b, "page") as u32);
        // 边框号从 1 起。
        self.doc.frames = by_id(
            every("borderFill")
                .into_iter()
                .map(|e| (id(e, "id").saturating_sub(1), self.frame(e))),
        );
        self.doc.chars = by_id(
            every("charPr")
                .into_iter()
                .map(|e| (id(e, "id"), letters(e))),
        );
        self.doc.tabs = by_id(every("tabPr").into_iter().map(|e| (id(e, "id"), tabs(e))));
        self.doc.numbers = by_id(
            every("numbering")
                .into_iter()
                .map(|e| (id(e, "id").saturating_sub(1), levels(e))),
        );
        self.doc.bullets = by_id(every("bullet").into_iter().map(|e| {
            let look = e.kid("paraHead").and_then(|p| some(p, "charPrIDRef"));
            let b = Bullet {
                mark: e.at("char").unwrap_or("").to_owned(),
                image: on(e, "useImage")
                    .then(|| Some(self.image(e.kid("img")?)))
                    .flatten(),
                look,
            };
            (id(e, "id").saturating_sub(1), b)
        }));
        self.doc.paras = by_id(
            every("paraPr")
                .into_iter()
                .map(|e| (id(e, "id"), paragraph(e))),
        );
        self.doc.authors = by_id(every("trackChange").into_iter().map(|e| {
            let who = id(e, "authorID");
            let name = every("trackChangeAuthor")
                .iter()
                .find(|a| id(a, "id") == who)
                .and_then(|a| a.at("name"))
                .unwrap_or("")
                .to_owned();
            (id(e, "id"), (name, e.at("date").unwrap_or("").to_owned()))
        }));
    }

    fn image(&self, e: &El) -> Image {
        Image {
            bin: e
                .at("binaryItemIDRef")
                .and_then(|n| self.bins.get(n))
                .copied()
                .unwrap_or(usize::MAX),
            light: e.num("bright").unwrap_or(0.0) / 100.0,
            contrast: e.num("contrast").unwrap_or(0.0) / 100.0,
            effect: match e.at("effect") {
                Some("GRAY_SCALE") => 1,
                Some("BLACK_WHITE") => 2,
                _ => 0,
            },
            alpha: 1.0 - alpha(e),
        }
    }

    fn paint(&self, e: Option<&El>) -> Paint {
        let Some(e) = e else { return Paint::None };
        if let Some(i) = e.kid("imgBrush") {
            let way = match i.at("mode").unwrap_or("") {
                "TILE" | "TILE_HORZ_TOP" | "TILE_HORZ_BOTTOM" | "TILE_VERT_LEFT"
                | "TILE_VERT_RIGHT" => Way::Tile,
                "CENTER" => Way::At("ctr"),
                "CENTER_TOP" => Way::At("t"),
                "CENTER_BOTTOM" => Way::At("b"),
                "LEFT_CENTER" => Way::At("l"),
                "LEFT_TOP" => Way::At("tl"),
                "LEFT_BOTTOM" => Way::At("bl"),
                "RIGHT_CENTER" => Way::At("r"),
                "RIGHT_TOP" => Way::At("tr"),
                "RIGHT_BOTTOM" => Way::At("br"),
                _ => Way::Fit,
            };
            if let Some(p) = i.kid("img") {
                return Paint::Picture {
                    image: self.image(p),
                    way,
                };
            }
        }
        if let Some(g) = e.kid("gradation") {
            let n = g.all("color").count();
            let stops = g
                .all("color")
                .enumerate()
                .map(|(i, c)| {
                    let at = i as f64 / (n - 1).max(1) as f64;
                    (at, ink(c.at("value")).unwrap_or_default())
                })
                .collect();
            return Paint::Gradient {
                kind: match g.at("type") {
                    Some("RADIAL") => 2,
                    Some("CONICAL") => 3,
                    Some("SQUARE") => 4,
                    _ => 1,
                },
                angle: g.num("angle").unwrap_or(0.0),
                center: (
                    g.num("centerX").unwrap_or(0.0) / 100.0,
                    g.num("centerY").unwrap_or(0.0) / 100.0,
                ),
                stops,
                alpha: 1.0 - alpha(g),
            };
        }
        let Some(w) = e.kid("winBrush") else {
            return Paint::None;
        };
        let back = ink(w.at("faceColor"));
        let front = ink(w.at("hatchColor")).unwrap_or_default();
        let kind = match w.at("hatchStyle") {
            Some("HORIZONTAL") => 1,
            Some("VERTICAL") => 2,
            Some("BACK_SLASH") => 3,
            Some("SLASH") => 4,
            Some("CROSS") => 5,
            Some("CROSS_DIAGONAL") => 6,
            _ => 0,
        };
        match back {
            _ if kind > 0 => Paint::Hatch(back, front, hatch(kind)),
            Some(b) => Paint::Solid(b, 1.0 - alpha(w)),
            None => Paint::None,
        }
    }

    fn frame(&self, e: &El) -> Frame {
        let slant = |n: &str| {
            e.kid(n)
                .and_then(|s| s.at("type"))
                .is_some_and(|t| t != "NONE")
        };
        Frame {
            edges: ["leftBorder", "rightBorder", "topBorder", "bottomBorder"]
                .map(|n| edge(e.kid(n))),
            slash: slant("slash"),
            back: slant("backSlash"),
            slant: edge(e.kid("diagonal")),
            fill: self.paint(e.kid("fillBrush")),
        }
    }

    fn paras(&mut self, e: &El) -> Vec<Para> {
        if self.deep > DEEPEST {
            return Vec::new();
        }
        self.deep += 1;
        let v = e.all("p").map(|p| self.para(p)).collect();
        self.deep -= 1;
        v
    }

    fn para(&mut self, p: &El) -> Para {
        let mut out = Para {
            look: id(p, "paraPrIDRef"),
            breaks: u8::from(on(p, "pageBreak")) * 4 + u8::from(on(p, "columnBreak")) * 8,
            tall: tall(p),
            ..Para::default()
        };
        for r in p.all("run") {
            let look = id(r, "charPrIDRef");
            out.tail = look;
            for k in &r.kids {
                self.item(k, look, &mut out.bits);
            }
        }
        out
    }

    fn put(&self, bits: &mut Vec<Bit>, look: usize, what: What) {
        bits.push(Bit {
            look,
            what,
            mark: None,
            change: self.change,
        });
    }

    fn item(&mut self, k: &El, look: usize, bits: &mut Vec<Bit>) {
        match &*k.name {
            "t" => self.text(k, look, bits),
            "secPr" => {
                let p = self.page(k);
                self.put(bits, look, What::Page(Box::new(p)));
            }
            "ctrl" => {
                for c in &k.kids {
                    if let Some(w) = self.ctrl(c) {
                        self.put(bits, look, w);
                    }
                }
            }
            "dutmal" => {
                let of = |n: &str| k.kid(n).map(words).unwrap_or_default();
                self.put(bits, look, What::Ruby(of("mainText"), of("subText")));
            }
            "compose" => {
                let s = k.at("circleType").unwrap_or("CHAR");
                let dark = u8::from(s.contains("REVERSAL"));
                let ring = match s {
                    s if s.contains("CIRCULATE") => 11,
                    s if s.contains("CIRCLE") => 1 + dark,
                    s if s.contains("ROUND") => 10,
                    s if s.contains("RECT") => 3 + dark,
                    // 反白的那一种，规范里就是这么拼的。
                    s if s.contains("TRIANGLE") || s.contains("TIRANGLE") => 5 + dark,
                    s if s.contains("LIGHT") => 7,
                    s if s.contains("RHOMBUS") => 8 + dark,
                    _ => 0,
                };
                let text = k.at("composeText").unwrap_or("").to_owned();
                self.put(bits, look, What::Ring(text, ring));
            }
            "switch" => {
                // 认得图表的那一份优先。
                let pick = k
                    .all("case")
                    .find(|c| c.kid("chart").is_some())
                    .or(k.kid("default"))
                    .or(k.kid("case"));
                for x in pick.iter().flat_map(|p| p.kids.iter()) {
                    self.item(x, look, bits);
                }
            }
            _ => {
                if let Some(o) = self.object(k) {
                    self.put(bits, look, What::Object(Box::new(o)));
                }
            }
        }
    }

    fn text(&mut self, t: &El, look: usize, bits: &mut Vec<Bit>) {
        let mut mark = None;
        let mut word = String::new();
        let flush = |me: &Self, word: &mut String, mark: Option<Rgb>, bits: &mut Vec<Bit>| {
            if !word.is_empty() {
                bits.push(Bit {
                    look,
                    what: What::Text(std::mem::take(word)),
                    mark,
                    change: me.change,
                });
            }
        };
        word.push_str(&t.text);
        for k in &t.kids {
            match &*k.name {
                "" => word.push_str(&k.text),
                "nbSpace" => word.push('\u{A0}'),
                "fwSpace" => word.push('\u{2002}'),
                "hyphen" => word.push('-'),
                n => {
                    flush(self, &mut word, mark, bits);
                    match n {
                        "tab" => self.put(bits, look, What::Tab),
                        "lineBreak" => self.put(bits, look, What::Break),
                        "markpenBegin" => mark = ink(k.at("color")),
                        "markpenEnd" => mark = None,
                        "insertBegin" => self.change = Some((false, id(k, "TcId"))),
                        "deleteBegin" => self.change = Some((true, id(k, "TcId"))),
                        "insertEnd" | "deleteEnd" => self.change = None,
                        _ => {}
                    }
                }
            }
        }
        flush(self, &mut word, mark, bits);
    }

    fn ctrl(&mut self, c: &El) -> Option<What> {
        let inside = |me: &mut Self| c.kid("subList").map(|l| me.paras(l)).unwrap_or_default();
        Some(match &*c.name {
            "colPr" => What::Columns(columns(c)),
            "header" | "footer" => What::Head(
                c.is("footer"),
                which(c.at("applyPageType")),
                vert(c.kid("subList").and_then(|l| l.at("vertAlign"))),
                inside(self),
            ),
            "footNote" | "endNote" => What::Note(c.is("endNote"), inside(self)),
            "autoNum" => What::Count(count(c)),
            "newNum" => match c.at("numType") {
                Some("PAGE") => What::Restart(id(c, "num") as u32),
                _ => return None,
            },
            "pageHiding" => What::Hide(
                [
                    ("hideHeader", 1),
                    ("hideFooter", 2),
                    ("hideMasterPage", 4),
                    ("hideBorder", 8),
                    ("hideFill", 16),
                    ("hidePageNum", 32),
                ]
                .iter()
                .map(|(n, b)| u32::from(on(c, n)) * b)
                .sum(),
            ),
            "pageNum" => What::PageNumber(PageNumber {
                at: match c.at("pos").unwrap_or("") {
                    "TOP_LEFT" => 1,
                    "TOP_CENTER" => 2,
                    "TOP_RIGHT" => 3,
                    "BOTTOM_LEFT" => 4,
                    "BOTTOM_CENTER" => 5,
                    "BOTTOM_RIGHT" => 6,
                    "OUTSIDE_TOP" => 7,
                    "OUTSIDE_BOTTOM" => 8,
                    "INSIDE_TOP" => 9,
                    "INSIDE_BOTTOM" => 10,
                    _ => 0,
                },
                format: format(c.at("formatType")),
                side: c.at("sideChar").unwrap_or("").to_owned(),
            }),
            "bookmark" => What::Mark(c.at("name")?.to_owned()),
            "fieldBegin" => {
                let mut to = None;
                if c.at("type") == Some("HYPERLINK") {
                    let mut v = Vec::new();
                    c.find_all("stringParam", &mut v);
                    let of = |n: &str| v.iter().find(|p| p.at("name") == Some(n));
                    to = of("Command").or(of("Path")).and_then(|p| target(&words(p)));
                }
                What::Begin(to)
            }
            "fieldEnd" => What::End,
            "hiddenComment" => What::Remark(inside(self)),
            _ => return None,
        })
    }

    fn page(&mut self, s: &El) -> Page {
        let empty = El::default();
        let g = s.kid("pagePr").unwrap_or(&empty);
        let m = g.kid("margin").unwrap_or(&empty);
        let v = s.kid("visibility").unwrap_or(&empty);
        let mut p = Page {
            width: long(g, "width"),
            height: long(g, "height"),
            left: long(m, "left"),
            right: long(m, "right"),
            top: long(m, "top"),
            bottom: long(m, "bottom"),
            head: long(m, "header"),
            foot: long(m, "footer"),
            gutter: long(m, "gutter"),
            hide: [
                ("hideFirstHeader", 1),
                ("hideFirstFooter", 2),
                ("hideFirstMasterPage", 4),
                ("hideFirstPageNum", 32),
            ]
            .iter()
            .map(|(n, b)| u32::from(on(v, n)) * b)
            .sum(),
            outline: id(s, "outlineShapeIDRef"),
            tab: long(s, "tabStop") / 2.0,
            start: s.kid("startNum").map_or(0, |n| id(n, "page") as u32),
            upright: s
                .at("textDirection")
                .is_some_and(|t| t.contains("VERTICAL")),
            ..Page::default()
        };
        // “WIDELY”是竖着的纸，“NARROWLY”才是横的，宽和高照竖着写。
        if g.at("landscape") == Some("NARROWLY") && p.width < p.height {
            std::mem::swap(&mut p.width, &mut p.height);
        }
        if on(v, "showLineNumber")
            && let Some(l) = s.kid("lineNumberShape")
        {
            p.lines = Some((
                (id(l, "countBy") as u32).max(1),
                long(l, "distance"),
                id(l, "startNumber") as u32,
                id(l, "restartType") as u8,
            ));
        }
        for (i, n) in ["footNotePr", "endNotePr"].iter().enumerate() {
            let Some(n) = s.kid(n) else { continue };
            let a = n.kid("autoNumFormat").unwrap_or(&empty);
            let c = n.kid("numbering").unwrap_or(&empty);
            p.notes[i] = NoteLook {
                format: format(a.at("type")),
                before: a.at("prefixChar").unwrap_or("").to_owned(),
                after: a.at("suffixChar").unwrap_or("").to_owned(),
                start: id(c, "newNum") as u32,
                restart: match c.at("type") {
                    Some("ON_SECTION") => 1,
                    Some("ON_PAGE") => 2,
                    _ => 0,
                },
                here: i == 1
                    && n.kid("placement").and_then(|p| p.at("place")) == Some("END_OF_SECTION"),
            };
        }
        let mut borders: Vec<(u8, usize, bool, [f64; 4])> = s
            .all("pageBorderFill")
            .map(|b| {
                (
                    which(b.at("type")),
                    id(b, "borderFillIDRef"),
                    b.at("textBorder") == Some("PAPER"),
                    sides(b.kid("offset")),
                )
            })
            .collect();
        let same = |a: &(u8, usize, bool, [f64; 4]), b: &(u8, usize, bool, [f64; 4])| {
            (a.1, a.2, a.3) == (b.1, b.2, b.3)
        };
        if borders.iter().all(|b| same(b, &borders[0])) {
            borders.truncate(1);
            borders.iter_mut().for_each(|b| b.0 = 0);
        } else if borders.iter().any(|b| b.0 != 0) {
            borders.retain(|b| b.0 != 0);
        }
        p.borders = borders;
        for m in s.all("masterPage") {
            let Some(n) = m.at("idRef") else { continue };
            if !self.masters.contains_key(n) {
                let e = self.file(&format!("{n}.xml"));
                let e = e.and_then(|b| super::super::xml::parse(&super::super::old::xml_text(&b)));
                let kind = e.as_ref().map_or(0, |e| which(e.at("type")));
                let v = e
                    .as_ref()
                    .and_then(|e| e.kid("subList"))
                    .map(|l| self.paras(l))
                    .unwrap_or_default();
                self.masters.insert(n.to_owned(), (kind, v));
            }
            p.masters.extend(self.masters.get(n).cloned());
        }
        p
    }

    fn object(&mut self, e: &El) -> Option<Object> {
        let size = e.kid("sz")?;
        let empty = El::default();
        let p = e.kid("pos").unwrap_or(&empty);
        let from = |n: &str| match p.at(n) {
            Some("PAPER") => 0,
            Some("PAGE") => 1,
            Some("COLUMN") => 2,
            _ => 3,
        };
        let side = |n: &str| match p.at(n) {
            Some("CENTER") => 1,
            Some("RIGHT" | "BOTTOM") => 2,
            Some("INSIDE") => 3,
            Some("OUTSIDE") => 4,
            _ => 0,
        };
        let mut o = Object {
            inline: on(p, "treatAsChar"),
            x: Spot {
                from: from("horzRelTo"),
                side: side("horzAlign"),
                off: long(p, "horzOffset"),
            },
            y: Spot {
                from: from("vertRelTo"),
                side: side("vertAlign"),
                off: long(p, "vertOffset"),
            },
            w: long(size, "width"),
            h: long(size, "height"),
            z: e.num("zOrder").unwrap_or(0.0) as i64,
            gap: sides(e.kid("outMargin")),
            wrap: match e.at("textWrap").unwrap_or("") {
                "TOP_AND_BOTTOM" => 1,
                "BEHIND_TEXT" => 2,
                "IN_FRONT_OF_TEXT" => 3,
                _ => 0,
            },
            flow: match e.at("textFlow").unwrap_or("") {
                "LEFT_ONLY" => 1,
                "RIGHT_ONLY" => 2,
                "LARGEST_ONLY" => 3,
                _ => 0,
            },
            caption: None,
            said: e.kid("shapeComment").map(words).unwrap_or_default(),
            what: Thing::Nothing,
        };
        if let Some(c) = e.kid("caption") {
            let side = match c.at("side") {
                Some("LEFT") => 0,
                Some("RIGHT") => 1,
                Some("TOP") => 2,
                _ => 3,
            };
            let v = c.kid("subList").map(|l| self.paras(l)).unwrap_or_default();
            o.caption = Some((side, long(c, "gap"), long(c, "width"), v));
        }
        o.what = match &*e.name {
            "tbl" => Thing::Table(self.table(e)),
            "equation" => Thing::Formula {
                script: e.kid("script").map(words).unwrap_or_default(),
                size: e.num("baseUnit").unwrap_or(1000.0) / 100.0,
                color: ink(e.at("textColor")).unwrap_or_default(),
            },
            "chart" => {
                let x = self.file(e.at("chartIDRef")?)?;
                self.doc.charts.push(x);
                Thing::Chart(self.doc.charts.len() - 1)
            }
            _ => {
                let mut s = self.shape(e, 0)?;
                if s.w <= 0.0 {
                    s.w = o.w;
                }
                if s.h <= 0.0 {
                    s.h = o.h;
                }
                Thing::Shape(Box::new(s))
            }
        };
        Some(o)
    }

    fn table(&mut self, e: &El) -> Table {
        let mut t = Table {
            split: match e.at("pageBreak") {
                Some("NONE") => 0,
                Some("TABLE") => 1,
                _ => 2,
            },
            header: on(e, "repeatHeader"),
            gap: long(e, "cellSpacing"),
            pad: sides(e.kid("inMargin")),
            frame: id(e, "borderFillIDRef"),
            ..Table::default()
        };
        for z in e.kid("cellzoneList").iter().flat_map(|z| z.all("cellzone")) {
            t.zones.push([
                id(z, "startColAddr"),
                id(z, "startRowAddr"),
                id(z, "endColAddr"),
                id(z, "endRowAddr"),
                id(z, "borderFillIDRef"),
            ]);
        }
        let empty = El::default();
        for c in e.all("tr").flat_map(|r| r.all("tc")) {
            let at = c.kid("cellAddr").unwrap_or(&empty);
            let span = c.kid("cellSpan").unwrap_or(&empty);
            let size = c.kid("cellSz").unwrap_or(&empty);
            let l = c.kid("subList").unwrap_or(&empty);
            t.cells.push(Cell {
                row: id(at, "rowAddr"),
                col: id(at, "colAddr"),
                rows: id(span, "rowSpan").max(1),
                cols: id(span, "colSpan").max(1),
                w: long(size, "width"),
                h: long(size, "height"),
                pad: on(c, "hasMargin").then(|| sides(c.kid("cellMargin"))),
                frame: id(c, "borderFillIDRef"),
                vert: vert(l.at("vertAlign")),
                turned: l
                    .at("textDirection")
                    .is_some_and(|d| d.contains("VERTICAL")),
                head: on(c, "header"),
                paras: self.paras(l),
            });
        }
        t
    }

    fn shape(&mut self, e: &El, deep: usize) -> Option<Shape> {
        if deep > DEEPEST {
            return None;
        }
        let empty = El::default();
        let of = |n: &str| e.kid(n).unwrap_or(&empty);
        let size = |n: &str| (long(of(n), "width"), long(of(n), "height"));
        let raw = size("orgSz");
        let now = size("curSz");
        let mut s = Shape {
            x: long(of("offset"), "x"),
            y: long(of("offset"), "y"),
            w: if now.0 > 0.0 { now.0 } else { raw.0 },
            h: if now.1 > 0.0 { now.1 } else { raw.1 },
            raw,
            turn: of("rotationInfo").num("angle").unwrap_or(0.0),
            flip: [on(of("flip"), "horizontal"), on(of("flip"), "vertical")],
            line: e.kid("lineShape").and_then(pen),
            fill: self.paint(e.kid("fillBrush")),
            ..Shape::default()
        };
        if let Some(h) = e
            .kid("shadow")
            .filter(|h| h.at("type").is_some_and(|t| t != "NONE"))
        {
            s.shadow = Some((
                ink(h.at("color")).unwrap_or([0xB2; 3]),
                long(h, "offsetX"),
                long(h, "offsetY"),
            ));
        }
        if let Some(d) = e.kid("drawText") {
            let l = d.kid("subList").unwrap_or(&empty);
            s.text = Some(Words {
                pad: sides(d.kid("textMargin")),
                vert: vert(l.at("vertAlign")),
                turned: l
                    .at("textDirection")
                    .is_some_and(|d| d.contains("VERTICAL")),
                paras: self.paras(l),
            });
        }
        let point = |n: &str| {
            let p = of(n);
            (long(p, "x"), long(p, "y"))
        };
        s.form = match &*e.name {
            "rect" => Form::Rect(e.num("ratio").unwrap_or(0.0) / 50.0),
            "line" | "connectLine" => {
                let (a, b) = (point("startPt"), point("endPt"));
                Form::Path(vec![Step::Move(a.0, a.1), Step::Line(b.0, b.1)], false)
            }
            "ellipse" if !on(e, "hasArcPr") => Form::Ellipse,
            "ellipse" => {
                let (o, radius) = (point("center"), (raw.0 / 2.0, raw.1 / 2.0));
                let angle = |q: (f64, f64)| {
                    ((q.1 - o.1) / radius.1.max(0.01)).atan2((q.0 - o.0) / radius.0.max(0.01))
                };
                let kind = kind_of_arc(e.at("arcType")) as u8;
                super::arc(
                    o,
                    radius,
                    angle(point("start1")),
                    angle(point("end1")),
                    kind,
                )
            }
            "arc" => quarter(
                point("center"),
                point("ax1"),
                point("ax2"),
                kind_of_arc(e.at("type")),
            ),
            "polygon" => {
                let p: Vec<(f64, f64)> =
                    e.all("pt").map(|p| (long(p, "x"), long(p, "y"))).collect();
                Form::Path(smooth(&p, &[]), true)
            }
            "curve" => {
                let (mut p, mut curved) = (Vec::new(), Vec::new());
                for g in e.all("seg") {
                    if p.is_empty() {
                        p.push((long(g, "x1"), long(g, "y1")));
                    }
                    p.push((long(g, "x2"), long(g, "y2")));
                    curved.push(g.at("type") == Some("CURVE"));
                }
                let shut = p.len() > 2 && p.first() == p.last();
                Form::Path(smooth(&p, &curved), shut)
            }
            "pic" => {
                let image = self.image(of("img"));
                let clip = of("imgClip");
                let side = |n: &str| long(clip, n);
                let clip = [side("left"), side("top"), side("right"), side("bottom")];
                // 原图多大：写了的照写的，没写的量一下。
                let d = of("imgDim");
                let (w, h) = (long(d, "dimwidth"), long(d, "dimheight"));
                let whole = if w > 0.0 && h > 0.0 {
                    Some((w / 0.75, h / 0.75))
                } else {
                    let b = self.doc.bins.get(image.bin);
                    b.and_then(|b| super::super::draw::measure(&b.data))
                };
                Form::Picture(image, cut(clip, whole))
            }
            "container" => Form::Group(
                e.kids
                    .iter()
                    .filter(|k| {
                        matches!(
                            &*k.name,
                            "rect"
                                | "line"
                                | "connectLine"
                                | "ellipse"
                                | "arc"
                                | "polygon"
                                | "curve"
                                | "pic"
                                | "container"
                                | "ole"
                                | "textart"
                        )
                    })
                    .filter_map(|k| self.shape(k, deep + 1))
                    .collect(),
            ),
            "ole" => {
                let bin = self.image(e).bin;
                match self
                    .doc
                    .bins
                    .get(bin)
                    .and_then(|b| super::five::preview(&b.data))
                {
                    Some(p) => {
                        self.doc.bins.push(Bin {
                            data: p,
                            link: None,
                        });
                        let image = Image {
                            bin: self.doc.bins.len() - 1,
                            alpha: 1.0,
                            ..Image::default()
                        };
                        Form::Picture(image, [0.0; 4])
                    }
                    None => Form::Lost(t!("嵌入对象，不支持显示")),
                }
            }
            "textart" => {
                let a = of("textartPr");
                let style = a.at("fontStyle").unwrap_or("").to_lowercase();
                Form::Art {
                    text: e.at("text").unwrap_or("").to_owned(),
                    font: a.at("fontName").unwrap_or("").to_owned(),
                    bold: style.contains("bold"),
                    italic: style.contains("italic"),
                    warp: warp(a.at("textShape").unwrap_or("")),
                }
            }
            "video" => Form::Lost(t!("视频，不支持播放")),
            _ => return None,
        };
        Some(s)
    }
}

/// 照编号排好；中间缺的补上空的。
fn by_id<T: Clone + Default>(all: impl Iterator<Item = (usize, T)>) -> Vec<T> {
    let mut out = Vec::new();
    for (i, v) in all {
        // 编号离谱的按顺序放。
        let i = if i > 100_000 { out.len() } else { i };
        if out.len() <= i {
            out.resize(i + 1, T::default());
        }
        out[i] = v;
    }
    out
}

/// 透明的程度，有的写成 0～1，有的写成 0～255。
fn alpha(e: &El) -> f64 {
    let a = e.num("alpha").unwrap_or(0.0);
    (if a > 1.0 { a / 255.0 } else { a }).clamp(0.0, 1.0)
}

fn kind_of_arc(s: Option<&str>) -> u32 {
    match s {
        Some("PIE") => 1,
        Some("CHORD") => 2,
        _ => 0,
    }
}

fn warp(s: &str) -> &'static str {
    match s {
        "PARALLELOGRAM" | "UPWARD_LINEAR" => "textSlantUp",
        "INVERTED_PARALLELOGRAM" | "DOWNWARD_LINEAR" => "textSlantDown",
        s if s.contains("INFLATE") || s.contains("CONVEX") => "textInflate",
        s if s.contains("DEFLATE") || s.contains("CONCAVE") => "textDeflate",
        s if s.contains("ARCH_UP") || s.contains("UPPER_ARC") => "textArchUp",
        s if s.contains("ARCH_DOWN") || s.contains("LOWER_ARC") => "textArchDown",
        _ => "textPlain",
    }
}

fn pen(e: &El) -> Option<Pen> {
    let kind = stroke(e.at("style").or(e.at("type")));
    if kind.is_empty() {
        return None;
    }
    let tip = |n: &str| match e.at(n).unwrap_or("NORMAL") {
        "NORMAL" | "NONE" => "",
        "ARROW" => "triangle",
        "SPEAR" => "arrow",
        "CONCAVE_ARROW" => "stealth",
        s if s.contains("CIRCLE") => "oval",
        _ => "diamond",
    };
    let size = |n: &str| {
        let s = e.at(n).unwrap_or("MEDIUM_MEDIUM");
        let (a, b) = s.split_once('_').unwrap_or((s, s));
        let of = |s: &str| match s {
            "SMALL" => 0,
            "LARGE" => 2,
            _ => 1,
        };
        of(a) * 3 + of(b)
    };
    Some(Pen {
        edge: Edge {
            kind,
            width: width(e).max(0.1),
            color: ink(e.at("color")).unwrap_or_default(),
        },
        ends: [
            (tip("headStyle"), size("headSz")),
            (tip("tailStyle"), size("tailSz")),
        ],
    })
}

/// 原软件排出来有多高。
fn tall(p: &El) -> Option<f64> {
    let l = p.kid("linesegarray")?;
    let first = l.all("lineseg").next()?;
    let last = l.all("lineseg").next_back()?;
    let v = long(last, "vertpos") + long(last, "vertsize") + long(last, "spacing")
        - long(first, "vertpos");
    (v > 0.0 && v < 1e5).then_some(v)
}

fn letters(e: &El) -> CharLook {
    let line = |n: &str, k: &str| e.kid(n).and_then(|l| l.at(k));
    CharLook {
        face: SCRIPTS.map(|n| e.kid("fontRef").map_or(0, |f| id(f, n))),
        ratio: seven(e.kid("ratio"), 1.0),
        scale: seven(e.kid("relSz"), 1.0),
        gap: seven(e.kid("spacing"), 0.0),
        drop: seven(e.kid("offset"), 0.0),
        size: e.num("height").filter(|h| *h > 0.0).unwrap_or(1000.0) / 100.0,
        bold: e.kid("bold").is_some(),
        italic: e.kid("italic").is_some(),
        under: match line("underline", "type") {
            None | Some("NONE") => None,
            Some(at) => Some((
                at == "TOP",
                match under(line("underline", "shape")) {
                    "" => "single",
                    s => s,
                },
                ink(line("underline", "color")).unwrap_or_default(),
            )),
        },
        strike: match under(line("strikeout", "shape")) {
            "" => None,
            "double" => Some("double"),
            _ => Some("single"),
        },
        outline: line("outline", "type").is_some_and(|t| t != "NONE"),
        shadow: line("shadow", "type").is_some_and(|t| t != "NONE"),
        emboss: e.kid("emboss").is_some(),
        engrave: e.kid("engrave").is_some(),
        raise: i8::from(e.kid("supscript").is_some()) - i8::from(e.kid("subscript").is_some()),
        dot: match e.at("symMark") {
            None | Some("NONE") => "",
            Some("DOT_ABOVE") => "dot",
            Some("RING_ABOVE") => "circle",
            Some("TILDE" | "CARON") => "comma",
            _ => "dot",
        },
        color: ink(e.at("textColor")).unwrap_or_default(),
        shade: ink(e.at("shadeColor")).filter(|c| *c != [255; 3]),
        frame: id(e, "borderFillIDRef"),
    }
}

fn paragraph(e: &El) -> ParaLook {
    let empty = El::default();
    let of = |n: &str| e.kid(n).unwrap_or(&empty);
    let (m, k) = chosen(e, "margin").unwrap_or((&empty, 1.0));
    let side = |n: &str| m.kid(n).map_or(0.0, |v| long(v, "value") * k);
    let b = of("breakSetting");
    let a = of("autoSpacing");
    let edge = of("border");
    let list = of("heading");
    let level = id(list, "level");
    ParaLook {
        align: align(of("align").at("horizontal")),
        left: side("left"),
        right: side("right"),
        indent: side("intent"),
        before: side("prev"),
        after: side("next"),
        line: chosen(e, "lineSpacing").map_or(Line::Times(1.6), |(l, k)| {
            let v = l.num("value").unwrap_or(160.0);
            match l.at("type") {
                Some("FIXED") => Line::Fixed(v / 100.0 * k),
                Some("BETWEEN_LINES") => Line::Between(v / 100.0 * k),
                Some("AT_LEAST") => Line::AtLeast(v / 100.0 * k),
                _ => Line::Times(v / 100.0),
            }
        }),
        tabs: id(e, "tabPrIDRef"),
        list: match list.at("type") {
            Some("OUTLINE") => Listed::Outline(level),
            Some("NUMBER") => Listed::Number(id(list, "idRef"), level),
            Some("BULLET") => Listed::Bullet(id(list, "idRef"), level),
            _ => Listed::No,
        },
        frame: id(edge, "borderFillIDRef"),
        pad: ["offsetLeft", "offsetRight", "offsetTop", "offsetBottom"].map(|n| long(edge, n)),
        keep_next: on(b, "keepWithNext"),
        keep_lines: on(b, "keepLines"),
        widow: on(b, "widowOrphan"),
        page_before: on(b, "pageBreakBefore"),
        apart: on(a, "eAsianEng") || on(a, "eAsianNum"),
        loose: b.at("breakNonLatinWord") == Some("BREAK_WORD"),
    }
}

fn tabs(e: &El) -> Tabs {
    let (list, k) = match e.all("switch").next() {
        Some(s) => match s.kid("case") {
            Some(c) => (c, 1.0),
            None => (s.kid("default").unwrap_or(e), 0.5),
        },
        None => (e, 0.5),
    };
    Tabs {
        stops: list
            .all("tabItem")
            .map(|t| {
                (
                    long(t, "pos") * k,
                    match t.at("type") {
                        Some("RIGHT") => "right",
                        Some("CENTER") => "center",
                        Some("DECIMAL") => "decimal",
                        _ => "left",
                    },
                    match stroke(t.at("leader")) {
                        "" => "",
                        "dotted" => "dot",
                        "dashed" | "dotDash" | "dotDotDash" => "hyphen",
                        _ => "underscore",
                    },
                )
            })
            .collect(),
        right: on(e, "autoTabRight"),
    }
}

fn levels(e: &El) -> Vec<Level> {
    by_id(e.all("paraHead").map(|p| {
        let l = Level {
            format: format(p.at("numFormat")),
            text: words(p),
            start: id(p, "start") as u32,
            look: some(p, "charPrIDRef"),
            gap: p.num("textOffset").unwrap_or(50.0) / 100.0,
            fixed: p.at("textOffsetType") == Some("HWPUNIT"),
        };
        (id(p, "level").saturating_sub(1), l)
    }))
}

fn columns(c: &El) -> Columns {
    Columns {
        count: id(c, "colCount").max(1),
        gap: long(c, "sameGap"),
        each: if on(c, "sameSz") {
            Vec::new()
        } else {
            c.all("colSz")
                .map(|s| (long(s, "width"), long(s, "gap")))
                .collect()
        },
        level: c.at("type") == Some("BALANCED_NEWSPAPER"),
        line: edge(c.kid("colLine")),
        rtl: c.at("layout") == Some("RIGHT"),
    }
}

fn count(c: &El) -> Count {
    let empty = El::default();
    let f = c.kid("autoNumFormat").unwrap_or(&empty);
    let of = |n: &str| f.at(n).unwrap_or("").to_owned();
    Count {
        what: match c.at("numType") {
            Some("PAGE") => Counted::Page,
            Some("TOTAL_PAGE") => Counted::Pages,
            Some("FOOTNOTE") => Counted::Foot,
            Some("ENDNOTE") => Counted::End,
            _ => Counted::Saved(id(c, "num") as u32),
        },
        format: format(f.at("type")),
        own: f.at("userChar").and_then(|s| s.chars().next()),
        before: of("prefixChar"),
        after: of("suffixChar"),
        raise: on(f, "supscript"),
    }
}
