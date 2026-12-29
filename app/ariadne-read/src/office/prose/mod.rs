//! 别家的文字处理软件存的文档：Windows 的 Write、Word for DOS、AbiWord、WordPerfect、
//! Works。
//!
//! 各自读出来以后，用同一套 [`Look`]、[`Layout`]、[`Sheet`] 拼成 Word 的零件，再交给
//! Word 文档那边排版。

pub mod abw;
pub mod works;
pub mod wp;
pub mod wri;

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::DecodeError;

use super::draw::{EMU, web_kind};
use super::old::{NS, Parts, escher, hex};
use super::xml::{Package, escape};

const DOC: &str = "word/document.xml";

pub type Rgb = [u8; 3];

/// 是不是这几种。
pub fn sniff(b: &[u8]) -> bool {
    wri::sniff(b) || abw::sniff(b) || wp::sniff(b) || works::sniff(b)
}

/// 同上，还看名字：WordPerfect 4.2 的文件没有开头的标记。
pub fn knows(source: &Source) -> bool {
    sniff(source.bytes()) || wp::is_old(source.path(), source.bytes())
}

pub fn convert(source: &Arc<Source>) -> Result<Package, DecodeError> {
    let b = source.bytes();
    if wp::sniff(b) || wp::is_old(source.path(), b) {
        return wp::convert(b);
    }
    if wri::sniff(b) {
        wri::convert(source)
    } else if works::sniff(b) {
        works::convert(source)
    } else {
        abw::convert(b)
    }
    .ok_or_else(|| DecodeError::Malformed("not a document this reader knows".into()))
}

/// 字的样子。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    /// 0 没有，1 单线，2 双线。
    pub under: u8,
    pub over: bool,
    pub strike: bool,
    pub caps: bool,
    pub small: bool,
    pub hidden: bool,
    pub outline: bool,
    pub shadow: bool,
    /// 上标是 1，下标是 -1。
    pub rise: i8,
    /// 磅；0 是没说。
    pub size: f64,
    pub font: String,
    pub color: Option<Rgb>,
    pub back: Option<Rgb>,
    pub lang: String,
    pub rtl: bool,
}

impl Look {
    fn xml(&self) -> String {
        let mut o = String::new();
        if !self.font.is_empty() {
            let f = escape(&self.font);
            let _ = write!(
                o,
                "<rFonts ascii=\"{f}\" hAnsi=\"{f}\" eastAsia=\"{f}\" cs=\"{f}\"/>"
            );
        }
        for (on, tag) in [
            (self.bold, "<b/><bCs/>"),
            (self.italic, "<i/><iCs/>"),
            (self.caps, "<caps/>"),
            (self.small, "<smallCaps/>"),
            (self.strike, "<strike/>"),
            (self.outline, "<outline/>"),
            (self.shadow, "<shadow/>"),
            (self.hidden, "<vanish/>"),
            (self.rtl, "<rtl/>"),
        ] {
            if on {
                o.push_str(tag);
            }
        }
        if let Some(c) = self.color {
            let _ = write!(o, "<color val=\"{}\"/>", hex(c));
        }
        if self.size > 0.0 {
            let v = (self.size * 2.0).round();
            let _ = write!(o, "<sz val=\"{v}\"/><szCs val=\"{v}\"/>");
        }
        match self.under {
            0 => {}
            1 => o.push_str("<u val=\"single\"/>"),
            _ => o.push_str("<u val=\"double\"/>"),
        }
        if let Some(c) = self.back {
            let _ = write!(o, "<shd val=\"clear\" fill=\"{}\"/>", hex(c));
        }
        match self.rise {
            0 => {}
            1.. => o.push_str("<vertAlign val=\"superscript\"/>"),
            _ => o.push_str("<vertAlign val=\"subscript\"/>"),
        }
        if !self.lang.is_empty() {
            let _ = write!(o, "<lang val=\"{}\"/>", escape(&self.lang));
        }
        o
    }
}

