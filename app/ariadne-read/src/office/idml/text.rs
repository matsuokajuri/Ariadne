//! 文章：一段段文字、表格、脚注换成网页，流进哪个文本框由脚本排。

use std::fmt::Write as _;
use std::rc::Rc;

use super::super::draw::{family, r2};
use super::super::grid;
use super::super::xml::{El, escape};
use super::Desk;
use super::page::{SAME, Spot, extent, is_item};
use super::styles::{Chain, Paint, face, generic, hex};

/// `<?ACE n?>` 换成的字：XML 里能写，又没有哪种文字会用。
const ACE: u32 = 0xFDD0;

/// 文字里的处理指令换成一个字，不然读 XML 的时候就没了。
pub fn marked(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("<?ACE ") {
        out.push_str(&rest[..i]);
        let Some(end) = rest[i..].find("?>") else {
            break;
        };
        let n = rest[i + 6..i + end].trim().parse::<u32>().ok();
        if let Some(c) = n.filter(|n| *n < 32).and_then(|n| char::from_u32(ACE + n)) {
            out.push(c);
        }
        rest = &rest[i + end + 2..];
    }
    out.push_str(rest);
    out
}

const fn ace(n: u32) -> char {
    match char::from_u32(ACE + n) {
        Some(c) => c,
        None => ' ',
    }
}
const END_NESTED: char = ace(3);
const NOTE: char = ace(4);
const RIGHT_TAB: char = ace(8);
pub const PAGE: char = ace(18);
const SECTION: char = ace(19);

/// 每段、每截都要说明白的：名字、不说时是什么。最后三样不往里传。
const SAY: [(&str, &str); 15] = [
    ("font-family", ""),
    ("font-size", ""),
    ("color", "#000000"),
    ("font-weight", "400"),
    ("font-style", "normal"),
    ("font-stretch", "100%"),
    ("font-variant-caps", "normal"),
    ("text-transform", "none"),
    ("letter-spacing", "0"),
    ("-webkit-text-stroke", "0 #000000"),
    ("text-underline-offset", "auto"),
    ("white-space", "pre-wrap"),
    ("text-decoration", "none"),
    ("vertical-align", "baseline"),
    ("text-emphasis", "none"),
];
const ALONE: usize = 12;
type Css = [String; SAY.len()];

#[derive(Clone)]
struct Look {
    css: Css,
    size: f64,
    leading: f64,
    /// 横着拉宽多少。
    wide: f64,
    lang: &'static str,
    /// 横排在竖排文字里的几个字。
    across: bool,
    ruby: Option<String>,
}

struct Piece {
    text: String,
    look: Rc<Look>,
    /// 去哪。
    link: Option<Rc<str>>,
    /// 不是文字的，写好的网页。
    html: Option<String>,
    /// 自己写的样式和用的文字样式，套嵌套样式时要重新算。
    own: Rc<El>,
}

struct Para {
    style: El,
    pieces: Vec<Piece>,
    /// 从下一栏、下一框、下一页开始。
    start: Option<&'static str>,
    empty: Option<Rc<Look>>,
}

enum Block {
    Para(Para),
    Table(El),
}

fn start(kind: Option<&str>) -> Option<&'static str> {
    Some(match kind? {
        "NextColumn" => "column",
        "NextFrame" => "frame",
        "NextPage" => "page",
        "NextOddPage" => "odd",
        "NextEvenPage" => "even",
        _ => return None,
    })
}

struct Reader<'d, 'a> {
    desk: &'d mut Desk<'a>,
    blocks: Vec<Block>,
    now: Option<Para>,
    break_: Option<&'static str>,
    notes: Vec<El>,
    vertical: bool,
}

