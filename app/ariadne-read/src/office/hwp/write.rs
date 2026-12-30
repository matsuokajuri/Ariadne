//! 模型写成 Word 的零件。

use std::collections::HashMap;
use std::fmt::Write;

use super::super::draw::{EMU, web_kind};
use super::super::old::{NS, Parts};
use super::super::xml::{Package, escape};
use super::{
    Bit, Cell, CharLook, Columns, Count, Counted, Doc, Edge, Form, Frame, Image, Line, Listed,
    Object, Page, PageNumber, Paint, Para, Rgb, Shape, Step, Table, Thing, Way, What, eq,
};

const DOC: &str = "word/document.xml";
/// 圆点的编号排在数字编号的后面。
const DOTS: usize = 10_000;
/// 标题的编号和正文里的编号各数各的，写成另外一套。
const OUTLINE: usize = 5_000;

pub fn package(d: &Doc) -> Package {
    let mut w = Writer {
        d,
        parts: Parts::default(),
        part: DOC.to_owned(),
        pictures: HashMap::new(),
        notes: Default::default(),
        count: 0,
        heads: 0,
        remarks: String::new(),
        marks: 0,
        looks: HashMap::new(),
        even: false,
        deep: 0,
        outline: 0,
        aside: (0.0, 0.0),
        room: 400.0,
        rules: Default::default(),
        lacks: Vec::new(),
    };
    w.even = d.sections.iter().flatten().any(|p| {
        p.bits.iter().any(|b| match &b.what {
            What::Head(_, which, ..) => *which != 0,
            What::PageNumber(n) => n.at > 6,
            What::Page(p) => {
                p.borders.iter().any(|b| b.0 != 0) || p.masters.iter().any(|m| m.0 != 0)
            }
            _ => false,
        })
    });
    let body = w.body();
    w.finish(&body)
}

struct Writer<'a> {
    d: &'a Doc,
    parts: Parts,
    /// 正在写哪个零件。
    part: String,
    /// 图在每个零件里的编号。
    pictures: HashMap<(String, usize), String>,
    notes: [String; 2],
    count: usize,
    heads: usize,
    remarks: String,
    /// 书签、批注用到几号了。
    marks: usize,
    looks: HashMap<(usize, usize), String>,
    even: bool,
    deep: usize,
    /// 这一节的大纲编号。
    outline: usize,
    /// 表格的说明和表格一样宽：左右各让出多少。
    aside: (f64, f64),
    /// 现在能用的宽度。
    room: f64,
    rules: [super::NoteLook; 2],
    lacks: Vec<String>,
}

/// 一条页眉或者页脚：里面的字靠上、居中还是靠下，和它的内容。
type Band<'a> = (u8, &'a [Para]);