/// 一个制表位。
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    /// 磅，从左页边量。
    pub at: f64,
    /// `left`、`center`、`right`、`decimal`、`bar`。
    pub kind: &'static str,
    /// `none`、`dot`、`hyphen`、`underscore`。
    pub lead: &'static str,
}

/// 行距。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Line {
    #[default]
    Plain,
    /// 几倍。
    Times(f64),
    /// 至少几磅。
    Least(f64),
    /// 正好几磅。
    Exact(f64),
}

/// 一条边线：样式、多粗（磅）、颜色。
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub kind: &'static str,
    pub width: f64,
    pub color: Rgb,
}

impl Edge {
    fn xml(&self, name: &str, space: f64) -> String {
        format!(
            "<{name} val=\"{}\" sz=\"{:.0}\" space=\"{space:.0}\" color=\"{}\"/>",
            self.kind,
            (self.width * 8.0).max(1.0),
            hex(self.color)
        )
    }
}

/// 上、左、下、右四条边，Word 要按这个次序写。
pub type Edges = [Option<Edge>; 4];

const SIDES: [&str; 4] = ["top", "left", "bottom", "right"];

/// 段落的样子，长度都是磅。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// `left`、`center`、`right`、`both`；空的是没说。
    pub align: &'static str,
    pub left: f64,
    pub right: f64,
    pub first: f64,
    pub before: f64,
    pub after: f64,
    pub line: Line,
    pub tabs: Vec<Tab>,
    /// 不要拆到两页。
    pub whole: bool,
    /// 和下一段放在一页。
    pub next: bool,
    /// 从新的一页开始。
    pub fresh: bool,
    pub rtl: bool,
    pub edges: Edges,
    pub back: Option<Rgb>,
    /// 是第几级标题，从 1 数。
    pub level: Option<u8>,
}

fn tw(v: f64) -> i64 {
    (v * 20.0).round() as i64
}

impl Layout {
    pub fn xml(&self) -> String {
        let mut o = String::from("<pPr>");
        for (on, tag) in [
            (self.next, "<keepNext/>"),
            (self.whole, "<keepLines/>"),
            (self.fresh, "<pageBreakBefore/>"),
        ] {
            if on {
                o.push_str(tag);
            }
        }
        if self.edges.iter().any(Option::is_some) {
            o.push_str("<pBdr>");
            for (name, e) in SIDES.iter().zip(&self.edges) {
                if let Some(e) = e {
                    o.push_str(&e.xml(name, 1.0));
                }
            }
            o.push_str("</pBdr>");
        }
        if let Some(c) = self.back {
            let _ = write!(o, "<shd val=\"clear\" fill=\"{}\"/>", hex(c));
        }
        if !self.tabs.is_empty() {
            o.push_str("<tabs>");
            for t in &self.tabs {
                let _ = write!(
                    o,
                    "<tab val=\"{}\" leader=\"{}\" pos=\"{}\"/>",
                    t.kind,
                    t.lead,
                    tw(t.at)
                );
            }
            o.push_str("</tabs>");
        }
        if self.rtl {
            o.push_str("<bidi/>");
        }
        let line = match self.line {
            Line::Plain => String::new(),
            Line::Times(k) => format!(" line=\"{:.0}\" lineRule=\"auto\"", k * 240.0),
            Line::Least(v) => format!(" line=\"{}\" lineRule=\"atLeast\"", tw(v)),
            Line::Exact(v) => format!(" line=\"{}\" lineRule=\"exact\"", tw(v)),
        };
        let _ = write!(
            o,
            "<spacing before=\"{}\" after=\"{}\"{line}/>",
            tw(self.before.max(0.0)),
            tw(self.after.max(0.0))
        );
        // 首行缩进写成负的，就是悬挂。
        let first = tw(self.first);
        let (name, first) = if first < 0 {
            ("hanging", -first)
        } else {
            ("firstLine", first)
        };
        let _ = write!(
            o,
            "<ind left=\"{}\" right=\"{}\" {name}=\"{first}\"/>",
            tw(self.left),
            tw(self.right)
        );
        if !self.align.is_empty() {
            let _ = write!(o, "<jc val=\"{}\"/>", self.align);
        }
        if let Some(l) = self.level {
            let _ = write!(o, "<outlineLvl val=\"{}\"/>", l.clamp(1, 9) - 1);
        }
        o + "</pPr>"
    }
}