impl Desk<'_> {
    pub fn vertical(&self, story: &str) -> bool {
        let s = self
            .stories
            .get(story)
            .and_then(|s| s.kid("StoryPreference"));
        s.and_then(|p| p.at("StoryOrientation")) == Some("Vertical")
    }

    /// 一篇文章，写好的记着：母版上的每页一份。
    pub fn story(&mut self, id: &str) -> String {
        if let Some(s) = self.told.get(id) {
            self.written += s.len();
            return s.clone();
        }
        let Some(e) = self.stories.get(id).cloned() else {
            return String::new();
        };
        if self.deep > 6 {
            return String::new();
        }
        self.deep += 1;
        // 没起名字的编号，每篇文章从头数起。
        self.tales += 1;
        let before = std::mem::replace(&mut self.tale, self.tales);
        let vertical = self.vertical(id);
        let mut out = String::new();
        let notes = self.blocks(&e, vertical, 0, &mut out);
        for (i, n) in notes.iter().enumerate() {
            let _ = write!(out, "<div class=\"note\" data-n=\"{}\">", i + 1);
            self.blocks(n, vertical, i + 1, &mut out);
            out.push_str("</div>");
        }
        self.deep -= 1;
        self.tale = before;
        self.written += out.len();
        self.told.insert(id.to_owned(), out.clone());
        out
    }

    /// `e` 里面的段落和表格；返回里面的脚注。
    fn blocks(&mut self, e: &El, vertical: bool, note: usize, out: &mut String) -> Vec<El> {
        if self.written + out.len() > super::MOST {
            self.cut = true;
            return Vec::new();
        }
        let mut r = Reader {
            desk: self,
            blocks: Vec::new(),
            now: None,
            break_: None,
            notes: Vec::new(),
            vertical,
        };
        let none = El::new(super::super::xml::Node::default());
        r.walk(e, &none, &none, None);
        if r.now.as_ref().is_some_and(|p| !p.pieces.is_empty()) {
            r.end(None);
        }
        let (blocks, notes) = (r.blocks, r.notes);
        for b in &blocks {
            match b {
                Block::Para(p) => self.para(p, note, out),
                Block::Table(t) => self.table(t, vertical, out),
            }
        }
        notes
    }

    fn char_chain(&self, run: &El, para: &El) -> Chain {
        let mut c = self.styles.of(run, "AppliedCharacterStyle");
        let p = self.styles.of(para, "AppliedParagraphStyle");
        c.0.extend(p.0);
        self.styles.based(c)
    }

    fn para_chain(&self, para: &El) -> Chain {
        let c = self.styles.of(para, "AppliedParagraphStyle");
        self.styles.based(c)
    }

    fn look(&mut self, c: &Chain) -> Look {
        let size = c.num("PointSize").unwrap_or(12.0).clamp(0.1, 2000.0);
        let up = c.num("VerticalScale").unwrap_or(100.0).clamp(1.0, 1000.0) / 100.0;
        let wide = c.num("HorizontalScale").unwrap_or(100.0).clamp(1.0, 1000.0) / 100.0;
        let leading = match c.num("Leading") {
            Some(v) if v > 0.0 => v,
            _ => size * c.num("AutoLeading").unwrap_or(120.0) / 100.0,
        };
        let font = c.at("AppliedFont").unwrap_or("Minion Pro");
        let font = font.split('\t').next().unwrap_or(font);
        let (heavy, slanted, narrow) = face(c.at("FontStyle").unwrap_or(""));
        let paint = self.styles.paint(c.at("FillColor"), c.num("FillTint"));
        let ink = match &paint {
            Paint::None => "transparent".to_owned(),
            p => hex(p.flat().unwrap_or_default()),
        };
        let near = c.num("Tracking").unwrap_or(0.0) + c.num("KerningValue").unwrap_or(0.0);
        let line = c.num("StrokeWeight").unwrap_or(1.0).clamp(0.0, 100.0);
        let edge = self.styles.paint(c.at("StrokeColor"), c.num("StrokeTint"));
        let edge = edge.flat().filter(|_| line > 0.0);
        let (caps, case) = match c.at("Capitalization") {
            Some("SmallCaps") => ("small-caps", "none"),
            Some("CapToSmallCap") => ("all-small-caps", "none"),
            Some("AllCaps") => ("normal", "uppercase"),
            _ => ("normal", "none"),
        };
        let shift = c.num("BaselineShift").unwrap_or(0.0);
        let (small, shift) = match c.at("Position") {
            Some("Superscript" | "OTSuperscript" | "OTNumerator") => (0.583, shift + size * 0.333),
            Some("Subscript" | "OTSubscript" | "OTDenominator") => (0.583, shift - size * 0.333),
            _ => (1.0, shift),
        };
        let shown = size * up * small;
        let mut lines = String::new();
        let mut offset = "auto".to_owned();
        for (on, kind, name) in [
            ("Underline", "underline", "Underline"),
            ("StrikeThru", "line-through", "StrikeThrough"),
        ] {
            if !c.on(on) {
                continue;
            }
            if !lines.is_empty() {
                lines = "underline line-through".to_owned();
                continue;
            }
            let tint = c.num(&format!("{name}Tint"));
            let color = match c.at(&format!("{name}Color")) {
                Some(k) if !k.contains("Text Color") => self.styles.paint(Some(k), tint).flat(),
                _ => None,
            };
            let thick = c.num(&format!("{name}Weight")).filter(|w| *w > 0.0);
            let _ = write!(lines, "{kind}");
            if let Some(w) = thick {
                let _ = write!(lines, " {}pt", r2(w));
            }
            if let Some(k) = color {
                let _ = write!(lines, " {}", hex(k));
            }
            let down = c.num(&format!("{name}Offset")).filter(|v| *v > -9000.0);
            if let (Some(v), "underline") = (down, kind) {
                offset = format!("{}pt", r2(v - thick.unwrap_or(0.0) / 2.0));
            }
        }
        let family = format!("{},{}", family(&[font]), generic(font));
        Look {
            css: [
                family,
                format!("{}pt", r2(shown)),
                ink,
                heavy.to_string(),
                if slanted || c.num("Skew").is_some_and(|s| s > 0.0) {
                    "italic"
                } else {
                    "normal"
                }
                .to_owned(),
                format!("{}%", narrow.unwrap_or(100)),
                caps.to_owned(),
                case.to_owned(),
                match near.abs() < 0.5 {
                    true => "0".to_owned(),
                    false => format!("{:.4}em", near / 1000.0),
                },
                match edge {
                    Some(k) => format!("{}pt {}", r2(line), hex(k)),
                    None => "0 #000000".to_owned(),
                },
                offset,
                if c.on("NoBreak") { "pre" } else { "pre-wrap" }.to_owned(),
                if lines.is_empty() {
                    "none".to_owned()
                } else {
                    lines
                },
                match shift.abs() < 0.01 {
                    true => "baseline".to_owned(),
                    false => format!("{}pt", r2(shift)),
                },
                match c.at("KentenKind") {
                    None | Some("None") => "none",
                    Some("KentenSmallCircle" | "KentenBlackCircle") => "filled dot",
                    Some("KentenWhiteCircle") => "open circle",
                    Some("KentenBullseye") => "filled double-circle",
                    Some("KentenBlackTriangle") => "filled triangle",
                    Some("KentenWhiteTriangle") => "open triangle",
                    Some(_) => "filled sesame",
                }
                .to_owned(),
            ],
            size: shown,
            leading,
            wide: wide / up,
            lang: language(c.at("AppliedLanguage").unwrap_or("")),
            across: c.on("Tatechuyoko"),
            ruby: (c
                .at("RubyFlag")
                .is_some_and(|f| !matches!(f, "0" | "false")))
            .then(|| c.at("RubyString").map(str::to_owned))
            .flatten()
            .filter(|r| !r.is_empty()),
        }
    }

    /// 只有一行的文章，给沿着路径的字用：写好的几截，靠哪边。
    pub fn line(&mut self, story: &str) -> Option<(String, &'static str)> {
        let e = self.stories.get(story).cloned()?;
        let mut runs = Vec::new();
        let mut paras = Vec::new();
        e.find_all("ParagraphStyleRange", &mut paras);
        let first = *paras.first()?;
        let align = self
            .para_chain(first)
            .at("Justification")
            .map(str::to_owned);
        first.find_all("CharacterStyleRange", &mut runs);
        let mut out = String::new();
        for r in runs {
            let look = self.char_chain(r, first);
            let look = self.look(&look);
            let mut words = String::new();
            for c in r.all("Content") {
                words.push_str(&c.text);
            }
            let words: String = words
                .chars()
                .filter(|c| !(ace(0)..=ace(31)).contains(c))
                .collect();
            let mut css = String::new();
            for (v, (name, _)) in look.css.iter().zip(SAY) {
                let _ = match name {
                    // 图形里的一个单位就是一磅。
                    "font-size" => write!(css, "font-size:{}px;", r2(look.size)),
                    "color" => write!(css, "fill:{v};"),
                    "vertical-align" | "-webkit-text-stroke" | "text-underline-offset" => Ok(()),
                    _ => write!(css, "{name}:{v};"),
                };
            }
            let _ = write!(
                out,
                "<tspan style=\"{}\">{}</tspan>",
                escape(&css),
                escape(&words)
            );
        }
        let anchor = match align.as_deref() {
            Some("CenterAlign" | "CenterJustified") => "middle",
            Some("RightAlign" | "RightJustified") => "end",
            _ => "start",
        };
        (!out.is_empty()).then_some((out, anchor))
    }

    /// 跟着文字走的图形：外面一个占地方的盒子。
    fn anchored(&mut self, e: &El) -> String {
        let Some(b) = extent(e, &SAME) else {
            return String::new();
        };
        let c = self
            .styles
            .of(e, "AppliedObjectStyle")
            .within("AnchoredObjectSetting");
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let num = |name: &str| c.num(name).unwrap_or(0.0);
        let mut inner = String::new();
        let spot = Spot {
            name: "",
            index: 0,
            master: false,
            wraps: &[],
            edges: b,
            inline: true,
        };
        self.item(e, &[1.0, 0.0, 0.0, 1.0, -b[0], -b[1]], &spot, &mut inner);
        if inner.is_empty() {
            return String::new();
        }
        let size = format!("width:{}pt;height:{}pt", r2(w), r2(h));
        match c.at("AnchoredPosition") {
            Some("AboveLine") => {
                let side = match c.at("HorizontalAlignment") {
                    Some("CenterAlign") => "margin-left:auto;margin-right:auto",
                    Some("RightAlign") => "margin-left:auto",
                    _ => "",
                };
                format!(
                    "<span class=\"up\" style=\"{size};{side};margin-top:{}pt;margin-bottom:{}pt\">{inner}</span>",
                    r2(num("AnchorSpaceAbove")),
                    r2(num("AnchorSpaceBelow") - num("AnchorYoffset")),
                )
            }
            Some("Anchored") => {
                let point = c.at("AnchorPoint").unwrap_or("TopLeftAnchor");
                let part = |s: &str| point.contains(s);
                let dy = match () {
                    () if part("Bottom") => h,
                    () if part("Top") => 0.0,
                    () => h / 2.0,
                };
                let dx = match () {
                    () if part("Right") => w,
                    () if part("Left") => 0.0,
                    () => w / 2.0,
                };
                // 横着从哪儿数：字所在的地方，或者文本框的一边。
                let away = num("AnchorXoffset");
                let right = c.at("HorizontalAlignment") == Some("RightAlign");
                let left = match c.at("HorizontalReferencePoint") {
                    Some("TextFrame" | "ColumnEdge") if right => {
                        format!("right:{}pt;", r2(away - (w - dx)))
                    }
                    Some("TextFrame" | "ColumnEdge") => format!("left:{}pt;", r2(away - dx)),
                    Some("PageMargins" | "PageEdge") => {
                        self.rough += 1;
                        format!("left:{}pt;", r2(away - dx))
                    }
                    _ => format!("margin-left:{}pt;", r2(-away - dx)),
                };
                format!(
                    "<span class=\"off\"><span style=\"{size};{left}margin-top:{}pt\">{inner}</span></span>",
                    r2(-num("AnchorYoffset") - dy)
                )
            }
            _ => format!(
                "<span class=\"in\" style=\"{size};vertical-align:{}pt\">{inner}</span>",
                r2(num("AnchorYoffset"))
            ),
        }
    }

    fn para(&mut self, p: &Para, note: usize, out: &mut String) {
        let c = self.para_chain(&p.style);
        let num = |name: &str| c.num(name).unwrap_or(0.0);
        let mut pieces: Vec<Piece> = Vec::new();
        let caps = (
            num("DropCapCharacters") as usize,
            num("DropCapLines") as usize,
        );
        self.nest(p, &c, &mut pieces);
        // 行距最小的那一种当整段的底子，一样小的挑字多的。
        let mut sizes: Vec<(&Rc<Look>, usize)> = Vec::new();
        for r in pieces
            .iter()
            .filter(|r| r.html.is_none() && !r.text.is_empty())
        {
            let n = r.text.chars().count();
            match sizes
                .iter_mut()
                .find(|s| s.0.css[..2] == r.look.css[..2] && s.0.leading == r.look.leading)
            {
                Some(s) => s.1 += n,
                None => sizes.push((&r.look, n)),
            }
        }
        let small = |a: &(&Rc<Look>, usize), b: &(&Rc<Look>, usize)| {
            a.0.leading.total_cmp(&b.0.leading).then(b.1.cmp(&a.1))
        };
        let base = sizes.into_iter().min_by(small).map(|s| Rc::clone(s.0));
        let base = base
            .or_else(|| p.empty.clone())
            .or_else(|| pieces.first().map(|r| Rc::clone(&r.look)));
        let base = match base {
            Some(b) => b,
            None => Rc::new(self.look(&c)),
        };
        let mut own = base.css.clone();
        for (v, (_, plain)) in own.iter_mut().zip(SAY).skip(ALONE) {
            plain.clone_into(v);
        }
        let none = SAY.map(|s| s.1.to_owned());
        let mut style = differ(&own, &none);
        let _ = write!(style, "line-height:{}pt;", r2(base.leading));
        for (name, v) in [
            ("padding-block-start", num("SpaceBefore").max(0.0)),
            ("padding-block-end", num("SpaceAfter").max(0.0)),
            ("padding-inline-start", num("LeftIndent").max(0.0)),
            ("padding-inline-end", num("RightIndent").max(0.0)),
            ("text-indent", num("FirstLineIndent")),
        ] {
            if v.abs() > 0.004 {
                let _ = write!(style, "{name}:{}pt;", r2(v));
            }
        }
        style.push_str(match c.at("Justification") {
            Some("CenterAlign") => "text-align:center;",
            Some("RightAlign" | "AwayFromBindingSide") => "text-align:end;",
            Some("LeftJustified") => "text-align:justify;",
            Some("CenterJustified") => "text-align:justify;text-align-last:center;",
            Some("RightJustified") => "text-align:justify;text-align-last:end;",
            Some("FullyJustified") => "text-align:justify;text-align-last:justify;",
            _ => "",
        });
        if c.on("Hyphenation") {
            style.push_str("hyphens:auto;");
        }
        let mut attrs = String::new();
        let mut say = |name: &str, v: &str| {
            let _ = write!(attrs, " {name}=\"{}\"", escape(v));
        };
        if !base.lang.is_empty() {
            say("lang", base.lang);
        }
        let begin = p.start.or_else(|| start(c.at("StartParagraph")));
        if let Some(b) = begin {
            say("data-start", b);
        }
        if num("KeepWithNext") > 0.0 {
            say("data-keep", "");
        }
        if c.on("KeepLinesTogether") {
            let all = c.on("KeepAllLinesTogether");
            say(
                "data-lines",
                &if all {
                    999.0
                } else {
                    num("KeepFirstLines").max(1.0)
                }
                .to_string(),
            );
        }
        if c.at("SpanColumnType") == Some("SpanColumns") {
            say("data-span", "");
        }
        let stops = stops(&c);
        if !stops.is_empty() {
            say("data-tabs", &serde_json::Value::from(stops).to_string());
        }
        let mark = self.mark(p, &c, &pieces);
        let mut class = Vec::new();
        if caps.0 == 1 && (2..=30).contains(&caps.1) && mark.is_none() {
            class.push("cap");
            let _ = write!(style, "--n:{};", caps.1);
        }
        if !class.is_empty() {
            say("class", &class.join(" "));
        }
        let _ = write!(out, "<p{attrs} style=\"{}\">", escape(&style));
        self.rules(&c, &base, out);
        if let Some(m) = mark {
            out.push_str(&m);
        }
        let mut big = (caps.0 > 1 && caps.1 > 1).then_some(caps.0);
        if big.is_some() {
            // 首字下沉几个字：排成一个浮着的盒子，字的顶和第一行齐、底和最后一行齐。
            let n = caps.1 as f64;
            let _ = write!(
                out,
                "<span class=\"caps\" style=\"font-size:{}pt;line-height:{}pt\">",
                r2(((n - 1.0) * base.leading + 0.7 * base.size) / 0.7),
                r2(n * base.leading)
            );
        }
        let mut empty = true;
        for r in &pieces {
            if let Some(h) = &r.html {
                out.push_str(h);
                empty = false;
                continue;
            }
            let mut rest = r.text.as_str();
            if let Some(n) = big {
                let end = rest.char_indices().nth(n).map_or(rest.len(), |c| c.0);
                let mut look = (*r.look).clone();
                look.css[1].clone_from(&base.css[1]);
                look.leading = base.leading;
                self.run(&rest[..end], &Rc::new(look), &r.link, &base, note, out);
                let left = n - rest[..end].chars().count();
                rest = &rest[end..];
                big = (left > 0).then_some(left);
                if big.is_none() {
                    out.push_str("</span>");
                }
            }
            if let Some(last) = r.text.chars().last() {
                empty = last == '\u{2028}';
            }
            self.run(rest, &r.look, &r.link, &base, note, out);
        }
        if big.is_some() {
            out.push_str("</span>");
        }
        out.push_str(if empty { "<br></p>" } else { "</p>" });
    }

    fn run(
        &mut self,
        text: &str,
        look: &Rc<Look>,
        link: &Option<Rc<str>>,
        base: &Rc<Look>,
        note: usize,
        out: &mut String,
    ) {
        if text.is_empty() {
            return;
        }
        let mut css = differ(&look.css, &base.css);
        let bigger = look.leading > base.leading + 0.01;
        if bigger {
            let _ = write!(css, "line-height:{}pt;", r2(look.leading));
        } else if look.css[..2] != base.css[..2] || look.css[13] != "baseline" {
            css.push_str("line-height:0;");
        }
        if look.across {
            css.push_str("text-combine-upright:all;");
        }
        let scaled = (look.wide - 1.0).abs() > 0.004;
        let tag = if link.is_some() { "a" } else { "span" };
        let wrapped = !css.is_empty() || scaled || link.is_some();
        if wrapped {
            let _ = write!(out, "<{tag}");
            if let Some(l) = link {
                let _ = write!(out, " href=\"{}\"", escape(l));
            }
            if scaled {
                let _ = write!(out, " data-sx=\"{:.3}\"", look.wide);
            }
            let _ = write!(out, " style=\"{}\">", escape(&css));
        }
        if look.ruby.is_some() {
            out.push_str("<ruby>");
        }
        let mut plain = String::new();
        let flush = |plain: &mut String, out: &mut String| {
            out.push_str(&escape(plain));
            plain.clear();
        };
        for ch in text.chars() {
            let special = match ch {
                '\t' => "<span class=\"tab\"></span>",
                RIGHT_TAB => "<span class=\"tab\" data-end></span>",
                '\u{2028}' => "<br>",
                PAGE => "<span class=\"pn\">0</span>",
                SECTION => "",
                NOTE => {
                    if note > 0 {
                        let _ = write!(plain, "{note}");
                    }
                    ""
                }
                '\u{feff}' | '\u{fffc}' => "",
                c if (ace(0)..=ace(31)).contains(&c) => "",
                c => {
                    plain.push(c);
                    continue;
                }
            };
            flush(&mut plain, out);
            out.push_str(special);
        }
        flush(&mut plain, out);
        if let Some(r) = &look.ruby {
            let _ = write!(out, "<rt>{}</rt></ruby>", escape(r));
        }
        if wrapped {
            let _ = write!(out, "</{tag}>");
        }
    }

    /// 嵌套样式：从段首数起，到哪个字为止用哪种文字样式。
    fn nest(&mut self, p: &Para, c: &Chain, out: &mut Vec<Piece>) {
        let list: Vec<El> = c
            .list("AllNestedStyles")
            .map(|l| l.all("ListItem").cloned().collect())
            .unwrap_or_default();
        self.rough += usize::from(c.list("AllGREPStyles").is_some_and(|l| !l.kids.is_empty()));
        let copy = |r: &Piece, text: String, look: Rc<Look>| Piece {
            text,
            look,
            link: r.link.clone(),
            html: r.html.clone(),
            own: Rc::clone(&r.own),
        };
        let drop = c
            .at("DropCapCharacters")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0usize);
        let cap = c
            .at("DropCapStyle")
            .filter(|s| drop > 0 && !s.ends_with("[No character style]"));
        if list.is_empty() && cap.is_none() {
            out.extend(
                p.pieces
                    .iter()
                    .map(|r| copy(r, r.text.clone(), Rc::clone(&r.look))),
            );
            return;
        }
        let all: Vec<char> = p.pieces.iter().flat_map(|r| r.text.chars()).collect();
        let mut spans: Vec<(usize, String)> = Vec::new();
        let mut from = 0;
        for l in &list {
            let say = |name: &str| l.kid(name).map(|k| k.words());
            let style = say("AppliedCharacterStyle").unwrap_or_default();
            let times = say("Repetition")
                .and_then(|r| r.trim().parse().ok())
                .unwrap_or(1usize);
            let stop = say("Delimiter").unwrap_or_default();
            let with = say("Inclusive").as_deref() == Some("true");
            let to = reach(&all, from, &stop, times, with);
            spans.push((to, style));
            from = to;
            if from >= all.len() {
                break;
            }
        }
        spans.push((usize::MAX, String::new()));
        let mut at = 0;
        for r in &p.pieces {
            let mut now = String::new();
            let mut which = usize::MAX;
            for ch in r.text.chars() {
                let k = spans.iter().position(|s| at < s.0).unwrap_or(0);
                let k = if cap.is_some() && at < drop { 1000 } else { k };
                if k != which && !now.is_empty() {
                    let look = self.over(r, p, spans.get(which).map(|s| s.1.as_str()), cap);
                    out.push(copy(r, std::mem::take(&mut now), look));
                }
                which = k;
                now.push(ch);
                at += 1;
            }
            let look = match now.is_empty() {
                true => Rc::clone(&r.look),
                false => self.over(r, p, spans.get(which).map(|s| s.1.as_str()), cap),
            };
            out.push(copy(r, now, look));
        }
    }

    /// 这一截再套上文字样式 `style`；自己写明了的不变。`None` 是下沉的首字。
    fn over(&mut self, r: &Piece, p: &Para, style: Option<&str>, cap: Option<&str>) -> Rc<Look> {
        let id = match style {
            Some(s) => s,
            None => cap.unwrap_or(""),
        };
        if id.is_empty() || id == "n" || r.html.is_some() {
            return Rc::clone(&r.look);
        }
        let mut c = self.styles.of(&r.own, "AppliedCharacterStyle");
        c.0.extend(self.styles.named(id).0);
        c.0.extend(self.styles.of(&p.style, "AppliedParagraphStyle").0);
        let c = self.styles.based(c);
        Rc::new(self.look(&c))
    }

    /// 段落前面的编号、项目符号。
    fn mark(&mut self, p: &Para, c: &Chain, pieces: &[Piece]) -> Option<String> {
        let kind = c.at("BulletsAndNumberingListType")?;
        if !matches!(kind, "BulletList" | "NumberedList") || pieces.is_empty() {
            return None;
        }
        let bullet = kind == "BulletList";
        let (words, style) = if bullet {
            let b = c.list("BulletChar");
            let n = b.and_then(|b| b.at("BulletCharacterValue")?.parse::<u32>().ok());
            let known = b
                .and_then(|b| b.at("BulletCharacterType"))
                .is_none_or(|t| t.starts_with("Unicode"));
            let ch = n
                .filter(|_| known)
                .and_then(char::from_u32)
                .unwrap_or('\u{2022}');
            let after = c.at("BulletsTextAfter").unwrap_or("^t");
            (format!("{ch}{after}"), c.at("BulletsCharacterStyle"))
        } else {
            let level = c.num("NumberingLevel").unwrap_or(1.0).clamp(1.0, 9.0) as usize;
            let list = c.at("AppliedNumberingList").unwrap_or("");
            let key = match list.is_empty() || list.contains("[Default]") {
                true => format!("#{}", self.tale),
                false => list.to_owned(),
            };
            let first = c.num("NumberingStartAt").unwrap_or(1.0).max(0.0) as u32;
            let on = c.at("NumberingContinue") != Some("false");
            let all = self.numbers.entry(key).or_insert([0; 10]);
            all[level] = if on && all[level] > 0 {
                all[level].saturating_add(1)
            } else {
                first
            };
            all[level + 1..].fill(0);
            let all = *all;
            let format = c.at("NumberingFormat").unwrap_or("1");
            let text = c.at("NumberingExpression").unwrap_or("^#.^t").to_owned();
            let mut out = String::new();
            let mut it = text.chars();
            while let Some(ch) = it.next() {
                if ch != '^' {
                    out.push(ch);
                    continue;
                }
                match it.next() {
                    Some('#') => out.push_str(&number(all[level], format)),
                    Some(d @ '1'..='9') => {
                        let v = all[d as usize - '0' as usize].max(1);
                        out.push_str(&number(
                            v,
                            if d as usize - '0' as usize == level {
                                format
                            } else {
                                "1"
                            },
                        ));
                    }
                    Some(k) => out.extend(['^', k]),
                    None => {}
                }
            }
            (out, c.at("NumberingCharacterStyle"))
        };
        let first = pieces
            .iter()
            .find(|r| r.html.is_none())
            .unwrap_or(&pieces[0]);
        let mut own = Chain::default();
        if let Some(s) = style {
            own.0.extend(self.styles.named(s).0);
        }
        // 编号照段首的字的样子，不带那几个字自己的下划线、上标。
        let mut bare = (*first.look).clone();
        if own.first().is_some() {
            own.0
                .extend(self.styles.of(&p.style, "AppliedParagraphStyle").0);
            let own = self.styles.based(own);
            bare = self.look(&own);
        }
        if bullet
            && let Some(f) = c
                .at("BulletsFont")
                .filter(|f| !f.starts_with("$ID/") && !f.is_empty())
        {
            bare.css[0] = format!("{},{}", family(&[f]), bare.css[0]);
        }
        let mut css = String::new();
        for (v, (name, plain)) in bare.css.iter().zip(SAY).take(ALONE) {
            if v != plain {
                let _ = write!(css, "{name}:{v};");
            }
        }
        let mut html = String::new();
        let mut it = words.chars();
        while let Some(ch) = it.next() {
            let ch = if ch == '^' {
                it.next().unwrap_or('^')
            } else {
                html.push_str(&escape(&ch.to_string()));
                continue;
            };
            html.push_str(match ch {
                't' => "<span class=\"tab\"></span>",
                'y' => "<span class=\"tab\" data-end></span>",
                'm' => "\u{2003}",
                '>' => "\u{2002}",
                's' | '~' | '|' => "\u{202f}",
                '<' => "\u{2009}",
                'n' => "<br>",
                '_' => "\u{2014}",
                '=' => "\u{2013}",
                '8' => "\u{2022}",
                _ => "",
            });
        }
        Some(format!(
            "<span class=\"b\" style=\"{}line-height:0\">{html}</span>",
            escape(&css)
        ))
    }

    /// 段前线、段后线、底色和边框。
    fn rules(&mut self, c: &Chain, base: &Look, out: &mut String) {
        let num = |name: &str| c.num(name).unwrap_or(0.0);
        // 第一行的基线离这一行的顶有多远。
        let base_line = base.leading / 2.0 + base.size * 0.35;
        for (name, above) in [("RuleAbove", true), ("RuleBelow", false)] {
            if !c.on(name) {
                continue;
            }
            let say = |k: &str| c.at(&format!("{name}{k}"));
            let val = |k: &str| num(&format!("{name}{k}"));
            let paint = match say("Color") {
                Some(k) if !k.contains("Text Color") => self
                    .styles
                    .paint(Some(k), c.num(&format!("{name}Tint")))
                    .flat(),
                _ => self
                    .styles
                    .paint(c.at("FillColor"), c.num("FillTint"))
                    .flat(),
            };
            let (Some(paint), w) = (paint, c.num(&format!("{name}LineWeight")).unwrap_or(1.0))
            else {
                continue;
            };
            let (mut l, mut r) = (val("LeftIndent"), val("RightIndent"));
            if say("Width") == Some("TextWidth") {
                l += num("LeftIndent");
                r += num("RightIndent");
            }
            let place = match above {
                true => format!(
                    "top:{}pt",
                    r2(num("SpaceBefore") + base_line - val("Offset") - w)
                ),
                false => format!(
                    "bottom:{}pt",
                    r2(num("SpaceAfter") + base.leading - base_line - val("Offset") - w)
                ),
            };
            let _ = write!(
                out,
                "<i class=\"r{}\" style=\"left:{}pt;right:{}pt;{place};height:{}pt;background:{}\"></i>",
                if above { "a" } else { "b" },
                r2(l),
                r2(r),
                r2(w),
                hex(paint)
            );
        }
        let (shade, edge) = (c.on("ParagraphShadingOn"), c.on("ParagraphBorderOn"));
        for (on, name) in [(shade, "ParagraphShading"), (edge, "ParagraphBorder")] {
            if !on {
                continue;
            }
            let val = |k: &str| num(&format!("{name}{k}"));
            let text = c.at(&format!("{name}Width")) == Some("TextWidth");
            let more = |k: &str| if text { num(k) } else { 0.0 };
            let _ = write!(
                out,
                "<i class=\"sh\" style=\"left:{}pt;right:{}pt;top:{}pt;bottom:{}pt;",
                r2(more("LeftIndent") - val("LeftOffset")),
                r2(more("RightIndent") - val("RightOffset")),
                r2(num("SpaceBefore") - val("TopOffset")),
                r2(num("SpaceAfter") - val("BottomOffset")),
            );
            let tint = c.num(&format!("{name}Tint"));
            let paint = self.styles.paint(c.at(&format!("{name}Color")), tint);
            let color = hex(paint.flat().unwrap_or([255; 3]));
            if name.ends_with("Shading") {
                let _ = write!(out, "background:{color}");
            } else {
                for side in ["Top", "Left", "Bottom", "Right"] {
                    let w = val(&format!("{side}LineWeight"));
                    let _ = write!(
                        out,
                        "border-{}:{}pt solid {color};",
                        side.to_lowercase(),
                        r2(w)
                    );
                }
            }
            if let Some("RoundedCorner") = c.at(&format!("{name}TopLeftCornerOption")) {
                let _ = write!(out, ";border-radius:{}pt", r2(val("TopLeftCornerRadius")));
            }
            out.push_str("\"></i>");
        }
    }

    fn table(&mut self, t: &El, vertical: bool, out: &mut String) {
        let style = self.styles.based(self.styles.of(t, "AppliedTableStyle"));
        let count = |name: &str| t.num(name).unwrap_or(0.0).clamp(0.0, 100_000.0) as usize;
        let cols: Vec<f64> = t
            .all("Column")
            .map(|c| c.num("SingleColumnWidth").unwrap_or(36.0))
            .collect();
        let rows: Vec<f64> = (t.all("Row"))
            .map(|r| {
                r.num("SingleRowHeight")
                    .or(r.num("MinimumHeight"))
                    .unwrap_or(3.0)
            })
            .collect();
        let (head, foot) = (count("HeaderRowCount"), count("FooterRowCount"));
        let (n, m) = (rows.len(), cols.len());
        if n == 0 || m == 0 {
            return;
        }
        let mut cells: Vec<Vec<(usize, &El)>> = vec![Vec::new(); n];
        for c in t.all("Cell") {
            let at = c.at("Name").and_then(|n| n.split_once(':'));
            let Some((x, y)) =
                at.and_then(|(x, y)| Some((x.parse().ok()?, y.parse::<usize>().ok()?)))
            else {
                continue;
            };
            if y < n && x < m {
                cells[y].push((x, c));
            }
        }
        let side = match style.at("TableDirection") {
            Some("RightToLeftDirection") => " dir=\"rtl\"",
            _ => "",
        };
        let space = |name: &str| style.num(name).unwrap_or(0.0).max(0.0);
        let _ = write!(
            out,
            "<table{side} style=\"width:{}pt;margin:{}pt 0 {}pt\"><colgroup>",
            r2(cols.iter().sum::<f64>()),
            r2(space("SpaceBefore")),
            r2(space("SpaceAfter"))
        );
        for w in &cols {
            let _ = write!(out, "<col style=\"width:{}pt\">", r2(*w));
        }
        out.push_str("</colgroup>");
        for (y, list) in cells.iter_mut().enumerate() {
            list.sort_by_key(|c| c.0);
            let zone = if y < head {
                "Header"
            } else if y >= n - foot.min(n) {
                "Footer"
            } else {
                "Body"
            };
            let class = match zone {
                "Header" => " class=\"head\"",
                "Footer" => " class=\"foot\"",
                _ => "",
            };
            let _ = write!(out, "<tr{class} style=\"height:{}pt\">", r2(rows[y]));
            for (x, e) in list {
                self.cell(e, &style, (*x, y), (m, n, head, foot), zone, vertical, out);
            }
            out.push_str("</tr>");
        }
        out.push_str("</table>");
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(
        &mut self,
        e: &El,
        table: &Chain,
        (x, y): (usize, usize),
        (m, n, head, foot): (usize, usize, usize, usize),
        zone: &str,
        vertical: bool,
        out: &mut String,
    ) {
        let mut c = self.styles.of(e, "AppliedCellStyle");
        // 表格样式给整行、头一列、末一列定的单元格样式。
        let edge = match x {
            0 => Some("LeftColumnRegion"),
            _ if x + 1 == m => Some("RightColumnRegion"),
            _ => None,
        };
        let zones = edge
            .filter(|_| zone == "Body")
            .into_iter()
            .map(str::to_owned);
        for z in zones.chain([format!("{zone}Region")]) {
            let id = table.at(&format!("{z}CellStyle"));
            if let Some(id) = id.filter(|i| !i.ends_with("[None]") && !i.is_empty()) {
                c.0.extend(self.styles.named(id).0);
            }
        }
        let span = |name: &str| e.num(name).unwrap_or(1.0).clamp(1.0, 10_000.0) as usize;
        let (across, down) = (span("ColumnSpan"), span("RowSpan"));
        // 隔行、隔列的颜色和线。
        let turn = |kind: &str, i: usize, what: &str| -> Option<(String, bool)> {
            let num = |s: &str| {
                table
                    .num(&format!("{s}{kind}{what}Count"))
                    .unwrap_or(0.0)
                    .max(0.0) as usize
            };
            let (a, b) = (num("Start"), num("End"));
            let skip = table
                .num(&format!("SkipFirstAlternating{what}{kind}s"))
                .unwrap_or(0.0) as usize;
            let last = table
                .num(&format!("SkipLastAlternating{what}{kind}s"))
                .unwrap_or(0.0) as usize;
            let total = if kind == "Row" {
                n - (head + foot).min(n)
            } else {
                m
            };
            if a + b == 0 || i < skip || i + last >= total {
                return None;
            }
            let on = (i - skip) % (a + b) < a;
            Some((
                format!("{}{kind}{what}", if on { "Start" } else { "End" }),
                on,
            ))
        };
        let mut fill = self.styles.paint(c.at("FillColor"), c.num("FillTint"));
        if c.at("FillColor").is_none() && zone == "Body" {
            let picked = turn("Row", y - head, "Fill").or_else(|| turn("Column", x, "Fill"));
            if let Some((p, _)) = picked {
                fill = self.styles.paint(
                    table.at(&format!("{p}Color")),
                    table.num(&format!("{p}Tint")),
                );
            }
        }
        let mut css = String::new();
        if let Some(k) = fill.flat() {
            let _ = write!(css, "background:{};", hex(k));
        }
        for (side, whole, line) in [
            ("Top", y == 0, "Row"),
            ("Bottom", y + down >= n, "Row"),
            ("Left", x == 0, "Column"),
            ("Right", x + across >= m, "Column"),
        ] {
            let own = |k: &str| c.at(&format!("{side}EdgeStroke{k}"));
            let mut weight = own("Weight").and_then(|w| w.parse::<f64>().ok());
            let mut color = own("Color").map(str::to_owned);
            let mut tint = own("Tint").and_then(|w| w.parse::<f64>().ok());
            if whole {
                let of = |k: &str| table.at(&format!("{side}BorderStroke{k}"));
                weight = weight.or_else(|| of("Weight")?.parse().ok());
                color = color.or_else(|| of("Color").map(str::to_owned));
                tint = tint.or_else(|| of("Tint")?.parse().ok());
            } else if weight.is_none() {
                let i = if line == "Row" {
                    y.saturating_sub(head)
                } else {
                    x
                };
                if let Some((p, _)) = turn(line, i, "Stroke") {
                    weight = table.num(&format!("{p}Weight"));
                    color = color.or_else(|| table.at(&format!("{p}Color")).map(str::to_owned));
                    tint = tint.or_else(|| table.num(&format!("{p}Tint")));
                }
            }
            let weight = weight.unwrap_or(1.0).clamp(0.0, 200.0);
            let paint = match &color {
                Some(k) => self.styles.paint(Some(k), tint).flat(),
                None => Some([0; 3]),
            };
            if let Some(k) = paint.filter(|_| weight > 0.0) {
                let kind = own("Type").unwrap_or("").to_lowercase();
                let kind = match () {
                    () if kind.contains("dash") => "dashed",
                    () if kind.contains("dot") => "dotted",
                    () if kind.contains("thin") || kind.contains("thick") => "double",
                    () => "solid",
                };
                let _ = write!(
                    css,
                    "border-{}:{}pt {kind} {};",
                    side.to_lowercase(),
                    r2(weight),
                    hex(k)
                );
            }
        }
        let inset = |side: &str| {
            c.num(&format!("Text{side}Inset"))
                .or_else(|| c.num(&format!("{side}Inset")))
                .unwrap_or(4.0)
                .clamp(0.0, 2000.0)
        };
        let _ = write!(
            css,
            "padding:{}pt {}pt {}pt {}pt;",
            r2(inset("Top")),
            r2(inset("Right")),
            r2(inset("Bottom")),
            r2(inset("Left"))
        );
        css.push_str(match c.at("VerticalJustification") {
            Some("CenterAlign") => "vertical-align:middle;",
            Some("BottomAlign") => "vertical-align:bottom;",
            _ => "",
        });
        let _ = write!(out, "<td");
        for (name, v) in [("colspan", across), ("rowspan", down)] {
            if v > 1 {
                let _ = write!(out, " {name}=\"{v}\"");
            }
        }
        let turned = match c
            .num("RotationAngle")
            .unwrap_or(0.0)
            .rem_euclid(360.0)
            .round() as i32
        {
            90 => "<div style=\"writing-mode:vertical-rl\">",
            270 => "<div style=\"writing-mode:sideways-lr\">",
            _ => "<div>",
        };
        let _ = write!(out, " style=\"{}\">{turned}", escape(&css));
        self.deep += 1;
        if self.deep < 12 {
            self.blocks(e, vertical, 0, out);
        }
        self.deep -= 1;
        out.push_str("</div></td>");
    }
}