/// 写到这一节时，哪些规矩在起作用。
#[derive(Clone, Default)]
struct State<'a> {
    page: Page,
    columns: Columns,
    /// 页眉、页脚：奇数页、偶数页。
    heads: [[Option<Band<'a>>; 2]; 2],
    number: Option<PageNumber>,
    /// 首页不显示的。
    hide: u32,
    start: u32,
    kind: &'static str,
}

fn twips(v: f64) -> i64 {
    (v * 20.0).round() as i64
}

fn emu(v: f64) -> i64 {
    (v * EMU).round() as i64
}

fn hex(c: Rgb) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// 边框，Word 的写法；三股的线 Word 说的是一股多粗。
fn border(name: &str, e: &Edge, space: f64) -> String {
    if e.kind.is_empty() {
        return format!("<{name} val=\"nil\"/>");
    }
    let many = matches!(
        e.kind,
        "double"
            | "doubleWave"
            | "thinThickSmallGap"
            | "thickThinSmallGap"
            | "thinThickThinSmallGap"
    );
    let w = if many { e.width / 3.0 } else { e.width };
    format!(
        "<{name} val=\"{}\" sz=\"{:.2}\" space=\"{:.2}\" color=\"{}\"/>",
        e.kind,
        w * 8.0,
        space,
        hex(e.color)
    )
}

/// 文字属于哪一种；空格跟着前面的。
fn script(c: char) -> Option<usize> {
    Some(match c as u32 {
        0x20 | 0xA0 | 0x2002 => return None,
        0xAC00..=0xD7FF | 0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F => 0,
        0..=0x24F | 0x1E00..=0x1EFF => 1,
        0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x2_0000..=0x3_FFFF => 2,
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => 3,
        0x370..=0x3FF | 0x2000..=0x2FFF | 0x3000..=0x303F | 0x3200..=0x33FF | 0xFF00..=0xFF65 => 5,
        0xE000..=0xF8FF => 6,
        _ => 4,
    })
}

impl<'a> Writer<'a> {
    fn finish(mut self, body: &str) -> Package {
        self.parts.put(
            DOC,
            format!("<document {NS}><body>{body}</body></document>"),
        );
        let numbers = self.numbering();
        for (name, body) in [
            ("numbering", format!("<numbering {NS}>{numbers}</numbering>")),
            (
                "styles",
                "<styles><docDefaults><rPrDefault><rPr><sz val=\"20\"/></rPr></rPrDefault></docDefaults></styles>".to_owned(),
            ),
            (
                "settings",
                format!(
                    "<settings>{}{}<compat><hangulDocument/><doNotUseHTMLParagraphAutoSpacing/><noCellGap/><compatSetting name=\"compatibilityMode\" val=\"15\"/></compat><themeFontLang eastAsia=\"ko-KR\"/></settings>",
                    self.d
                        .sections
                        .iter()
                        .flatten()
                        .flat_map(|p| &p.bits)
                        .find_map(|b| match &b.what {
                            What::Page(p) if p.tab > 0.0 => Some(p.tab),
                            _ => None,
                        })
                        .map(|t| format!("<defaultTabStop val=\"{}\"/>", twips(t)))
                        .unwrap_or_default(),
                    if self.even { "<evenAndOddHeaders/>" } else { "" },
                ),
            ),
            (
                "footnotes",
                format!("<footnotes {NS}>{}</footnotes>", self.notes[0]),
            ),
            (
                "endnotes",
                format!("<endnotes {NS}>{}</endnotes>", self.notes[1]),
            ),
            (
                "comments",
                format!("<comments {NS}>{}</comments>", self.remarks),
            ),
        ] {
            if name == "comments" && self.remarks.is_empty() {
                continue;
            }
            let path = format!("word/{name}.xml");
            self.parts.put(&path, body);
            self.parts.link(DOC, name, &path);
        }
        self.parts.link("", "officeDocument", DOC);
        self.lacks.dedup();
        self.parts.lacks = self.lacks;
        self.parts.finish()
    }

    // ---- 编号 ----

    fn numbering(&mut self) -> String {
        let d = self.d;
        self.part = "word/numbering.xml".into();
        let (mut head, mut all, mut use_) = (String::new(), String::new(), String::new());
        for (i, levels) in d.numbers.iter().enumerate().take(OUTLINE - 1) {
            let _ = write!(all, "<abstractNum abstractNumId=\"{i}\">");
            for (n, l) in levels.iter().enumerate().take(9) {
                // “^1”是第一级的号；“^n”是从第一级到这一级，“^N”后面再带一点。
                let path = |dot: &str| {
                    let v: Vec<String> = (1..=n + 1).map(|k| format!("%{k}")).collect();
                    v.join(".") + dot
                };
                let mut text = l.text.replace("^n", &path("")).replace("^N", &path("."));
                for k in 1..=9 {
                    text = text.replace(&format!("^{k}"), &format!("%{k}"));
                }
                if !text.is_empty() {
                    text.push(gap(l.gap, l.fixed));
                }
                let look = l.look.map(|c| self.look(c, 1)).unwrap_or_default();
                let _ = write!(
                    all,
                    "<lvl ilvl=\"{n}\"><start val=\"{}\"/><numFmt val=\"{}\"/><suff val=\"nothing\"/><lvlText val=\"{}\"/><rPr>{look}</rPr></lvl>",
                    l.start,
                    l.format,
                    escape(&text)
                );
            }
            all.push_str("</abstractNum>");
            let _ = write!(
                use_,
                "<num numId=\"{}\"><abstractNumId val=\"{i}\"/></num>",
                i + 1
            );
        }
        // 标题的那一套，每一级的样子照抄。
        for i in 0..d.numbers.len().min(OUTLINE - 1) {
            let (id, from) = (OUTLINE + i, format!("abstractNumId=\"{i}\">"));
            let Some(at) = all.find(&from) else { continue };
            let body = &all[at + from.len()..];
            let body = body[..body.find("</abstractNum>").unwrap_or(0)].to_owned();
            let _ = write!(
                all,
                "<abstractNum abstractNumId=\"{id}\">{body}</abstractNum>"
            );
            let _ = write!(
                use_,
                "<num numId=\"{}\"><abstractNumId val=\"{id}\"/></num>",
                id + 1
            );
        }
        for (i, b) in d.bullets.iter().enumerate() {
            let look = b.look.map(|c| self.look(c, 5)).unwrap_or_default();
            // 图片做的圆点；图片取不出来，写成平常的圆点。
            let picture = b.image.as_ref().and_then(|p| self.media(p));
            let mut pic = String::new();
            if let Some(id) = picture {
                let _ = write!(
                    head,
                    "<numPicBullet numPicBulletId=\"{i}\"><pict><shape><imagedata r:id=\"{id}\"/></shape></pict></numPicBullet>"
                );
                pic = format!("<lvlPicBulletId val=\"{i}\"/>");
            }
            let mark = if b.mark.is_empty() || b.image.is_some() {
                "\u{2022}"
            } else {
                &b.mark
            };
            let _ = write!(all, "<abstractNum abstractNumId=\"{}\">", DOTS + i);
            for n in 0..9 {
                let _ = write!(
                    all,
                    "<lvl ilvl=\"{n}\"><start val=\"1\"/><numFmt val=\"bullet\"/><suff val=\"nothing\"/><lvlText val=\"{}\u{2002}\"/>{pic}<rPr>{look}</rPr></lvl>",
                    escape(mark)
                );
            }
            all.push_str("</abstractNum>");
            let _ = write!(
                use_,
                "<num numId=\"{0}\"><abstractNumId val=\"{0}\"/></num>",
                DOTS + i
            );
        }
        head + &all + &use_
    }

    // ---- 分节 ----

    fn body(&mut self) -> String {
        let d = self.d;
        let mut out = String::new();
        let mut now = State::default();
        let mut start = Some(d.start).filter(|n| *n > 1);
        for (i, paras) in d.sections.iter().enumerate() {
            if i > 0 {
                out.push_str(&self.section(&now));
                now.hide = 0;
                now.start = 0;
            }
            now.kind = "nextPage";
            for (k, p) in paras.iter().enumerate() {
                let has = |f: &dyn Fn(&What) -> bool| p.bits.iter().any(|b| f(&b.what));
                if k > 0 {
                    // 中途换分栏：同一页上接着排。
                    if has(&|w| matches!(w, What::Columns(_))) {
                        out.push_str(&self.section(&now));
                        now.hide = 0;
                        now.start = 0;
                        now.kind = if p.breaks & 4 != 0 {
                            "nextPage"
                        } else {
                            "continuous"
                        };
                    } else if p.breaks & 4 != 0
                        && has(&|w| {
                            matches!(
                                w,
                                What::Head(..)
                                    | What::Hide(_)
                                    | What::PageNumber(_)
                                    | What::Restart(_)
                            )
                        })
                    {
                        // 从新的一页起换页眉、隐藏页码，Word 只能分一节来做。
                        out.push_str(&self.section(&now));
                        now.hide = 0;
                        now.start = 0;
                        now.kind = "nextPage";
                    }
                }
                for b in &p.bits {
                    match &b.what {
                        What::Page(p) => {
                            now.page = (**p).clone();
                            now.hide |= p.hide;
                            now.start = match start.take() {
                                Some(n) if p.start == 0 => n,
                                _ => p.start,
                            };
                            self.outline = p.outline;
                            self.rules = p.notes.clone();
                        }
                        What::Columns(c) => now.columns = c.clone(),
                        What::Head(foot, which, vert, v) => {
                            let slot = &mut now.heads[usize::from(*foot)];
                            if *which != 1 {
                                slot[0] = Some((*vert, v));
                            }
                            if *which != 2 {
                                slot[1] = Some((*vert, v));
                            }
                        }
                        What::PageNumber(n) => now.number = Some(n.clone()).filter(|n| n.at > 0),
                        What::Hide(h) => now.hide |= h,
                        What::Restart(n) => now.start = *n,
                        _ => {}
                    }
                }
                self.room = room(&now);
                // 分节的地方已经换了页。
                let turned = k == 0 || out.ends_with("</sectPr>");
                out.push_str(&self.para(p, turned));
            }
        }
        out.push_str(&self.section(&now));
        out
    }

    fn section(&mut self, s: &State<'a>) -> String {
        let p = &s.page;
        let mut out = String::from("<sectPr>");
        let kinds: &[&str] = if self.even {
            &["default", "even"]
        } else {
            &["default"]
        };
        for (even, kind) in kinds.iter().enumerate() {
            for foot in [false, true] {
                if let Some(id) = self.head(s, foot, even == 1, 0) {
                    let tag = if foot { "footer" } else { "header" };
                    let _ = write!(out, "<{tag}Reference type=\"{kind}\" r:id=\"{id}\"/>");
                }
            }
        }
        if s.hide != 0 {
            out.push_str("<titlePg/>");
            for foot in [false, true] {
                if let Some(id) = self.head(s, foot, false, s.hide) {
                    let tag = if foot { "footer" } else { "header" };
                    let _ = write!(out, "<{tag}Reference type=\"first\" r:id=\"{id}\"/>");
                }
            }
        }
        for (i, tag) in ["footnotePr", "endnotePr"].iter().enumerate() {
            let n = &p.notes[i];
            let _ = write!(
                out,
                "<{tag}><pos val=\"{}\"/><numFmt val=\"{}\"/><numStart val=\"{}\"/><numRestart val=\"{}\"/></{tag}>",
                match (i, n.here) {
                    (0, _) => "pageBottom",
                    (_, true) => "sectEnd",
                    _ => "docEnd",
                },
                if n.format.is_empty() {
                    "decimal"
                } else {
                    n.format
                },
                n.start.max(1),
                match n.restart {
                    1 => "eachSect",
                    2 => "eachPage",
                    _ => "continuous",
                }
            );
        }
        let (w, h) = if p.width > 0.0 && p.height > 0.0 {
            (p.width, p.height)
        } else {
            (595.28, 841.89)
        };
        let _ = write!(
            out,
            "<type val=\"{}\"/><pgSz w=\"{}\" h=\"{}\"/><pgMar top=\"{}\" right=\"{}\" bottom=\"{}\" left=\"{}\" header=\"{}\" footer=\"{}\" gutter=\"{}\"/>",
            s.kind,
            twips(w),
            twips(h),
            twips(p.top + p.head),
            twips(p.right),
            twips(p.bottom + p.foot),
            twips(p.left),
            twips(p.top),
            twips(p.bottom),
            twips(p.gutter)
        );
        let format = s.number.as_ref().map_or("decimal", |n| n.format);
        let _ = write!(out, "<pgNumType fmt=\"{format}\"");
        if s.start > 0 {
            let _ = write!(out, " start=\"{}\"", s.start);
        }
        out.push_str("/>");
        let c = &s.columns;
        if c.count > 1 {
            let _ = write!(
                out,
                "<cols num=\"{}\" space=\"{}\" sep=\"{}\" level=\"{}\"",
                c.count,
                twips(c.gap),
                u8::from(!c.line.kind.is_empty()),
                u8::from(c.level)
            );
            if c.each.is_empty() {
                out.push_str("/>");
            } else {
                // 文件里只是比例，照能用的宽度分。
                let sum: f64 = c.each.iter().map(|e| e.0 + e.1).sum();
                let k = (w - p.left - p.right - p.gutter) / sum.max(0.01);
                out.push_str(" equalWidth=\"0\">");
                for (a, b) in &c.each {
                    let _ = write!(
                        out,
                        "<col w=\"{}\" space=\"{}\"/>",
                        twips(a * k),
                        twips(b * k)
                    );
                }
                out.push_str("</cols>");
            }
        }
        if c.rtl {
            out.push_str("<bidi/>");
        }
        if p.upright {
            out.push_str("<textDirection val=\"tbRl\"/>");
        }
        if let Some((by, far, from, again)) = p.lines {
            let _ = write!(
                out,
                "<lnNumType countBy=\"{by}\" start=\"{}\" distance=\"{}\" restart=\"{}\"/>",
                from.saturating_sub(1),
                twips(far),
                match again {
                    1 => "newSection",
                    2 => "newPage",
                    _ => "continuous",
                }
            );
        }
        out.push_str("</sectPr>");
        out
    }

    /// 页眉或者页脚；底版、页面的边框和底、页码也放在这里。`hide` 是不显示的。
    fn head(&mut self, s: &State<'a>, foot: bool, even: bool, hide: u32) -> Option<String> {
        let p = &s.page;
        self.heads += 1;
        let tag = if foot { "footer" } else { "header" };
        let path = format!("word/{tag}{}.xml", self.heads);
        let was = std::mem::replace(&mut self.part, path.clone());
        let old = std::mem::replace(&mut self.room, p.width - p.left - p.right - p.gutter);
        let mut out = String::new();
        let mine = |which: u8| which == 0 || (which == 1) == even;
        if !foot {
            for (_, id, paper, pad) in p.borders.iter().filter(|b| mine(b.0)) {
                if let Some(f) = self.d.frame(*id) {
                    out.push_str(&self.backing(p, f, *paper, *pad, hide));
                }
            }
            if hide & 4 == 0 {
                for (_, v) in p.masters.iter().filter(|m| mine(m.0)) {
                    out.push_str(&self.master(p, v));
                }
            }
        }
        if let Some(n) = s
            .number
            .as_ref()
            .filter(|n| hide & 32 == 0 && matches!(n.at, 1..=3 | 7 | 9) != foot)
        {
            out.push_str(&numbered(p, n, even));
        }
        if !out.is_empty() {
            // 浮动的都挂在一个不占地方的段落上。
            out = format!("<p><pPr><spacing line=\"2\" lineRule=\"exact\"/></pPr>{out}</p>");
        }
        let high = if foot { p.foot } else { p.head };
        let own = s.heads[usize::from(foot)][usize::from(even)]
            .filter(|_| hide & if foot { 2 } else { 1 } == 0 && high > 0.0);
        if let Some((_, v)) = own {
            for x in v {
                out.push_str(&self.para(x, true));
            }
        }
        self.room = old;
        self.part = was;
        if out.is_empty() {
            // 首页什么都不显示，也得有一份空的。
            if hide == 0 {
                return None;
            }
            out.push_str("<p/>");
        }
        // 页脚从正文的下沿往下排，页眉从上边距往下排，都占满自己的那一块。
        let body = own.map_or(String::new(), |(vert, _)| {
            let vert = ["start", "center", "end"][usize::from(vert.min(2))];
            format!("<band min=\"{}\" vert=\"{vert}\"/>", twips(high))
        });
        let t = if foot { "ftr" } else { "hdr" };
        self.parts
            .put(&path, format!("<{t} {NS}>{body}{out}</{t}>"));
        Some(self.parts.link(DOC, tag, &path))
    }

    /// 页面的底和边框，垫在最下面。
    fn backing(&mut self, p: &Page, f: &Frame, paper: bool, pad: [f64; 4], hide: u32) -> String {
        let (x, y, w, h) = if paper {
            (0.0, 0.0, p.width, p.height)
        } else {
            (
                p.left,
                p.top + p.head,
                p.width - p.left - p.right,
                p.height - p.top - p.bottom - p.head - p.foot,
            )
        };
        let mut out = String::new();
        let mut put = |me: &mut Self, at: [f64; 4], inner: &str| {
            me.marks += 1;
            let _ = write!(
                out,
                "<r><drawing><anchor relativeHeight=\"0\" behindDoc=\"1\" paper=\"1\"><positionH relativeFrom=\"page\"><posOffset>{}</posOffset></positionH><positionV relativeFrom=\"page\"><posOffset>{}</posOffset></positionV><extent cx=\"{}\" cy=\"{}\"/><wrapNone/><docPr id=\"{}\" name=\"\"/><graphic><graphicData>{inner}</graphicData></graphic></anchor></drawing></r>",
                emu(at[0]),
                emu(at[1]),
                emu(at[2]),
                emu(at[3]),
                me.marks
            );
        };
        if hide & 16 == 0 && f.fill != Paint::None {
            let fill = self.fill(&f.fill);
            let s = format!(
                "<sp><spPr>{}<prstGeom prst=\"rect\"/>{fill}<ln><noFill/></ln></spPr></sp>",
                xfrm(0.0, 0.0, p.width, p.height, 0.0, [false; 2])
            );
            put(self, [0.0, 0.0, p.width, p.height], &s);
        }
        if hide & 8 != 0 {
            return out;
        }
        // 离纸边往里缩，离正文往外扩。
        let k = if paper { 1.0 } else { -1.0 };
        let (l, r) = (x + pad[0] * k, x + w - pad[1] * k);
        let (t, b) = (y + pad[2] * k, y + h - pad[3] * k);
        for (i, e) in f.edges.iter().enumerate() {
            if e.kind.is_empty() {
                continue;
            }
            let (x, y, w, h) = match i {
                0 => (l, t, 0.0, b - t),
                1 => (r, t, 0.0, b - t),
                2 => (l, t, r - l, 0.0),
                _ => (l, b, r - l, 0.0),
            };
            let s = format!(
                "<sp><spPr>{}<prstGeom prst=\"line\"/><noFill/>{}</spPr></sp>",
                xfrm(0.0, 0.0, w, h, 0.0, [false; 2]),
                line(e, [("", 0); 2])
            );
            put(self, [x, y, w, h], &s);
        }
        out
    }

    /// 底版：贴着纸摆的图形直接摆，文字放进和版心一样大的框。
    fn master(&mut self, p: &Page, v: &[Para]) -> String {
        let mut out = String::new();
        let mut words = Vec::new();
        for q in v {
            let mut rest = q.clone();
            rest.bits.retain(|b| match &b.what {
                What::Object(o) if !o.inline => {
                    let mut o = (**o).clone();
                    o.wrap = 2;
                    out.push_str(&self.float(&o));
                    false
                }
                _ => true,
            });
            if rest
                .bits
                .iter()
                .any(|b| !matches!(&b.what, What::Text(t) if t.trim().is_empty()))
            {
                words.push(rest);
            }
        }
        if !words.is_empty() {
            let text: String = words.iter().map(|q| self.para(q, true)).collect();
            let (w, h) = (
                p.width - p.left - p.right,
                p.height - p.top - p.bottom - p.head - p.foot,
            );
            out.push_str(&floating(
                [p.left, p.top + p.head, w, h],
                true,
                &format!(
                    "<sp><spPr>{}<prstGeom prst=\"rect\"/><noFill/><ln><noFill/></ln></spPr><txbx><txbxContent>{text}</txbxContent></txbx><bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"/></sp>",
                    xfrm(0.0, 0.0, w, h, 0.0, [false; 2])
                ),
            ));
        }
        out
    }

    // ---- 段落 ----

    /// `turned` 是已经在新的一页开头，不用再分页。
    fn para(&mut self, p: &Para, turned: bool) -> String {
        if self.deep > 40 {
            return String::new();
        }
        self.deep += 1;
        let out = self.pieces(p, turned);
        self.deep -= 1;
        out
    }

    fn pieces(&mut self, p: &Para, turned: bool) -> String {
        // 段落里只有对象、没有字的，对象自己占一块。
        let objects: Vec<&Object> = p
            .bits
            .iter()
            .filter_map(|b| match &b.what {
                What::Object(o) => Some(&**o),
                _ => None,
            })
            .collect();
        let bare = !p.bits.iter().any(|b| match &b.what {
            What::Text(t) => !t.trim().is_empty(),
            What::Count(_) | What::Note(..) | What::Ring(..) | What::Ruby(..) => true,
            _ => false,
        });
        let flows = |o: &Object| {
            matches!(o.what, Thing::Table(_))
                && !o.inline
                && o.wrap == 1
                && o.y.from == 3
                && o.x.from != 0
        };
        let alone = bare && objects.len() == 1 && objects[0].inline;
        let mut before = String::new();
        let mut after = String::new();
        let mut runs = String::new();
        // 域、链接没合上的，段落末尾一起合。
        let mut open: Vec<bool> = Vec::new();
        let mut first = None;
        for b in &p.bits {
            if first.is_none() && matches!(b.what, What::Text(_)) {
                first = Some(b.look);
            }
            let s = match &b.what {
                What::Text(t) => self.words(t, b),
                What::Tab => self.run(b.look, 1, "<tab/>"),
                What::Break => self.run(b.look, 1, "<br/>"),
                What::Object(o) if flows(o) => {
                    before.push_str(&self.block(o, p));
                    continue;
                }
                What::Object(o) if alone && self.stands(o) => {
                    after.push_str(&self.block(o, p));
                    continue;
                }
                What::Object(o) if o.inline => self.inline(o, b.look),
                What::Object(o) => self.float(o),
                What::Note(end, v) => self.note(*end, v, b.look),
                What::Count(c) => self.counted(c, b.look),
                What::Mark(name) => {
                    self.marks += 1;
                    format!(
                        "<bookmarkStart id=\"{0}\" name=\"{1}\"/><bookmarkEnd id=\"{0}\"/>",
                        self.marks,
                        escape(name)
                    )
                }
                What::Begin(to) => {
                    open.push(to.is_some());
                    match to {
                        Some(t) => match t.strip_prefix('#') {
                            Some(at) => format!("<hyperlink anchor=\"{}\">", escape(at)),
                            None => {
                                let part = self.part.clone();
                                let id = self.parts.external(&part, "hyperlink", t);
                                format!("<hyperlink r:id=\"{id}\">")
                            }
                        },
                        None => continue,
                    }
                }
                What::End => match open.pop() {
                    Some(true) => "</hyperlink>".into(),
                    _ => continue,
                },
                What::Ruby(a, b_) => {
                    let one = |me: &mut Self, s: &str| me.words(s, b);
                    let (base, mut top) = (one(self, a), one(self, b_));
                    let half = self
                        .d
                        .chars
                        .get(b.look)
                        .map_or(10.0, |c| (c.size * 2.0 * 0.5).round());
                    // 注音的字小一半。
                    let mut at = 0;
                    while let Some(i) = top[at..].find("<sz val=\"") {
                        let from = at + i + 9;
                        let to = top[from..].find('"').map_or(top.len(), |n| from + n);
                        top.replace_range(from..to, &half.to_string());
                        at = from;
                    }
                    format!(
                        "<r><ruby><rubyPr><rubyAlign val=\"center\"/><hps val=\"{half}\"/><hpsBaseText val=\"{}\"/></rubyPr><rt>{top}</rt><rubyBase>{base}</rubyBase></ruby></r>",
                        half * 2.0
                    )
                }
                What::Ring(t, ring) => self.ring(t, *ring, b.look),
                What::Remark(v) => self.remark(v),
                _ => continue,
            };
            runs.push_str(&match b.change {
                Some((gone, who)) => {
                    let (name, at) = self.d.authors.get(who).cloned().unwrap_or_default();
                    self.marks += 1;
                    let (tag, s) = if gone {
                        (
                            "del",
                            s.replace("<t>", "<delText>").replace("</t>", "</delText>"),
                        )
                    } else {
                        ("ins", s)
                    };
                    format!(
                        "<{tag} id=\"{}\" author=\"{}\" date=\"{}\">{s}</{tag}>",
                        self.marks,
                        escape(&name),
                        escape(&at)
                    )
                }
                None => s,
            });
        }
        for o in open.into_iter().rev() {
            if o {
                runs.push_str("</hyperlink>");
            }
        }
        let mut breaks = String::new();
        if !turned {
            if p.breaks & 4 != 0 {
                breaks.push_str("<pageBreakBefore/>");
            } else if p.breaks & 8 != 0 {
                breaks.push_str("<columnBreakBefore/>");
            }
        }
        let first = first.unwrap_or(p.tail);
        let mut out = String::new();
        if !before.is_empty() || !after.is_empty() {
            if !breaks.is_empty() {
                let _ = write!(
                    out,
                    "<p><pPr>{breaks}<spacing line=\"2\" lineRule=\"exact\"/></pPr></p>"
                );
                breaks.clear();
            }
            out.push_str(&before);
            if !after.is_empty() {
                out.push_str(&after);
                return out;
            }
        }
        let props = self.props(p, first, &breaks);
        let _ = write!(out, "<p><pPr>{props}</pPr>{runs}</p>");
        out
    }

    /// 单独一个的表格、图表能自己占一块，别的照样放在行里。
    fn stands(&self, o: &Object) -> bool {
        matches!(o.what, Thing::Table(_))
    }

    /// 段落的样子。
    fn props(&mut self, p: &Para, first: usize, extra: &str) -> String {
        let look = self.d.paras.get(p.look).cloned().unwrap_or_default();
        let mut out = String::from(extra);
        // 悬挂缩进：第一行在左边距，后面的往里缩。
        let start = look.left + self.aside.0;
        let (left, first_line) = if look.indent < 0.0 {
            (start - look.indent, look.indent)
        } else {
            (start, look.indent)
        };
        let _ = write!(
            out,
            "<jc val=\"{}\"/><ind left=\"{}\" right=\"{}\" ",
            look.align,
            twips(left),
            twips(look.right + self.aside.1)
        );
        let _ = if first_line < 0.0 {
            write!(out, "hanging=\"{}\"/>", twips(-first_line))
        } else {
            write!(out, "firstLine=\"{}\"/>", twips(first_line))
        };
        let (rule, value) = match look.line {
            Line::Times(k) => ("times", (k * 1000.0).round() as i64),
            Line::Fixed(v) => ("fixed", twips(v)),
            Line::Between(v) => ("between", twips(v)),
            Line::AtLeast(v) => ("least", twips(v)),
        };
        let _ = write!(
            out,
            "<spacing before=\"{}\" after=\"{}\" line=\"{value}\" lineRule=\"{rule}\"/>",
            twips(look.before),
            twips(look.after)
        );
        let (id, level) = match look.list {
            Listed::Outline(n) if self.outline > 0 => (OUTLINE + self.outline, n),
            Listed::Number(id, n) => (id, n),
            Listed::Bullet(id, n) => (if id > 0 { DOTS + id - 1 } else { 0 }, n),
            _ => (0, 0),
        };
        if id > 0 {
            let _ = write!(
                out,
                "<numPr><ilvl val=\"{level}\"/><numId val=\"{id}\"/></numPr>"
            );
        }
        if let Listed::Outline(n) = look.list {
            let _ = write!(out, "<outlineLvl val=\"{n}\"/>");
        }
        for (is, tag) in [
            (look.keep_next, "keepNext"),
            (look.keep_lines, "keepLines"),
            (look.page_before && extra.is_empty(), "pageBreakBefore"),
        ] {
            if is {
                let _ = write!(out, "<{tag}/>");
            }
        }
        if !look.widow {
            out.push_str("<widowControl val=\"0\"/>");
        }
        if !look.apart {
            out.push_str("<autoSpaceDE val=\"0\"/>");
        }
        // 不写就只在空格处断行。
        if look.loose {
            out.push_str("<wordWrap val=\"0\"/>");
        }
        if let Some(t) = self.d.tabs.get(look.tabs)
            && (!t.stops.is_empty() || t.right)
        {
            out.push_str("<tabs>");
            for (at, kind, lead) in &t.stops {
                let _ = write!(
                    out,
                    "<tab val=\"{kind}\" pos=\"{}\" leader=\"{lead}\"/>",
                    twips(*at)
                );
            }
            if t.right {
                let _ = write!(out, "<tab val=\"right\" pos=\"{}\"/>", twips(self.room));
            }
            out.push_str("</tabs>");
        }
        if let Some(f) = self.d.frame(look.frame) {
            if f.edges.iter().any(|e| !e.kind.is_empty()) {
                out.push_str("<pBdr>");
                for (i, n) in ["left", "right", "top", "bottom"].iter().enumerate() {
                    if !f.edges[i].kind.is_empty() {
                        out.push_str(&border(n, &f.edges[i], look.pad[i]));
                    }
                }
                out.push_str("</pBdr>");
            }
            if let Some(c) = flat(&f.fill) {
                let _ = write!(out, "<shd val=\"clear\" fill=\"{}\"/>", hex(c));
            }
        }
        let _ = write!(out, "<rPr>{}</rPr>", self.look(first, 0));
        out
    }

    fn run(&mut self, look: usize, script: usize, inner: &str) -> String {
        format!("<r><rPr>{}</rPr>{inner}</r>", self.look(look, script))
    }

    /// 一截文字，按文种分开写：七种文字的字体、字宽、字距各有各的。
    fn words(&mut self, t: &str, b: &Bit) -> String {
        let mut out = String::new();
        let mut now = None;
        let mut word = String::new();
        let mut put = |me: &mut Self, kind: Option<usize>, word: &mut String| {
            if word.is_empty() {
                return;
            }
            let mut look = me.look(b.look, kind.unwrap_or(1));
            if let Some(m) = b.mark {
                let _ = write!(look, "<shd val=\"clear\" fill=\"{}\"/>", hex(m));
            }
            let _ = write!(out, "<r><rPr>{look}</rPr><t>{}</t></r>", escape(word));
            word.clear();
        };
        // 这个软件的名字里的古字，韩文字体里另有自己的编号；写成拼字的几个字母，别的字体也有。
        let t = t.replace('\u{F53A}', "\u{1112}\u{119E}\u{11AB}");
        for c in t.chars() {
            let kind = script(c).or(now);
            if kind != now {
                put(self, now, &mut word);
                now = kind;
            }
            word.push(c);
        }
        put(self, now, &mut word);
        out
    }

    /// 文字的样子，写成 `rPr` 里面的。
    fn look(&mut self, id: usize, script: usize) -> String {
        if let Some(s) = self.looks.get(&(id, script)) {
            return s.clone();
        }
        let base = CharLook::default();
        let c = self.d.chars.get(id).unwrap_or(&base);
        let k = script.min(6);
        let mut out = String::new();
        if let Some(f) = self.d.faces[k].get(c.face[k]).filter(|f| !f.is_empty()) {
            let f = escape(f);
            let _ = write!(
                out,
                "<rFonts ascii=\"{f}\" hAnsi=\"{f}\" eastAsia=\"{f}\" cs=\"{f}\"/>"
            );
        }
        let size = c.size * c.scale[k];
        let _ = write!(out, "<sz val=\"{:.2}\"/>", size * 2.0);
        for (on, tag) in [
            (c.bold, "b"),
            (c.italic, "i"),
            (c.outline, "outline"),
            (c.shadow, "shadow"),
            (c.emboss, "emboss"),
            (c.engrave, "imprint"),
            (c.strike == Some("single"), "strike"),
            (c.strike == Some("double"), "dstrike"),
        ] {
            if on {
                let _ = write!(out, "<{tag}/>");
            }
        }
        let _ = write!(out, "<color val=\"{}\"/>", hex(c.color));
        if let Some((top, kind, color)) = c.under {
            let _ = write!(
                out,
                "<u val=\"{kind}\" color=\"{}\" over=\"{}\"/>",
                hex(color),
                u8::from(top)
            );
        }
        if (c.ratio[k] - 1.0).abs() > 0.005 && c.ratio[k] > 0.0 {
            let _ = write!(out, "<w val=\"{:.0}\"/>", c.ratio[k] * 100.0);
        }
        if c.gap[k] != 0.0 {
            let _ = write!(out, "<spacing val=\"{:.2}\"/>", c.gap[k] * size * 20.0);
        }
        if c.drop[k] != 0.0 {
            // 正的往下，和 Word 相反。
            let _ = write!(out, "<position val=\"{:.2}\"/>", -c.drop[k] * size * 2.0);
        }
        match c.raise {
            1 => out.push_str("<vertAlign val=\"superscript\"/>"),
            -1 => out.push_str("<vertAlign val=\"subscript\"/>"),
            _ => {}
        }
        if !c.dot.is_empty() {
            let _ = write!(out, "<em val=\"{}\"/>", c.dot);
        }
        let frame = self.d.frame(c.frame);
        if let Some(s) = c.shade.or_else(|| flat(&frame?.fill)) {
            let _ = write!(out, "<shd val=\"clear\" fill=\"{}\"/>", hex(s));
        }
        // 文字边框只有四边都一样的一种。
        if let Some(e) = frame.map(|f| &f.edges[2]).filter(|e| !e.kind.is_empty()) {
            out.push_str(&border("bdr", e, 0.0));
        }
        self.looks.insert((id, script), out.clone());
        out
    }

    fn note(&mut self, end: bool, v: &[Para], look: usize) -> String {
        self.count += 1;
        let n = self.count;
        let i = usize::from(end);
        let (kind, rule) = (["footnote", "endnote"][i], self.rules[i].clone());
        let was = std::mem::replace(&mut self.part, format!("word/{kind}s.xml"));
        let text: String = v.iter().map(|p| self.para(p, true)).collect();
        self.part = was;
        let _ = write!(self.notes[i], "<{kind} id=\"{n}\">{text}</{kind}>");
        // 正文里的号总是上标，前后带着记号。
        let look = self.look(look, 1) + "<vertAlign val=\"superscript\"/>";
        format!(
            "<r><rPr>{look}</rPr><t>{}</t><{kind}Reference id=\"{n}\"/><t>{}</t></r>",
            escape(&rule.before),
            escape(&rule.after)
        )
    }

    fn counted(&mut self, c: &Count, look: usize) -> String {
        let mut look = self.look(look, 1);
        if c.raise {
            look.push_str("<vertAlign val=\"superscript\"/>");
        }
        let one = |s: &str| {
            if s.is_empty() {
                String::new()
            } else {
                format!("<r><rPr>{look}</rPr><t>{}</t></r>", escape(s))
            }
        };
        let field = |code: &str| {
            format!("<fldSimple instr=\" {code} \"><r><rPr>{look}</rPr><t>1</t></r></fldSimple>")
        };
        let number = match c.what {
            _ if c.own.is_some() && !matches!(c.what, Counted::Page | Counted::Pages) => {
                one(&c.own.map(String::from).unwrap_or_default())
            }
            Counted::Page => field("PAGE"),
            Counted::Pages => field("NUMPAGES"),
            Counted::Foot => format!("<r><rPr>{look}</rPr><footnoteRef/></r>"),
            Counted::End => format!("<r><rPr>{look}</rPr><endnoteRef/></r>"),
            Counted::Saved(n) => one(&super::super::numbers::count(n.into(), c.format)),
        };
        one(&c.before) + &number + &one(&c.after)
    }

    /// 叠在一起的字：有的外面套圈，有的几个字重着写，后一种用 Word 的域。
    fn ring(&mut self, text: &str, ring: u8, look: usize) -> String {
        let look = self.look(look, 0);
        if ring > 0 {
            return format!(
                "<r><rPr>{look}</rPr><ringed kind=\"{ring}\">{}</ringed></r>",
                escape(text)
            );
        }
        let mut parts: Vec<String> = text
            .chars()
            .filter(|c| !matches!(c, '\\' | ',' | '(' | ')'))
            .map(String::from)
            .collect();
        parts.retain(|p| !p.is_empty());
        format!(
            "<r><rPr>{look}</rPr><fldChar fldCharType=\"begin\"/></r><r><rPr>{look}</rPr><instrText> EQ \\o\\ac({}) </instrText></r><r><fldChar fldCharType=\"end\"/></r>",
            escape(&parts.join(","))
        )
    }

    fn remark(&mut self, v: &[Para]) -> String {
        self.marks += 1;
        let id = self.marks;
        let was = std::mem::replace(&mut self.part, "word/comments.xml".into());
        let text: String = v.iter().map(|p| self.para(p, true)).collect();
        self.part = was;
        let _ = write!(
            self.remarks,
            "<comment id=\"{id}\" author=\"\" initials=\"\">{text}</comment>"
        );
        format!("<r><commentReference id=\"{id}\"/></r>")
    }

    // ---- 对象 ----

    /// 自己占一块的表格，连着说明文字。
    fn block(&mut self, o: &Object, p: &Para) -> String {
        let Thing::Table(t) = &o.what else {
            return String::new();
        };
        let look = self.d.paras.get(p.look).cloned().unwrap_or_default();
        let (align, left) = if o.inline {
            (look.align, look.left + look.indent.max(0.0) + o.gap[0])
        } else {
            (
                match o.x.side {
                    1 => "center",
                    2 | 4 => "right",
                    _ => "left",
                },
                o.x.off,
            )
        };
        let gap = |v: f64| {
            if v > 0.3 {
                format!(
                    "<p><pPr><spacing line=\"{}\" lineRule=\"exact\"/></pPr></p>",
                    twips(v)
                )
            } else {
                String::new()
            }
        };
        let (mut top, mut low) = (String::new(), String::new());
        if let Some((side, far, _, v)) = &o.caption {
            let rest = (self.room - o.w).max(0.0);
            let before = match align {
                "center" => rest / 2.0,
                "right" => rest,
                _ => left.clamp(0.0, rest),
            };
            self.aside = (before, rest - before);
            let text: String = v.iter().map(|p| self.para(p, true)).collect();
            self.aside = (0.0, 0.0);
            if *side == 2 {
                top = text + &gap(*far - self.under(v));
            } else {
                low = gap(*far) + &text;
            }
        }
        // 行距也算在表格后面。
        let size = self.d.chars.get(p.tail).map_or(10.0, |c| c.size);
        let more = match look.line {
            Line::Times(k) if o.inline => size * (k - 1.0),
            Line::Between(v) if o.inline => v,
            _ => 0.0,
        };
        let head = o.gap[2] + if o.inline { 0.0 } else { o.y.off.max(0.0) };
        let t = self.table(t, o, align, left, None);
        gap(head + if o.inline { look.before } else { 0.0 })
            + &top
            + &t
            + &low
            + &gap(o.gap[3] + more + if o.inline { look.after } else { 0.0 })
    }

    /// 说明文字最后一行下面的行距：说明是单独的一块，这些不算。
    fn under(&self, v: &[Para]) -> f64 {
        let Some(p) = v.last() else { return 0.0 };
        let size = self.d.chars.get(p.tail).map_or(10.0, |c| c.size);
        match self.d.paras.get(p.look).map(|l| &l.line) {
            Some(Line::Times(k)) => (size * (k - 1.0)).max(0.0),
            Some(Line::Between(v)) => v.max(0.0),
            _ => 0.0,
        }
    }

    /// 当作一个字的。
    fn inline(&mut self, o: &Object, look: usize) -> String {
        if let Thing::Formula {
            script,
            size,
            color,
        } = &o.what
            && o.caption.is_none()
        {
            return formula(script, *size, *color);
        }
        let Some((inner, w, h)) = self.drawn(o) else {
            return String::new();
        };
        self.marks += 1;
        let look = self.look(look, 1);
        format!(
            "<r><rPr>{look}</rPr><drawing><inline><extent cx=\"{}\" cy=\"{}\"/><effectExtent l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/><docPr id=\"{}\" name=\"\" descr=\"{}\"/><graphic><graphicData>{inner}</graphicData></graphic></inline></drawing></r>",
            emu(w),
            emu(h),
            emu(o.gap[0]),
            emu(o.gap[2]),
            emu(o.gap[1]),
            emu(o.gap[3]),
            self.marks,
            escape(&o.said)
        )
    }

    /// 浮动的。
    fn float(&mut self, o: &Object) -> String {
        let Some((inner, w, h)) = self.drawn(o) else {
            return String::new();
        };
        self.marks += 1;
        let place = |at: super::Spot, across: bool| {
            let from = match (at.from, across) {
                (0, _) => "page",
                (1, _) => "margin",
                (2, _) => "column",
                (_, true) => "column",
                _ => "paragraph",
            };
            let side = match (at.side, across) {
                (1, _) => "center",
                (2, true) => "right",
                (2, false) => "bottom",
                (3, _) => "inside",
                (4, _) => "outside",
                (_, true) => "left",
                _ => "top",
            };
            // 又对齐又偏移的，Word 没有这种写法：靠头的只写偏移，靠尾的不写。
            let what = if at.side == 0 {
                format!("<posOffset>{}</posOffset>", emu(at.off))
            } else {
                format!("<align>{side}</align>")
            };
            (from, what)
        };
        let mut x = o.x;
        // 靠右、居中还要再偏一点的，换算成从头量。
        if x.side != 0 && x.off != 0.0 && matches!(x.from, 1..=3) {
            let whole = self.room;
            let k = match x.side {
                1 => (whole - w) / 2.0 + x.off,
                2 | 4 => whole - w - x.off,
                _ => x.off,
            };
            x = super::Spot {
                side: 0,
                off: k,
                ..x
            };
        }
        let (h_, v_) = (place(x, true), place(o.y, false));
        let wrap = match o.wrap {
            1 => "<wrapTopAndBottom/>".to_owned(),
            2 | 3 => "<wrapNone/>".to_owned(),
            _ => format!(
                "<wrapSquare wrapText=\"{}\"/>",
                ["bothSides", "left", "right", "largest"][usize::from(o.flow & 3)]
            ),
        };
        format!(
            "<r><drawing><anchor distT=\"{}\" distB=\"{}\" distL=\"{}\" distR=\"{}\" relativeHeight=\"{}\" behindDoc=\"{}\"><positionH relativeFrom=\"{}\">{}</positionH><positionV relativeFrom=\"{}\">{}</positionV><extent cx=\"{}\" cy=\"{}\"/>{wrap}<docPr id=\"{}\" name=\"\" descr=\"{}\"/><graphic><graphicData>{inner}</graphicData></graphic></anchor></drawing></r>",
            emu(o.gap[2]),
            emu(o.gap[3]),
            emu(o.gap[0]),
            emu(o.gap[1]),
            o.z.max(0) + 1,
            u8::from(o.wrap == 2),
            h_.0,
            h_.1,
            v_.0,
            v_.1,
            emu(w),
            emu(h),
            self.marks,
            escape(&o.said)
        )
    }

    /// 画出来的样子和大小；带说明文字的，两样放进一个框。
    fn drawn(&mut self, o: &Object) -> Option<(String, f64, f64)> {
        let (w, h) = (o.w.max(0.0), o.h.max(0.0));
        let boxed = |text: String, w: f64, h: f64| {
            format!(
                "<sp><spPr>{}<prstGeom prst=\"rect\"/><noFill/><ln><noFill/></ln></spPr><txbx><txbxContent>{text}</txbxContent></txbx><bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"/></sp>",
                xfrm(0.0, 0.0, w, h, 0.0, [false; 2])
            )
        };
        let tight = "<spacing line=\"240\" lineRule=\"auto\"/>";
        if let Some((side, far, wide, v)) = &o.caption {
            let old = self.room;
            self.room = if matches!(side, 0 | 1) { *wide } else { w };
            let text: String = v.iter().map(|p| self.para(p, true)).collect();
            let tall: f64 = v.iter().map(|p| p.tall.unwrap_or(16.0)).sum();
            let far = &(far - self.under(v)).max(0.0);
            self.room = old;
            let mut own = o.clone();
            own.caption = None;
            own.inline = true;
            own.gap = [0.0; 4];
            let one = match &own.what {
                Thing::Table(t) => self.table(t, &own, "left", 0.0, None),
                _ => format!("<p><pPr>{tight}</pPr>{}</p>", self.inline(&own, 0)),
            };
            if matches!(side, 0 | 1) {
                // 说明在左右两边：两个并排的框。
                let (a, b) = if *side == 0 {
                    ((0.0, *wide), (wide + far, w))
                } else {
                    ((w + far, *wide), (0.0, w))
                };
                let all = w + wide + far;
                let high = h.max(tall);
                let part = |x: f64, w: f64, text: &str| {
                    format!(
                        "<sp><spPr>{}<prstGeom prst=\"rect\"/><noFill/><ln><noFill/></ln></spPr><txbx><txbxContent>{text}</txbxContent></txbx><bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"/></sp>",
                        xfrm(x, 0.0, w, high, 0.0, [false; 2])
                    )
                };
                let inner = part(a.0, a.1, &text) + &part(b.0, b.1, &one);
                return Some((group(&inner, [0.0, 0.0, all, high], (all, high)), all, high));
            }
            let gap = format!(
                "<p><pPr><spacing line=\"{}\" lineRule=\"exact\"/></pPr></p>",
                twips(far.max(0.1))
            );
            let high = h + far + tall;
            let text = if *side == 2 {
                text + &gap + &one
            } else {
                one + &gap + &text
            };
            return Some((boxed(text, w, high), w, high));
        }
        Some(match &o.what {
            Thing::Nothing => return None,
            Thing::Table(t) => {
                let t = self.table(t, o, "left", 0.0, None);
                (boxed(t, w, h), w, h)
            }
            Thing::Formula {
                script,
                size,
                color,
            } => {
                let f = formula(script, *size, *color);
                (boxed(format!("<p><pPr>{tight}</pPr>{f}</p>"), w, h), w, h)
            }
            Thing::Chart(i) => {
                let body = self.d.charts.get(*i)?.clone();
                let path = format!("word/charts/chart{i}.xml");
                self.parts.put(&path, body);
                let part = self.part.clone();
                let id = self.parts.link(&part, "chart", &path);
                (format!("<chart r:id=\"{id}\"/>"), w, h)
            }
            Thing::Shape(s) => {
                // 转过的图形，对象的大小是转完以后的；图形自己的大小摆在正中。
                let mut s = s.clone();
                if s.turn == 0.0 {
                    (s.x, s.y, s.w, s.h) = (0.0, 0.0, w, h);
                } else {
                    (s.x, s.y) = ((w - s.w) / 2.0, (h - s.h) / 2.0);
                }
                let one = self.shape(&s);
                let one = if s.turn == 0.0 {
                    one
                } else {
                    group(&one, [0.0, 0.0, w, h], (w, h))
                };
                (one, w, h)
            }
        })
    }

    fn shape(&mut self, s: &Shape) -> String {
        let at = xfrm(s.x, s.y, s.w, s.h, s.turn, s.flip);
        let pen = s
            .line
            .as_ref()
            .map_or("<ln><noFill/></ln>".to_owned(), |p| line(&p.edge, p.ends));
        let shadow = s.shadow.map_or(String::new(), |(c, x, y)| {
            let far = x.hypot(y);
            let turn = y.atan2(x).to_degrees().rem_euclid(360.0);
            format!(
                "<effectLst><outerShdw blurRad=\"0\" dist=\"{}\" dir=\"{}\" algn=\"tl\"><srgbClr val=\"{}\"/></outerShdw></effectLst>",
                emu(far),
                (turn * 60_000.0) as i64,
                hex(c)
            )
        });
        let geometry = match &s.form {
            Form::Nothing => "<prstGeom prst=\"rect\"/>".to_owned(),
            Form::Rect(k) if *k > 0.0 => format!(
                "<prstGeom prst=\"roundRect\"><avLst><gd name=\"adj\" fmla=\"val {:.0}\"/></avLst></prstGeom>",
                (k * 50_000.0).min(50_000.0)
            ),
            Form::Rect(_) => "<prstGeom prst=\"rect\"/>".to_owned(),
            Form::Ellipse => "<prstGeom prst=\"ellipse\"/>".to_owned(),
            Form::Path(steps, _) => path(steps, s.raw, (s.w, s.h)),
            Form::Picture(image, cut) => {
                let Some(blip) = self.blip(image) else {
                    let mut lost = s.clone();
                    lost.form = Form::Lost(t!("图片缺失"));
                    return self.shape(&lost);
                };
                let [l, t, r, b] = cut.map(|v| (v * 1e5) as i64);
                return format!(
                    "<pic><blipFill>{blip}<srcRect l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{b}\"/><stretch><fillRect/></stretch></blipFill><spPr>{at}<prstGeom prst=\"rect\"/>{pen}{shadow}</spPr></pic>"
                );
            }
            Form::Group(all) => {
                let inner: String = all.iter().map(|c| self.shape(c)).collect();
                let raw = if s.raw.0 > 0.0 && s.raw.1 > 0.0 {
                    s.raw
                } else {
                    (s.w, s.h)
                };
                let head = at.trim_end_matches("</xfrm>");
                return format!(
                    "<grpSp><nvGrpSpPr/><grpSpPr>{head}<chOff x=\"0\" y=\"0\"/><chExt cx=\"{}\" cy=\"{}\"/></xfrm></grpSpPr>{inner}</grpSp>",
                    emu(raw.0),
                    emu(raw.1)
                );
            }
            Form::Art {
                text,
                font,
                bold,
                italic,
                warp,
            } => {
                let fill = match self.fill(&s.fill) {
                    f if f.is_empty() || f == "<noFill/>" => {
                        "<solidFill><srgbClr val=\"000000\"/></solidFill>".to_owned()
                    }
                    f => f,
                };
                // 字号随便写一个大的，反正要撑满。
                let rows: String = text
                    .lines()
                    .map(|l| {
                        format!(
                            "<p><pPr algn=\"ctr\"/><r><rPr sz=\"3600\" b=\"{0}\" i=\"{2}\">{pen}{fill}<latin typeface=\"{1}\"/><ea typeface=\"{1}\"/></rPr><t>{3}</t></r></p>",
                            u8::from(*bold),
                            escape(font),
                            u8::from(*italic),
                            escape(l),
                        )
                    })
                    .collect();
                return format!(
                    "<sp><spPr>{at}<prstGeom prst=\"rect\"/><noFill/><ln><noFill/></ln>{shadow}</spPr><txBody><bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"ctr\" wrap=\"none\"><prstTxWarp prst=\"{warp}\" full=\"1\"><avLst/></prstTxWarp></bodyPr>{rows}</txBody></sp>"
                );
            }
            Form::Lost(why) => {
                self.lacks.push((*why).to_owned());
                return format!(
                    "<sp><spPr>{at}<prstGeom prst=\"rect\"/><noFill/><ln w=\"9525\"><solidFill><srgbClr val=\"999999\"/></solidFill><prstDash val=\"dash\"/></ln></spPr><txbx><txbxContent><p><pPr><jc val=\"center\"/></pPr><r><rPr><sz val=\"18\"/></rPr><t>{}</t></r></p></txbxContent></txbx><bodyPr anchor=\"ctr\"/></sp>",
                    escape(why)
                );
            }
        };
        let fill = match &s.form {
            Form::Path(_, false) => "<noFill/>".to_owned(),
            _ => self.fill(&s.fill),
        };
        let words = s.text.as_ref().map_or(String::new(), |t| {
            let old = self.room;
            self.room = (s.w - t.pad[0] - t.pad[1]).max(4.0);
            let v: String = t.paras.iter().map(|p| self.para(p, true)).collect();
            self.room = old;
            format!(
                "<txbx><txbxContent>{v}</txbxContent></txbx><bodyPr lIns=\"{}\" rIns=\"{}\" tIns=\"{}\" bIns=\"{}\" anchor=\"{}\"{}/>",
                emu(t.pad[0]),
                emu(t.pad[1]),
                emu(t.pad[2]),
                emu(t.pad[3]),
                ["t", "ctr", "b"][usize::from(t.vert.min(2))],
                if t.turned { " vert=\"eaVert\"" } else { "" }
            )
        });
        format!("<sp><spPr>{at}{geometry}{fill}{pen}{shadow}</spPr>{words}</sp>")
    }

    /// 图片：放进零件里，写成引用。
    /// 图片在这个零件里的编号，头一次用到时放进去。
    fn media(&mut self, i: &Image) -> Option<String> {
        let bin = self.d.bins.get(i.bin)?;
        let key = (self.part.clone(), i.bin);
        if let Some(id) = self.pictures.get(&key) {
            return Some(id.clone());
        }
        let id = if let Some(to) = &bin.link {
            self.parts.external(&key.0, "image", to)
        } else {
            if bin.data.is_empty() {
                return None;
            }
            let ext = match web_kind(&bin.data) {
                Some("image/png") => "png",
                Some("image/jpeg") => "jpeg",
                Some("image/gif") => "gif",
                Some("image/svg+xml") => "svg",
                _ if bin.data.starts_with(b"BM") => "bmp",
                _ if bin.data.get(40..44) == Some(b" EMF") => "emf",
                _ if bin.data.starts_with(b"II*") || bin.data.starts_with(b"MM\0") => "tiff",
                _ => "wmf",
            };
            let path = format!("word/media/image{}.{ext}", i.bin);
            self.parts.put(&path, bin.data.clone());
            self.parts.link(&key.0, "image", &path)
        };
        self.pictures.insert(key, id.clone());
        Some(id)
    }

    fn blip(&mut self, i: &Image) -> Option<String> {
        let id = self.media(i)?;
        let mut change = String::new();
        if i.light != 0.0 || i.contrast != 0.0 {
            let _ = write!(
                change,
                "<lum bright=\"{:.0}\" contrast=\"{:.0}\"/>",
                i.light * 1e5,
                i.contrast * 1e5
            );
        }
        match i.effect {
            1 => change.push_str("<grayscl/>"),
            2 => change.push_str("<biLevel thresh=\"50000\"/>"),
            _ => {}
        }
        if i.alpha < 0.995 {
            let _ = write!(change, "<alphaModFix amt=\"{:.0}\"/>", i.alpha * 1e5);
        }
        let how = if self.d.bins.get(i.bin)?.link.is_some() {
            "link"
        } else {
            "embed"
        };
        Some(format!("<blip r:{how}=\"{id}\">{change}</blip>"))
    }

    fn fill(&mut self, p: &Paint) -> String {
        let color = |c: Rgb, a: f64| {
            if a < 0.995 {
                format!(
                    "<srgbClr val=\"{}\"><alpha val=\"{:.0}\"/></srgbClr>",
                    hex(c),
                    a * 1e5
                )
            } else {
                format!("<srgbClr val=\"{}\"/>", hex(c))
            }
        };
        match p {
            Paint::None => "<noFill/>".into(),
            Paint::Solid(c, a) => format!("<solidFill>{}</solidFill>", color(*c, *a)),
            Paint::Hatch(back, front, kind) => format!(
                "<pattFill prst=\"{kind}\"><fgClr>{}</fgClr><bgClr>{}</bgClr></pattFill>",
                color(*front, 1.0),
                back.map_or(
                    "<srgbClr val=\"FFFFFF\"><alpha val=\"0\"/></srgbClr>".into(),
                    |b| { color(b, 1.0) }
                )
            ),
            Paint::Gradient {
                kind,
                angle,
                center,
                stops,
                alpha,
            } => {
                let list: String = stops
                    .iter()
                    .map(|(at, c)| {
                        format!("<gs pos=\"{:.0}\">{}</gs>", at * 1e5, color(*c, *alpha))
                    })
                    .collect();
                let way = if *kind == 1 {
                    // 0 度是从上到下，90 度是从左到右。
                    format!(
                        "<lin ang=\"{:.0}\" scaled=\"0\"/>",
                        (90.0 - angle).rem_euclid(360.0) * 60_000.0
                    )
                } else {
                    let (x, y) = (center.0 * 1e5, center.1 * 1e5);
                    format!(
                        "<path path=\"{}\"><fillToRect l=\"{x:.0}\" t=\"{y:.0}\" r=\"{:.0}\" b=\"{:.0}\"/></path>",
                        if *kind == 4 { "rect" } else { "circle" },
                        1e5 - x,
                        1e5 - y
                    )
                };
                format!("<gradFill><gsLst>{list}</gsLst>{way}</gradFill>")
            }
            Paint::Picture { image, way } => {
                let Some(blip) = self.blip(image) else {
                    return "<noFill/>".into();
                };
                let how = match way {
                    Way::Fit => "<stretch><fillRect/></stretch>".to_owned(),
                    Way::Tile => "<tile sx=\"100000\" sy=\"100000\" algn=\"tl\"/>".to_owned(),
                    Way::At(at) => {
                        format!("<tile sx=\"100000\" sy=\"100000\" algn=\"{at}\" once=\"1\"/>")
                    }
                };
                format!("<blipFill>{blip}{how}</blipFill>")
            }
        }
    }

    // ---- 表格 ----

    fn table(
        &mut self,
        t: &Table,
        o: &Object,
        align: &str,
        left: f64,
        float: Option<&str>,
    ) -> String {
        let columns = t.cells.iter().map(|c| c.col + c.cols).max().unwrap_or(0);
        let rows = t.cells.iter().map(|c| c.row + c.rows).max().unwrap_or(0);
        if columns == 0 || columns > 1000 || rows > 100_000 {
            return String::new();
        }
        let widths = widths(&t.cells, columns, o.w);
        let mut high = vec![0.0f64; rows];
        for c in t.cells.iter().filter(|c| c.rows == 1) {
            high[c.row] = high[c.row].max(c.h);
        }
        let mut out = String::from("<tbl><tblPr>");
        if let Some(f) = float {
            out.push_str(f);
        }
        let _ = write!(
            out,
            "<tblW w=\"{}\" type=\"dxa\"/><tblLayout type=\"fixed\"/>",
            twips(widths.iter().sum())
        );
        match align {
            "center" | "right" => {
                let _ = write!(out, "<jc val=\"{align}\"/>");
            }
            _ => {
                let _ = write!(out, "<tblInd w=\"{}\" type=\"dxa\"/>", twips(left));
            }
        }
        if t.gap > 0.0 {
            let _ = write!(
                out,
                "<tblCellSpacing w=\"{}\" type=\"dxa\"/>",
                twips(t.gap / 2.0)
            );
        }
        let whole = self.d.frame(t.frame);
        if let Some(f) = whole.filter(|_| t.gap > 0.0) {
            out.push_str("<tblBorders>");
            for (i, n) in ["left", "right", "top", "bottom"].iter().enumerate() {
                out.push_str(&border(n, &f.edges[i], 0.0));
            }
            out.push_str("</tblBorders>");
        }
        out.push_str(&margins("tblCellMar", t.pad));
        out.push_str("</tblPr><tblGrid>");
        for w in &widths {
            let _ = write!(out, "<gridCol w=\"{}\"/>", twips(*w));
        }
        out.push_str("</tblGrid>");
        // 每一行里有哪些格子；跨行的在下面几行占着位子。
        let mut grid: Vec<Vec<(&Cell, bool)>> = vec![Vec::new(); rows];
        for c in &t.cells {
            for (k, r) in grid.iter_mut().enumerate().skip(c.row).take(c.rows) {
                r.push((c, k == c.row));
            }
        }
        // 开头连着的标题行，每页重复。
        let heads = if t.header {
            grid.iter()
                .take_while(|r| !r.is_empty() && r.iter().any(|c| c.0.head))
                .count()
        } else {
            0
        };
        for (r, list) in grid.iter_mut().enumerate() {
            list.sort_by_key(|c| c.0.col);
            out.push_str("<tr><trPr>");
            if r < heads {
                out.push_str("<tblHeader/>");
            }
            if t.split != 2 {
                out.push_str("<cantSplit/>");
            }
            let _ = write!(
                out,
                "<trHeight val=\"{}\" hRule=\"atLeast\"/>",
                twips(high[r])
            );
            out.push_str("</trPr>");
            let mut at = 0;
            for (c, first) in list.iter() {
                if c.col < at {
                    continue;
                }
                if c.col > at {
                    let _ = write!(
                        out,
                        "<tc><tcPr><gridSpan val=\"{}\"/></tcPr><p/></tc>",
                        c.col - at
                    );
                }
                at = c.col + c.cols;
                out.push_str(&self.cell(c, t, *first, &widths));
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbl>");
        out
    }

    fn cell(&mut self, c: &Cell, t: &Table, first: bool, widths: &[f64]) -> String {
        let mut out = String::from("<tc><tcPr>");
        let w: f64 = widths[c.col..(c.col + c.cols).min(widths.len())]
            .iter()
            .sum();
        let _ = write!(out, "<tcW w=\"{}\" type=\"dxa\"/>", twips(w));
        if c.cols > 1 {
            let _ = write!(out, "<gridSpan val=\"{}\"/>", c.cols);
        }
        if c.rows > 1 {
            out.push_str(if first {
                "<vMerge val=\"restart\"/>"
            } else {
                "<vMerge/>"
            });
        }
        let d = self.d;
        if let Some(f) = d.frame(c.frame) {
            out.push_str("<tcBorders>");
            for (i, n) in ["left", "right", "top", "bottom"].iter().enumerate() {
                out.push_str(&border(n, &f.edges[i], 0.0));
            }
            for (on, n) in [(f.back, "tl2br"), (f.slash, "tr2bl")] {
                if on {
                    out.push_str(&border(n, &f.slant, 0.0));
                }
            }
            out.push_str("</tcBorders>");
        }
        // 自己没有底的，看所在的那一片和整张表。
        let zone = t
            .zones
            .iter()
            .rev()
            .find(|z| (z[0]..=z[2]).contains(&c.col) && (z[1]..=z[3]).contains(&c.row));
        let paint = [Some(c.frame), zone.map(|z| z[4]), Some(t.frame)]
            .into_iter()
            .flatten()
            .filter_map(|i| d.frame(i))
            .map(|f| &f.fill)
            .find(|f| **f != Paint::None);
        if let Some(p) = paint {
            match p {
                Paint::Solid(c, a) if *a > 0.995 => {
                    let _ = write!(out, "<shd val=\"clear\" fill=\"{}\"/>", hex(*c));
                }
                p => {
                    let f = self.fill(p);
                    let _ = write!(out, "<cellFill>{f}</cellFill>");
                }
            }
        }
        if let Some(p) = c.pad {
            out.push_str(&margins("tcMar", p));
        }
        let _ = write!(
            out,
            "<vAlign val=\"{}\"/>",
            ["top", "center", "bottom"][usize::from(c.vert.min(2))]
        );
        if c.turned {
            out.push_str("<textDirection val=\"tbRl\"/>");
        }
        out.push_str("</tcPr>");
        if first {
            let old = self.room;
            let pad = c.pad.unwrap_or(t.pad);
            self.room = (w - pad[0] - pad[1]).max(4.0);
            for p in &c.paras {
                out.push_str(&self.para(p, true));
            }
            self.room = old;
        }
        if out.ends_with("</tcPr>") || out.ends_with("</tbl>") {
            out.push_str("<p><pPr><spacing line=\"2\" lineRule=\"exact\"/></pPr></p>");
        }
        out.push_str("</tc>");
        out
    }
}

/// 一栏有多宽。
fn room(s: &State<'_>) -> f64 {
    let p = &s.page;
    let all = if p.width > 0.0 {
        p.width - p.left - p.right - p.gutter
    } else {
        425.0
    };
    let c = &s.columns;
    if c.count < 2 {
        return all.max(20.0);
    }
    let one = match c.each.first() {
        Some(e) => {
            let sum: f64 = c.each.iter().map(|e| e.0 + e.1).sum();
            e.0 / sum.max(0.01) * all
        }
        None => (all - c.gap * (c.count - 1) as f64) / c.count as f64,
    };
    one.max(20.0)
}

/// 编号和文字之间的空：占字号的几成，换成差不多宽的空格。
fn gap(k: f64, fixed: bool) -> char {
    let em = if fixed { k / 10.0 } else { k };
    match em {
        v if v > 0.75 => '\u{2003}',
        v if v > 0.4 => '\u{2002}',
        v if v > 0.29 => '\u{2004}',
        v if v > 0.2 => '\u{2005}',
        v if v > 0.05 => '\u{2009}',
        _ => '\u{200A}',
    }
}

/// 只有一种颜色的底。
fn flat(p: &Paint) -> Option<Rgb> {
    match p {
        Paint::Solid(c, _) => Some(*c),
        Paint::Hatch(b, ..) => *b,
        Paint::Gradient { stops, .. } => stops.first().map(|s| s.1),
        _ => None,
    }
}

fn margins(tag: &str, p: [f64; 4]) -> String {
    format!(
        "<{tag}><top w=\"{}\" type=\"dxa\"/><left w=\"{}\" type=\"dxa\"/><bottom w=\"{}\" type=\"dxa\"/><right w=\"{}\" type=\"dxa\"/></{tag}>",
        twips(p[2]),
        twips(p[0]),
        twips(p[3]),
        twips(p[1])
    )
}

/// 每一列多宽：先看只占一列的格子，再把跨列的减去已知的。
fn widths(cells: &[Cell], n: usize, whole: f64) -> Vec<f64> {
    let mut out = vec![0.0f64; n];
    for c in cells.iter().filter(|c| c.cols == 1) {
        out[c.col] = out[c.col].max(c.w);
    }
    let mut wide: Vec<&Cell> = cells.iter().filter(|c| c.cols > 1).collect();
    wide.sort_by_key(|c| c.cols);
    for c in wide {
        let part = &mut out[c.col..(c.col + c.cols).min(n)];
        let known: f64 = part.iter().sum();
        let holes = part.iter().filter(|w| **w == 0.0).count();
        if holes > 0 {
            let each = ((c.w - known) / holes as f64).max(1.0);
            part.iter_mut()
                .filter(|w| **w == 0.0)
                .for_each(|w| *w = each);
        }
    }
    for w in &mut out {
        if *w <= 0.0 {
            *w = (whole / n as f64).max(4.0);
        }
    }
    out
}

fn xfrm(x: f64, y: f64, w: f64, h: f64, turn: f64, flip: [bool; 2]) -> String {
    format!(
        "<xfrm rot=\"{:.0}\" flipH=\"{}\" flipV=\"{}\"><off x=\"{}\" y=\"{}\"/><ext cx=\"{}\" cy=\"{}\"/></xfrm>",
        turn.rem_euclid(360.0) * 60_000.0,
        u8::from(flip[0]),
        u8::from(flip[1]),
        emu(x),
        emu(y),
        emu(w),
        emu(h)
    )
}

fn group(inner: &str, [x, y, w, h]: [f64; 4], raw: (f64, f64)) -> String {
    let at = xfrm(x, y, w, h, 0.0, [false; 2]);
    let head = at.trim_end_matches("</xfrm>");
    format!(
        "<grpSp><nvGrpSpPr/><grpSpPr>{head}<chOff x=\"0\" y=\"0\"/><chExt cx=\"{}\" cy=\"{}\"/></xfrm></grpSpPr>{inner}</grpSp>",
        emu(raw.0),
        emu(raw.1)
    )
}

/// 贴着纸摆在某处。
fn floating([x, y, w, h]: [f64; 4], behind: bool, inner: &str) -> String {
    format!(
        "<r><drawing><anchor relativeHeight=\"1\" behindDoc=\"{}\"><positionH relativeFrom=\"page\"><posOffset>{}</posOffset></positionH><positionV relativeFrom=\"page\"><posOffset>{}</posOffset></positionV><extent cx=\"{}\" cy=\"{}\"/><wrapNone/><graphic><graphicData>{inner}</graphicData></graphic></anchor></drawing></r>",
        u8::from(behind),
        emu(x),
        emu(y),
        emu(w),
        emu(h)
    )
}

/// 页码：上面的在页眉那一块的顶上，下面的在页脚那一块的底下。
fn numbered(p: &Page, n: &PageNumber, even: bool) -> String {
    let across = match n.at {
        1 | 4 => "left",
        3 | 6 => "right",
        7 | 8 => {
            if even {
                "left"
            } else {
                "right"
            }
        }
        9 | 10 => {
            if even {
                "right"
            } else {
                "left"
            }
        }
        _ => "center",
    };
    let w = p.width - p.left - p.right;
    let y = if matches!(n.at, 1..=3 | 7 | 9) {
        p.top
    } else {
        p.height - p.bottom - 14.0
    };
    let side = escape(&n.side);
    let (a, b) = if side.is_empty() {
        (String::new(), String::new())
    } else {
        (
            format!("<r><t>{side} </t></r>"),
            format!("<r><t> {side}</t></r>"),
        )
    };
    let text = format!(
        "<p><pPr><jc val=\"{across}\"/><spacing line=\"240\" lineRule=\"auto\"/></pPr>{a}<fldSimple instr=\" PAGE \"><r><t>1</t></r></fldSimple>{b}</p>"
    );
    floating(
        [p.left, y, w, 14.0],
        false,
        &format!(
            "<sp><spPr>{}<prstGeom prst=\"rect\"/><noFill/><ln><noFill/></ln></spPr><txbx><txbxContent>{text}</txbxContent></txbx><bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"/></sp>",
            xfrm(0.0, 0.0, w, 14.0, 0.0, [false; 2])
        ),
    )
}

fn formula(script: &str, size: f64, color: Rgb) -> String {
    format!(
        "<oMath big=\"1\"><r><rPr><rFonts ascii=\"Cambria Math\"/><sz val=\"{:.1}\"/><color val=\"{}\"/></rPr></r>{}</oMath>",
        size * 2.0,
        hex(color),
        eq::convert(script)
    )
}

fn line(e: &Edge, ends: [(&str, u8); 2]) -> String {
    if e.kind.is_empty() {
        return "<ln><noFill/></ln>".into();
    }
    let dash = match e.kind {
        "dashed" => "<prstDash val=\"dash\"/>",
        "dotted" => "<prstDash val=\"sysDot\"/>",
        "dotDash" => "<prstDash val=\"dashDot\"/>",
        "dotDotDash" => "<prstDash val=\"lgDashDotDot\"/>",
        _ => "",
    };
    let many = match e.kind {
        "double" | "doubleWave" => " cmpd=\"dbl\"",
        "thinThickSmallGap" => " cmpd=\"thinThick\"",
        "thickThinSmallGap" => " cmpd=\"thickThin\"",
        "thinThickThinSmallGap" => " cmpd=\"tri\"",
        _ => "",
    };
    let size = |n: u8| ["sm", "med", "lg"][usize::from(n.min(2))];
    let tip = |tag: &str, (kind, n): (&str, u8)| {
        if kind.is_empty() {
            return String::new();
        }
        format!(
            "<{tag} type=\"{kind}\" w=\"{}\" len=\"{}\"/>",
            size(n / 3),
            size(n % 3)
        )
    };
    format!(
        "<ln w=\"{}\"{many}><solidFill><srgbClr val=\"{}\"/></solidFill>{dash}<miter/>{}{}</ln>",
        emu(e.width),
        hex(e.color),
        tip("headEnd", ends[0]),
        tip("tailEnd", ends[1])
    )
}

/// 自己画的轮廓，坐标按画之前的大小写。
fn path(steps: &[Step], raw: (f64, f64), size: (f64, f64)) -> String {
    let (w, h) = (
        if raw.0 > 0.0 { raw.0 } else { size.0 },
        if raw.1 > 0.0 { raw.1 } else { size.1 },
    );
    let pt = |x: f64, y: f64| format!("<pt x=\"{}\" y=\"{}\"/>", emu(x), emu(y));
    let mut out = format!(
        "<custGeom><avLst/><pathLst><path w=\"{}\" h=\"{}\">",
        emu(w).max(1),
        emu(h).max(1)
    );
    for s in steps {
        let _ = match *s {
            Step::Move(x, y) => write!(out, "<moveTo>{}</moveTo>", pt(x, y)),
            Step::Line(x, y) => write!(out, "<lnTo>{}</lnTo>", pt(x, y)),
            Step::Curve([a, b, c, d, x, y]) => write!(
                out,
                "<cubicBezTo>{}{}{}</cubicBezTo>",
                pt(a, b),
                pt(c, d),
                pt(x, y)
            ),
        };
    }
    let shut = steps.len() > 2
        && match (steps.first(), steps.last()) {
            (Some(Step::Move(a, b)), Some(Step::Line(c, d))) => {
                (a - c).abs() < 0.01 && (b - d).abs() < 0.01
            }
            (Some(Step::Move(a, b)), Some(Step::Curve(v))) => {
                (a - v[4]).abs() < 0.01 && (b - v[5]).abs() < 0.01
            }
            _ => false,
        };
    if shut {
        out.push_str("<close/>");
    }
    out.push_str("</path></pathLst></custGeom>");
    out
}