/// 一节的纸张，长度都是磅。
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub w: f64,
    pub h: f64,
    /// 上、左、下、右。
    pub margins: [f64; 4],
    /// 页眉、页脚离纸边多远。
    pub head: f64,
    pub foot: f64,
    /// 每一栏的宽和后面的空当；只有一栏就是空的。
    pub columns: Vec<(f64, f64)>,
    pub rule: bool,
    /// 从第几页数起。
    pub start: Option<u32>,
    /// 页码的写法：`decimal`、`lowerLetter`、`upperLetter`、`lowerRoman`、`upperRoman`；
    /// 空的是没说。
    pub digits: &'static str,
    /// 首页另有页眉页脚。
    pub title: bool,
    /// `nextPage`、`continuous`、`nextColumn`。
    pub kind: &'static str,
    /// 写好的页眉页脚引用。
    pub refs: String,
}

impl Default for Sheet {
    fn default() -> Self {
        Self {
            w: 612.0,
            h: 792.0,
            margins: [72.0; 4],
            head: 36.0,
            foot: 36.0,
            columns: Vec::new(),
            rule: false,
            start: None,
            digits: "",
            title: false,
            kind: "nextPage",
            refs: String::new(),
        }
    }
}

impl Sheet {
    /// 正文有多宽。
    pub fn room(&self) -> f64 {
        (self.w - self.margins[1] - self.margins[3]).max(18.0)
    }

    pub fn xml(&self) -> String {
        let [t, l, b, r] = self.margins.map(tw);
        let mut o = format!(
            "<sectPr>{}<type val=\"{}\"/><pgSz w=\"{}\" h=\"{}\"/><pgMar top=\"{t}\" right=\"{r}\" bottom=\"{b}\" left=\"{l}\" header=\"{}\" footer=\"{}\" gutter=\"0\"/>",
            self.refs,
            self.kind,
            tw(self.w),
            tw(self.h),
            tw(self.head),
            tw(self.foot)
        );
        if self.start.is_some() || !self.digits.is_empty() {
            o.push_str("<pgNumType");
            if let Some(n) = self.start {
                let _ = write!(o, " start=\"{n}\"");
            }
            if !self.digits.is_empty() {
                let _ = write!(o, " fmt=\"{}\"", self.digits);
            }
            o.push_str("/>");
        }
        if self.columns.len() > 1 {
            let _ = write!(
                o,
                "<cols num=\"{}\" equalWidth=\"0\" sep=\"{}\">",
                self.columns.len(),
                u8::from(self.rule)
            );
            for (w, gap) in &self.columns {
                let _ = write!(o, "<col w=\"{}\" space=\"{}\"/>", tw(*w), tw(*gap));
            }
            o.push_str("</cols>");
        }
        if self.title {
            o.push_str("<titlePg/>");
        }
        o + "</sectPr>"
    }
}

/// 一个字符串接到一段里；连着的、样子一样的并成一个。
#[derive(Default)]
pub struct Runs {
    out: String,
    look: Look,
    text: String,
}

impl Runs {
    pub fn text(&mut self, look: &Look, s: &str) {
        if s.is_empty() {
            return;
        }
        if self.look != *look {
            self.flush();
            self.look = look.clone();
        }
        self.text.push_str(s);
    }

    /// 已经写好的零件：图片、域、脚注的记号。
    pub fn raw(&mut self, xml: &str) {
        self.flush();
        self.out.push_str(xml);
    }