impl Reader<'_, '_> {
    fn end(&mut self, look: Option<Rc<Look>>) {
        if let Some(mut p) = self.now.take() {
            p.empty = look;
            self.blocks.push(Block::Para(p));
        }
    }

    fn para(&mut self, style: &El) -> &mut Para {
        let start = &mut self.break_;
        self.now.get_or_insert_with(|| Para {
            style: style.clone(),
            pieces: Vec::new(),
            start: start.take(),
            empty: None,
        })
    }

    /// `para`、`run` 是现在在哪一段、哪一截里。
    fn walk(&mut self, e: &El, para: &El, run: &El, link: Option<&Rc<str>>) {
        let look = (e.is("CharacterStyleRange") || run.is("CharacterStyleRange")).then(|| {
            let c = self
                .desk
                .char_chain(if e.is("CharacterStyleRange") { e } else { run }, para);
            Rc::new(self.desk.look(&c))
        });
        let own = Rc::new(run.clone());
        for k in &e.kids {
            let name = &*k.name;
            match name {
                "ParagraphStyleRange" => self.walk(k, k, run, link),
                "CharacterStyleRange" => {
                    let conditions = k.at("AppliedConditions").unwrap_or("");
                    if conditions
                        .split_whitespace()
                        .any(|c| self.desk.hidden.contains(c))
                    {
                        continue;
                    }
                    let ends = start(k.at("ParagraphBreakType"));
                    self.walk(k, para, k, link);
                    if ends.is_some() {
                        self.break_ = ends;
                    }
                }
                "Content" | "TextVariableInstance" => {
                    let text = match name {
                        "Content" => k.words(),
                        _ => k.at("ResultText").unwrap_or("").to_owned(),
                    };
                    let Some(look) = &look else { continue };
                    if text.is_empty() {
                        continue;
                    }
                    let piece = Piece {
                        text,
                        look: Rc::clone(look),
                        link: link.cloned(),
                        html: None,
                        own: Rc::clone(&own),
                    };
                    self.para(para).pieces.push(piece);
                }
                "Br" => {
                    self.para(para);
                    self.end(look.clone());
                }
                "Table" => {
                    // 表格自己占一段。
                    if self.now.as_ref().is_some_and(|p| !p.pieces.is_empty()) {
                        self.end(None);
                    }
                    self.now = None;
                    self.blocks.push(Block::Table(k.clone()));
                }
                "Footnote" => {
                    self.notes.push(k.clone());
                    let n = self.notes.len();
                    self.html(
                        para,
                        &look,
                        &own,
                        format!("<span class=\"fn\" data-n=\"{n}\">{n}</span>"),
                    );
                }
                "Endnote" => {
                    self.desk.ends += 1;
                    let n = self.desk.ends;
                    self.html(para, &look, &own, format!("<span class=\"fn\">{n}</span>"));
                }
                "HyperlinkTextDestination" => {
                    let id = escape(k.at("Self").unwrap_or(""));
                    self.html(para, &look, &own, format!("<span id=\"d-{id}\"></span>"));
                }
                "HyperlinkTextSource" | "CrossReferenceSource" => {
                    let to = k.at("Self").and_then(|s| self.desk.links.get(s));
                    let to: Option<Rc<str>> = to.map(|s| s.as_str().into());
                    // 自己带着文字样式的，里面没有另写的就用它。
                    let style = k.at("AppliedCharacterStyle").filter(|s| *s != "n");
                    let over = style.filter(|_| k.kid("CharacterStyleRange").is_none());
                    let run = match over {
                        Some(s) => {
                            let mut n = (**run).clone();
                            n.attrs.retain(|a| &*a.0 != "AppliedCharacterStyle");
                            n.attrs.push(("AppliedCharacterStyle".into(), s.into()));
                            El::new(n)
                        }
                        None => run.clone(),
                    };
                    self.walk(k, para, &run, to.as_ref().or(link));
                }
                "Change" if k.at("ChangeType") == Some("DeletedText") => {}
                "HiddenText" | "Note" | "Properties" | "StoryPreference" | "InCopyExportOption" => {
                }
                "" => {}
                _ if is_item(k) => {
                    let html = self.desk.anchored(k);
                    if self.vertical {
                        self.desk.rough += 1;
                    }
                    self.html(para, &look, &own, html);
                }
                _ => self.walk(k, para, run, link),
            }
        }
    }