    fn flush(&mut self) {
        if !self.text.is_empty() {
            let s = std::mem::take(&mut self.text);
            self.out.push_str(&run(&self.look, &words(&s)));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty() && self.text.is_empty()
    }

    pub fn take(&mut self) -> String {
        self.flush();
        std::mem::take(&mut self.out)
    }
}

pub fn run(look: &Look, inner: &str) -> String {
    format!("<r><rPr>{}</rPr>{inner}</r>", look.xml())
}

/// 文字里的控制字符换成标签：制表符、换行、换页、换栏、软连字符。
fn words(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 32);
    let mut plain = String::new();
    let close = |o: &mut String, plain: &mut String| {
        if !plain.is_empty() {
            let _ = write!(o, "<t space=\"preserve\">{}</t>", escape(plain));
            plain.clear();
        }
    };
    for c in s.chars() {
        let tag = match c {
            '\t' => "<tab/>",
            '\n' => "<br/>",
            '\u{0C}' => "<br type=\"page\"/>",
            '\u{0E}' => "<br type=\"column\"/>",
            '\u{AD}' => "<softHyphen/>",
            '\u{2011}' => "<noBreakHyphen/>",
            c if (c as u32) < 32 || matches!(c, '\u{FFFE}' | '\u{FFFF}') => continue,
            c => {
                plain.push(c);
                continue;
            }
        };
        close(&mut o, &mut plain);
        o.push_str(tag);
    }
    close(&mut o, &mut plain);
    o
}

/// 一个域：`PAGE`、`NUMPAGES` 这些。
pub fn field(look: &Look, what: &str, shown: &str) -> String {
    format!(
        "<fldSimple instr=\" {what} \">{}</fldSimple>",
        run(look, &words(shown))
    )
}