    fn html(&mut self, para: &El, look: &Option<Rc<Look>>, own: &Rc<El>, html: String) {
        let Some(look) = look else { return };
        let piece = Piece {
            text: String::new(),
            look: Rc::clone(look),
            link: None,
            html: Some(html),
            own: Rc::clone(own),
        };
        self.para(para).pieces.push(piece);
    }
}

fn differ(css: &Css, base: &Css) -> String {
    let mut out = String::new();
    for (i, (v, b)) in css.iter().zip(base).enumerate() {
        let plain = SAY[i].1;
        // 不往里传的，和默认的不一样就要说。
        if if i < ALONE { v != b } else { v != plain } {
            let _ = write!(out, "{}:{v};", SAY[i].0);
        }
    }
    out
}

/// 制表位：在哪儿、怎么对齐、对着哪个字、用什么填。
fn stops(c: &Chain) -> Vec<serde_json::Value> {
    let Some(l) = c.list("TabList") else {
        return Vec::new();
    };
    let one = |i: &El| {
        let say = |name: &str| i.kid(name).map(|k| k.words());
        let kind = match say("Alignment").as_deref() {
            Some("CenterAlign") => "c",
            Some("RightAlign") => "r",
            Some("CharacterAlign") => "d",
            _ => "l",
        };
        let at: f64 = say("Position")?.trim().parse().ok()?;
        let (sign, fill) = (say("AlignmentCharacter"), say("Leader"));
        Some(serde_json::json!([
            at,
            kind,
            sign.unwrap_or_default(),
            fill.unwrap_or_default()
        ]))
    };
    l.all("ListItem").filter_map(one).collect()
}

/// 从 `from` 起到第 `times` 个 `stop` 为止是第几个字。
fn reach(all: &[char], from: usize, stop: &str, times: usize, with: bool) -> usize {
    let times = times.max(1);
    let mut left = times;
    let word = |c: char| !c.is_whitespace();
    let mut i = from;
    while i < all.len() {
        let c = all[i];
        if c == END_NESTED {
            return i;
        }
        let next = all.get(i + 1).copied();
        // 数够了的那一个：到它前面，还是连它也算。
        let hit = match stop {
            "AnyCharacter" => true,
            "AnyWord" => word(c) && next.is_none_or(|n| !word(n)),
            "Letters" => c.is_alphabetic(),
            "Digits" => c.is_numeric(),
            "Sentence" => {
                matches!(c, '.' | '!' | '?' | '\u{3002}' | '\u{ff01}' | '\u{ff1f}')
                    && next.is_none_or(|n| !word(n) || c > '\u{ff}')
            }
            "Tabs" | "TabCharacter" => c == '\t',
            "ForcedLineBreak" => c == '\u{2028}',
            "IndentHereTab" => c == ace(7),
            "EmSpace" => c == '\u{2003}',
            "EnSpace" => c == '\u{2002}',
            "NonbreakingSpace" => c == '\u{a0}',
            "AutoPageNumber" => c == PAGE,
            "SectionMarker" => c == SECTION,
            "EndNestedStyle" | "Dropcap" | "InlineGraphic" | "Repeat" => false,
            s => s.contains(c),
        };
        if hit {
            left -= 1;
            if left == 0 {
                let whole = with
                    || matches!(
                        stop,
                        "AnyCharacter" | "AnyWord" | "Letters" | "Digits" | "Sentence"
                    );
                return if whole { i + 1 } else { i };
            }
        }
        i += 1;
    }
    all.len()
}