/// 一张图摆在哪儿：从栏的左边、段落的上边量多远（磅），字怎么绕。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// 从哪儿量：`page`、`margin`、`column`，竖直方向是 `page`、`margin`、`paragraph`。
    pub from: [&'static str; 2],
    pub x: f64,
    pub y: f64,
    /// 靠哪边，说了就不看 `x`、`y`。
    pub align: [&'static str; 2],
    /// `square`、`left`、`right`、`topAndBottom`、`none`、`behind`。
    pub wrap: &'static str,
}

/// 攒整份文档。
#[derive(Default)]
pub struct Book {
    pub parts: Parts,
    /// 正在写哪个零件；空的是正文。
    pub part: String,
    /// 脚注、尾注写到第几个了。
    notes: [String; 2],
    noted: [usize; 2],
    /// 批注。
    said: String,
    count: usize,
    media: HashMap<(String, u64), String>,
    /// 全文的字没说样子时用的。
    pub base: Look,
    pub default_tab: f64,
    pub even: bool,
    /// 脚注、尾注的编号写法。
    pub marks: [&'static str; 2],
}

impl Book {
    pub fn lack(&mut self, what: &str) {
        if !self.parts.lacks.iter().any(|l| l == what) {
            self.parts.lacks.push(what.to_owned());
        }
    }

    fn here(&self) -> &str {
        if self.part.is_empty() {
            DOC
        } else {
            &self.part
        }
    }

    /// 图片放进零件，返回引用的编号。
    fn media(&mut self, b: &[u8]) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        b.hash(&mut h);
        let key = (self.here().to_owned(), h.finish());
        if let Some(id) = self.media.get(&key) {
            return id.clone();
        }
        let ext = match web_kind(b) {
            Some("image/png") => "png",
            Some("image/jpeg") => "jpg",
            Some("image/gif") => "gif",
            Some("image/bmp") => "bmp",
            Some("image/svg+xml") => "svg",
            _ if b.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) => "wmf",
            _ => "bin",
        };
        self.count += 1;
        let path = format!("word/media/image{}.{ext}", self.count);
        self.parts.put(&path, b.to_vec());
        let part = self.here().to_owned();
        let id = self.parts.link(&part, "image", &path);
        self.media.insert(key, id.clone());
        id
    }

    fn drawing(
        &mut self,
        inner: &str,
        (w, h): (f64, f64),
        spot: Option<Spot>,
        alt: &str,
    ) -> String {
        let e = |v: f64| (v * EMU).round() as i64;
        self.count += 1;
        let (n, alt) = (self.count, escape(alt));
        let Some(s) = spot else {
            return format!(
                "<drawing><inline><extent cx=\"{}\" cy=\"{}\"/><docPr id=\"{n}\" name=\"\" descr=\"{alt}\"/><graphic><graphicData>{inner}</graphicData></graphic></inline></drawing>",
                e(w),
                e(h)
            );
        };
        let place = |tag: &str, i: usize, v: f64| {
            let what = if s.align[i].is_empty() {
                format!("<posOffset>{}</posOffset>", e(v))
            } else {
                format!("<align>{}</align>", s.align[i])
            };
            format!("<{tag} relativeFrom=\"{}\">{what}</{tag}>", s.from[i])
        };
        let wrap = match s.wrap {
            "none" | "behind" => "<wrapNone/>".to_owned(),
            "topAndBottom" => "<wrapTopAndBottom/>".to_owned(),
            "left" | "right" => format!("<wrapSquare wrapText=\"{}\"/>", s.wrap),
            _ => "<wrapSquare wrapText=\"bothSides\"/>".to_owned(),
        };
        format!(
            "<drawing><anchor distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" relativeHeight=\"{n}\" behindDoc=\"{}\">{}{}<extent cx=\"{}\" cy=\"{}\"/>{wrap}<docPr id=\"{n}\" name=\"\" descr=\"{alt}\"/><graphic><graphicData>{inner}</graphicData></graphic></anchor></drawing>",
            u8::from(s.wrap == "behind"),
            place("positionH", 0, s.x),
            place("positionV", 1, s.y),
            e(w),
            e(h)
        )
    }

    /// 一张图，`size` 是磅。没有文件头的 WMF 在这里补上。
    pub fn image(&mut self, b: &[u8], size: (f64, f64), spot: Option<Spot>, alt: &str) -> String {
        let made;
        let bare = b.starts_with(&[1, 0, 9, 0]) || b.starts_with(&[2, 0, 9, 0]);
        let b = if bare {
            made = escher::with_size(size.0 * 20.0, size.1 * 20.0, b);
            &made
        } else {
            b
        };
        let id = self.media(b);
        let (w, h) = size;
        let inner = format!(
            "<pic><blipFill><blip r:embed=\"{id}\"/><stretch><fillRect/></stretch></blipFill><spPr><xfrm><off x=\"0\" y=\"0\"/><ext cx=\"{:.0}\" cy=\"{:.0}\"/></xfrm><prstGeom prst=\"rect\"/></spPr></pic>",
            w * EMU,
            h * EMU
        );
        let d = self.drawing(&inner, size, spot, alt);
        run(&Look::default(), &d)
    }

    /// 一个文本框，`body` 是写好的段落。
    pub fn frame(
        &mut self,
        body: &str,
        size: (f64, f64),
        spot: Option<Spot>,
        edge: Option<&Edge>,
        back: Option<Rgb>,
        pad: f64,
    ) -> String {
        let (w, h) = size;
        let pen = edge.map_or("<ln><noFill/></ln>".to_owned(), |e| {
            format!(
                "<ln w=\"{:.0}\"><solidFill><srgbClr val=\"{}\"/></solidFill></ln>",
                e.width.max(0.25) * EMU,
                hex(e.color)
            )
        });
        let fill = back.map_or("<noFill/>".to_owned(), |c| {
            format!("<solidFill><srgbClr val=\"{}\"/></solidFill>", hex(c))
        });
        let p = (pad * EMU).round();
        let inner = format!(
            "<sp><spPr><xfrm><off x=\"0\" y=\"0\"/><ext cx=\"{:.0}\" cy=\"{:.0}\"/></xfrm><prstGeom prst=\"rect\"/>{fill}{pen}</spPr><txbx><txbxContent>{body}</txbxContent></txbx><bodyPr lIns=\"{p}\" tIns=\"{p}\" rIns=\"{p}\" bIns=\"{p}\"/></sp>",
            w * EMU,
            h * EMU
        );
        let d = self.drawing(&inner, size, spot, "");
        run(&Look::default(), &d)
    }

    /// 脚注（0）或者尾注（1）：`body` 是写好的段落，返回正文里的记号。
    /// `mark` 是自己写的记号，没有就自动编号。
    pub fn note(&mut self, which: usize, body: &str, look: &Look, mark: Option<&str>) -> String {
        let name = ["footnote", "endnote"][which];
        self.noted[which] += 1;
        let id = self.noted[which];
        let _ = write!(self.notes[which], "<{name} id=\"{id}\">{body}</{name}>");
        let custom = mark.map_or(String::new(), |_| " customMarkFollows=\"1\"".to_owned());
        let shown = mark.map_or(String::new(), words);
        let mut look = look.clone();
        look.rise = 1;
        run(
            &look,
            &format!("<{name}Reference id=\"{id}\"{custom}/>{shown}"),
        )
    }

    /// 一条批注，返回正文里的记号。
    pub fn comment(&mut self, body: &str) -> String {
        self.count += 1;
        let n = self.count;
        let _ = write!(self.said, "<comment id=\"{n}\">{body}</comment>");
        format!(
            "<commentRangeStart id=\"{n}\"/><commentRangeEnd id=\"{n}\"/><r><commentReference id=\"{n}\"/></r>"
        )
    }

    /// 脚注、尾注的正文放进哪个零件。
    pub fn note_part(which: usize) -> &'static str {
        ["word/footnotes.xml", "word/endnotes.xml"][which]
    }

    /// 页眉（0）或者页脚（1）：先用 [`Book::band`] 要到零件的名字，写好以后交回来。
    pub fn band(&mut self, which: usize) -> String {
        self.count += 1;
        format!("word/{}{}.xml", ["header", "footer"][which], self.count)
    }

    /// `kind`：`default`、`first`、`even`。返回节里的引用。
    pub fn hang(&mut self, which: usize, path: &str, kind: &str, body: &str) -> String {
        let (tag, name) = [("hdr", "header"), ("ftr", "footer")][which];
        self.parts.put(path, format!("<{tag} {NS}>{body}</{tag}>"));
        let id = self.parts.link(DOC, name, path);
        format!("<{name}Reference type=\"{kind}\" r:id=\"{id}\"/>")
    }

    pub fn link(&mut self, to: &str, inner: &str) -> String {
        if let Some(at) = to.strip_prefix('#') {
            return format!("<hyperlink anchor=\"{}\">{inner}</hyperlink>", escape(at));
        }
        let part = self.here().to_owned();
        let id = self.parts.external(&part, "hyperlink", to);
        format!("<hyperlink r:id=\"{id}\">{inner}</hyperlink>")
    }

    pub fn bookmark(&mut self, name: &str) -> String {
        self.count += 1;
        let n = self.count;
        format!(
            "<bookmarkStart id=\"{n}\" name=\"{}\"/><bookmarkEnd id=\"{n}\"/>",
            escape(name)
        )
    }

    pub fn finish(mut self, body: &str) -> Package {
        self.parts.put(
            DOC,
            format!("<document {NS}><body>{body}</body></document>"),
        );
        let tab = if self.default_tab > 0.0 {
            format!("<defaultTabStop val=\"{}\"/>", tw(self.default_tab))
        } else {
            String::new()
        };
        let mark = |i: usize| {
            let (name, v) = (["footnotePr", "endnotePr"][i], self.marks[i]);
            if v.is_empty() {
                String::new()
            } else {
                format!("<{name}><numFmt val=\"{v}\"/></{name}>")
            }
        };
        let settings = format!(
            "<settings>{tab}{}{}{}<compat><compatSetting name=\"compatibilityMode\" val=\"15\"/></compat></settings>",
            if self.even {
                "<evenAndOddHeaders/>"
            } else {
                ""
            },
            mark(0),
            mark(1)
        );
        let styles = format!(
            "<styles><docDefaults><rPrDefault><rPr>{}</rPr></rPrDefault></docDefaults></styles>",
            self.base.xml()
        );
        let [foot, end] = std::mem::take(&mut self.notes);
        for (name, body) in [
            ("styles", styles),
            ("settings", settings),
            ("footnotes", format!("<footnotes {NS}>{foot}</footnotes>")),
            ("endnotes", format!("<endnotes {NS}>{end}</endnotes>")),
            (
                "comments",
                format!("<comments {NS}>{}</comments>", self.said),
            ),
        ] {
            let path = format!("word/{name}.xml");
            self.parts.put(&path, body);
            self.parts.link(DOC, name, &path);
        }
        self.parts.link("", "officeDocument", DOC);
        self.parts.finish()
    }
}