/// 按 InDesign 的写法（`01, 02, 03…`、`i, ii, iii…`）编号。
pub fn number(n: u32, format: &str) -> String {
    let first = format.split([',', ' ']).next().unwrap_or("1");
    match first {
        "I" => super::super::prose::abw::roman(n).to_uppercase(),
        "i" => super::super::prose::abw::roman(n).to_lowercase(),
        "A" => grid::letters(n.saturating_sub(1)),
        "a" => grid::letters(n.saturating_sub(1)).to_lowercase(),
        "\u{4e00}" => ariadne_numbers(n),
        f if f.starts_with('0') => format!("{n:0width$}", width = f.len()),
        _ => n.to_string(),
    }
}

/// 一、二、三……
fn ariadne_numbers(n: u32) -> String {
    let digit = |d: u32| {
        [
            "", "\u{4e00}", "\u{4e8c}", "\u{4e09}", "\u{56db}", "\u{4e94}", "\u{516d}", "\u{4e03}",
            "\u{516b}", "\u{4e5d}",
        ][d as usize]
    };
    match n {
        1..=9 => digit(n).to_owned(),
        10..=19 => format!("\u{5341}{}", digit(n - 10)),
        20..=99 => format!("{}\u{5341}{}", digit(n / 10), digit(n % 10)),
        _ => n.to_string(),
    }
}

/// 语言的名字换成网页的写法，断词和挑汉字的写法要用。
fn language(name: &str) -> &'static str {
    let n = name.trim_start_matches("$ID/");
    let first = n.split([':', ' ']).next().unwrap_or("");
    match first {
        "English" if n.contains("UK") => "en-GB",
        "English" => "en",
        "German" => "de",
        "French" => "fr",
        "Spanish" => "es",
        "Italian" => "it",
        "Portuguese" => "pt",
        "Dutch" => "nl",
        "Swedish" => "sv",
        "Danish" => "da",
        "Norwegian" => "nb",
        "Finnish" => "fi",
        "Polish" => "pl",
        "Czech" => "cs",
        "Slovak" => "sk",
        "Slovenian" => "sl",
        "Hungarian" => "hu",
        "Romanian" => "ro",
        "Croatian" => "hr",
        "Russian" => "ru",
        "Ukrainian" => "uk",
        "Bulgarian" => "bg",
        "Greek" => "el",
        "Turkish" => "tr",
        "Japanese" => "ja",
        "Korean" => "ko",
        "Chinese" if n.contains("Simplified") => "zh-Hans",
        "Chinese" => "zh-Hant",
        "Arabic" => "ar",
        "Hebrew" => "he",
        "Hindi" => "hi",
        "Thai" => "th",
        "Vietnamese" => "vi",
        _ => "",
    }
}