/// 表格的一格。
#[derive(Clone, Debug, Default)]
pub struct Cell {
    /// 写好的段落，至少要有一段。
    pub body: String,
    pub cols: usize,
    /// 往下合并的：1 是头一格，2 是接着上面的。
    pub merge: u8,
    pub edges: Edges,
    pub back: Option<Rgb>,
    /// `top`、`center`、`bottom`。
    pub stand: &'static str,
    /// 竖排。
    pub upright: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// 多高（磅），`true` 是正好这么高。
    pub tall: Option<(f64, bool)>,
    /// 每页都重复的表头。
    pub head: bool,
}

/// 一张表：每列多宽（磅）、靠哪边、缩进多少。
pub fn table(widths: &[f64], rows: &[Row], align: &str, indent: f64, pad: [f64; 2]) -> String {
    let total: f64 = widths.iter().sum();
    let mut o = format!(
        "<tbl><tblPr><tblW w=\"{}\" type=\"dxa\"/><jc val=\"{}\"/><tblInd w=\"{}\" type=\"dxa\"/><tblLayout type=\"fixed\"/><tblCellMar><left w=\"{}\" type=\"dxa\"/><right w=\"{}\" type=\"dxa\"/></tblCellMar></tblPr><tblGrid>",
        tw(total),
        if align.is_empty() { "left" } else { align },
        tw(indent),
        tw(pad[0]),
        tw(pad[1])
    );
    for w in widths {
        let _ = write!(o, "<gridCol w=\"{}\"/>", tw(*w));
    }
    o.push_str("</tblGrid>");
    for r in rows {
        o.push_str("<tr><trPr>");
        if let Some((v, exact)) = r.tall {
            let _ = write!(
                o,
                "<trHeight val=\"{}\" hRule=\"{}\"/>",
                tw(v),
                if exact { "exact" } else { "atLeast" }
            );
        }
        if r.head {
            o.push_str("<tblHeader/>");
        }
        o.push_str("</trPr>");
        let mut at = 0;
        for c in &r.cells {
            let span = c.cols.max(1);
            let wide: f64 = widths.iter().skip(at).take(span).sum();
            at += span;
            let _ = write!(o, "<tc><tcPr><tcW w=\"{}\" type=\"dxa\"/>", tw(wide));
            if span > 1 {
                let _ = write!(o, "<gridSpan val=\"{span}\"/>");
            }
            match c.merge {
                0 => {}
                1 => o.push_str("<vMerge val=\"restart\"/>"),
                _ => o.push_str("<vMerge/>"),
            }
            o.push_str("<tcBorders>");
            for (name, e) in SIDES.iter().zip(&c.edges) {
                match e {
                    Some(e) => o.push_str(&e.xml(name, 0.0)),
                    None => {
                        let _ = write!(o, "<{name} val=\"nil\"/>");
                    }
                }
            }
            o.push_str("</tcBorders>");
            if let Some(b) = c.back {
                let _ = write!(o, "<shd val=\"clear\" fill=\"{}\"/>", hex(b));
            }
            if !c.stand.is_empty() {
                let _ = write!(o, "<vAlign val=\"{}\"/>", c.stand);
            }
            if c.upright {
                o.push_str("<textDirection val=\"tbRl\"/>");
            }
            o.push_str("</tcPr>");
            o.push_str(if c.body.is_empty() { "<p/>" } else { &c.body });
            o.push_str("</tc>");
        }
        o.push_str("</tr>");
    }
    o + "</tbl>"
}
