//! 文字文档：换成 Word 的零件。

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use super::super::old::NS;
use super::super::review;
use super::super::xml::{El, Package, escape, number};
use super::draw::{self, Drawn, Spot};
use super::{
    Face, Kind, MASTER, Maker, OUTLINE, Props, Sink, Walk, border, emu, ink, length, percent, twips,
};

const DOC: &str = "word/document.xml";

/// 段落身上最外层的样式：文档的默认值，或者所在形状的。
#[derive(Clone, Default)]
pub struct Base {
    key: String,
    text: Props,
    para: Props,
}

/// 写到哪了。进页眉、脚注、文本框时换一份新的，出来再换回去。
#[derive(Default)]
struct Flow {
    /// 刚写完的段落，属性在哪结束：分节写在那里。
    tail: Option<usize>,
    /// 在正文这一层，能换页、分节。
    top: bool,
    /// 上一段要求在它后面换页。
    broken: bool,
    /// 要放在这一段前面的（自动高度的框）。
    before: String,
    /// 贴着页面的图形，跟着下一段走。
    pending: Vec<El>,
    /// 脚注开头的编号。
    label: Option<Mark>,
}

/// 脚注开头写什么：自动的编号，或者自己定的记号。
#[derive(Clone)]
struct Mark {
    end: bool,
    own: Option<String>,
}

#[derive(Clone, Default)]
struct Section {
    master: String,
    start: Option<f64>,
    follows: bool,
    columns: Option<El>,
    /// 最后几栏不拉平。
    uneven: bool,
}

#[derive(Default)]
pub struct State {
    base: Base,
    flow: Flow,
    section: Section,
    heads: HashMap<String, String>,
    even: bool,
    numbering: String,
    lists: u32,
    /// 列表自己的编号、最后一个用某种样式的列表：接着往下数时要找。
    by_id: HashMap<String, u32>,
    by_style: HashMap<String, u32>,
    outline: Option<u32>,
    notes: [String; 2],
    faces: HashMap<(usize, String, bool), (String, Face)>,
    room: f64,
    relative_tabs: bool,
    /// 所在的节的底色、左右缩进。
    tint: Option<String>,
    inset: (f64, f64),
    /// 从右往左的表格里，格子的左右要对调。
    mirrored: bool,
    /// 连在一起的文本框：名字 → 第几串、第几个。
    pub chains: HashMap<String, (usize, usize)>,
    /// 写着结尾在哪的批注。
    ends: HashSet<String>,
    /// 批注，和它在文件里的编号。
    remarks: Vec<(u64, String)>,
    /// 改过的地方：谁、什么时候、删掉的是什么。
    regions: HashMap<String, El>,
}

/// 在列表里的位置。
#[derive(Clone)]
pub struct Item {
    list: u32,
    style: Option<El>,
    pub level: usize,
    label: bool,
}

fn level_of(style: Option<&El>, level: usize) -> Option<&El> {
    style?
        .kids
        .iter()
        .find(|l| l.num("level") == Some(level as f64))
}

/// 没有样式的列表照样有圆点，一级比一级缩进去；LibreOffice 就是这么写的。
fn plain_list() -> El {
    let levels: String = (1..=10)
        .map(|n| {
            format!(
                "<list-level-style-bullet level=\"{n}\" bullet-char=\"•\"><list-level-properties list-level-position-and-space-mode=\"label-alignment\"><list-level-label-alignment label-followed-by=\"listtab\" text-indent=\"-0.635cm\" margin-left=\"{}cm\"/></list-level-properties></list-level-style-bullet>",
                0.635 * f64::from(n + 1)
            )
        })
        .collect();
    super::super::xml::parse(&format!("<list-style>{levels}</list-style>")).unwrap_or_default()
}

/// 编号的写法。
pub fn count_name(f: &str) -> &'static str {
    match f {
        "a" => "lowerLetter",
        "A" => "upperLetter",
        "i" => "lowerRoman",
        "I" => "upperRoman",
        "" => "none",
        "1st" => "ordinal",
        f => match f.chars().next().unwrap_or('1') {
            '一' => "chineseCounting",
            '壹' if f.contains('貳') => "ideographLegalTraditional",
            '壹' => "chineseLegalSimplified",
            '壱' => "japaneseLegal",
            '甲' => "ideographTraditional",
            '子' => "ideographZodiac",
            '①' => "decimalEnclosedCircle",
            '１' => "decimalFullWidth",
            'ア' | 'ｱ' => "aiueo",
            'イ' | 'ｲ' => "iroha",
            '가' => "ganada",
            'ㄱ' => "chosung",
            '일' => "koreanCounting",
            'א' if f.contains('ק') => "hebrew1",
            'א' => "hebrew2",
            'أ' | 'ا' if f.contains('ج') => "arabicAbjad",
            'أ' | 'ا' => "arabicAlpha",
            '١' => "arabicNumbers",
            'ก' => "thaiLetters",
            '๑' => "thaiNumbers",
            'क' => "hindiVowels",
            '१' => "hindiNumbers",
            'А' => "russianUpper",
            'а' => "russianLower",
            'Α' => "greekUpper",
            'α' => "greekLower",
            _ => "decimal",
        },
    }
}

impl Maker<'_> {
    pub fn document(mut self) -> Option<Package> {
        self.part = DOC.into();
        self.parts.link("", "officeDocument", DOC);
        let first = self
            .o
            .master("Standard")
            .or(self.o.masters.first())
            .and_then(|m| m.at("name"))
            .unwrap_or("")
            .to_owned();
        self.text.section.master = first.clone();
        self.text.base = Base::default();
        self.text.relative_tabs =
            self.o.setting("TabsRelativeToIndent").as_deref() != Some("false");
        self.text.flow.top = true;
        let mut ends = Vec::new();
        self.o.body.find_all("annotation-end", &mut ends);
        self.text.chains = chains(&self.o.body);
        self.text.ends = ends
            .iter()
            .filter_map(|e| e.at("name").map(str::to_owned))
            .collect();
        let changes = self.o.body.kid("tracked-changes");
        for r in changes.iter().flat_map(|c| c.all("changed-region")) {
            if let (Some(id), Some(k)) = (r.at("id"), r.kids.first()) {
                self.text.regions.insert(id.to_owned(), k.clone());
            }
        }
        let paper = self.paper(&first);
        self.text.room = paper.at("page-width").and_then(length).unwrap_or(595.3)
            - margin(&paper, "left")
            - margin(&paper, "right");
        let mut out = String::new();
        if self.kind == Kind::Formula {
            let _ = write!(out, "<p>{}</p>", super::super::math::raw(&self.o.body));
        } else {
            self.blocks(&self.o.body.kids, None, &mut out);
            if !self.text.flow.pending.is_empty() {
                self.paragraph(&El::default(), None, &mut out);
            }
        }
        let last = self.section();
        self.parts.put(
            DOC,
            format!("<document {NS}><body>{out}{last}</body></document>"),
        );

        self.parts.put(
            "word/numbering.xml",
            format!("<numbering {NS}>{}</numbering>", self.text.numbering),
        );
        self.parts.link(DOC, "numbering", "word/numbering.xml");
        for (i, n) in ["footnote", "endnote"].iter().enumerate() {
            let path = format!("word/{n}s.xml");
            let body = std::mem::take(&mut self.text.notes[i]);
            self.parts.put(&path, format!("<{n}s {NS}>{body}</{n}s>"));
            self.parts.link(DOC, &format!("{n}s"), &path);
        }
        let mut remarks = std::mem::take(&mut self.text.remarks);
        if !remarks.is_empty() {
            // LibreOffice 把回复倒着写在被回的前面，照编号才是先后。
            remarks.sort_by_key(|r| r.0);
            let all: String = remarks.into_iter().map(|r| r.1).collect();
            let path = "word/comments.xml";
            self.parts
                .put(path, format!("<comments {NS}>{all}</comments>"));
            self.parts.link(DOC, "comments", path);
        }
        let ways: String = ["footnote", "endnote"]
            .iter()
            .filter_map(|n| {
                let c = self.o.common.get("notes")?.get(*n)?;
                Some(format!(
                    "<{n}Pr><numFmt val=\"{}\"/><numStart val=\"{}\"/><numRestart val=\"{}\"/></{n}Pr>",
                    count_name(c.at("num-format")?),
                    c.num("start-value").unwrap_or(0.0).max(0.0) + 1.0,
                    match c.at("start-numbering-at") {
                        Some("chapter") => "eachSect",
                        Some("page") => "eachPage",
                        _ => "continuous",
                    }
                ))
            })
            .collect();
        let defaults = self.o.defaults("paragraph");
        let tab = defaults
            .as_ref()
            .and_then(|d| {
                d.kid("paragraph-properties")?
                    .at("tab-stop-distance")
                    .and_then(length)
            })
            .unwrap_or(35.45);
        let face = self.o.face(
            &Props(
                defaults
                    .iter()
                    .filter_map(|d| d.kid("text-properties").cloned())
                    .collect(),
            ),
            false,
            12.0,
        );
        let lang = if face.lang.is_empty() {
            crate::home::home().tag
        } else {
            &face.lang
        };
        self.parts.put(
            "word/settings.xml",
            format!(
                "<settings><defaultTabStop val=\"{}\"/>{}{ways}<compat><openDocument/><adjustLineHeightInTable/>{}<compatSetting name=\"compatibilityMode\" val=\"15\"/></compat>\
                 <themeFontLang eastAsia=\"{lang}\"/></settings>",
                twips(tab),
                if self.text.even { "<evenAndOddHeaders/>" } else { "" },
                // 段后和下一段的段前：加起来，还是取大的。
                [
                    // 老文档没写这一项，LibreOffice 当作要加。
                    if self.o.setting("AddParaTableSpacing").map_or(!self.o.microsoft, |v| v == "true") { "<doNotUseHTMLParagraphAutoSpacing/>" } else { "" },
                    if self.o.setting("AddParaSpacingToTableCells").as_deref() == Some("true") { "" } else { "<noCellGap/>" },
                ]
                .concat()
            ),
        );
        self.parts.link(DOC, "settings", "word/settings.xml");
        // 段落的样子都直接写在段上，这里只留名字，同一种样式之间不空行时要比。
        let mut styles = String::from(
            "<docDefaults><rPrDefault><rPr><sz val=\"24\"/></rPr></rPrDefault></docDefaults>",
        );
        for n in self
            .o
            .common
            .get("paragraph")
            .iter()
            .flat_map(|t| t.keys())
            .filter(|n| !n.is_empty())
        {
            let n = escape(n);
            let _ = write!(
                styles,
                "<style type=\"paragraph\" styleId=\"{n}\"><name val=\"{n}\"/></style>"
            );
        }
        self.parts
            .put("word/styles.xml", format!("<styles>{styles}</styles>"));
        self.parts.link(DOC, "styles", "word/styles.xml");
        Some(self.parts.finish())
    }

    // ---- 分节和页眉页脚 ----

    fn paper(&self, master: &str) -> Props {
        let l = self
            .o
            .master(master)
            .and_then(|m| m.at("page-layout-name"))
            .and_then(|n| self.o.style(MASTER, "page", n));
        Props(
            l.and_then(|l| l.kid("page-layout-properties"))
                .cloned()
                .into_iter()
                .collect(),
        )
    }

    /// 现在这一节的设置。
    fn section(&mut self) -> String {
        let s = self.text.section.clone();
        let master = self.o.master(&s.master).cloned().unwrap_or_default();
        // “首页”只管一页，接着用下一种：Word 里是首页不同。
        let next = master
            .at("next-style-name")
            .filter(|n| *n != s.master && !n.is_empty())
            .and_then(|n| self.o.master(n))
            .cloned();
        let main = next.as_ref().unwrap_or(&master);
        let name = main.at("name").unwrap_or("").to_owned();
        let p = self.paper(&name);
        let mut o = String::from("<sectPr>");
        let _ = write!(
            o,
            "<type val=\"{}\"/>",
            if s.follows { "continuous" } else { "nextPage" }
        );
        for (m, first) in [(Some(main), false), (next.as_ref().map(|_| &master), true)] {
            if let Some(m) = m {
                o.push_str(&self.heads(m, first));
            }
        }
        if next.is_some()
            || main.kid("header-first").is_some()
            || main.kid("footer-first").is_some()
        {
            o.push_str("<titlePg/>");
        }
        o.push_str(&self.geometry(main, s.columns.as_ref(), s.uneven));
        // 首页的纸和边距可以跟后面的不一样，这是 Word 没有的。
        if next.is_some() {
            let g = self.geometry(&master, s.columns.as_ref(), s.uneven);
            let _ = write!(o, "<first>{g}</first>");
        }
        let _ = write!(
            o,
            "<pgNumType fmt=\"{}\"",
            count_name(p.at("num-format").unwrap_or("1"))
        );
        if let Some(n) = s.start {
            let _ = write!(o, " start=\"{n}\"");
        }
        o.push_str("/>");
        // 稿纸网格：行距按格子走。
        let kind = match p.at("layout-grid-mode") {
            Some("line") => "lines",
            Some("both" | "both-nospace") => "linesAndChars",
            _ => "",
        };
        if let Some(h) = p
            .len("layout-grid-base-height")
            .filter(|_| !kind.is_empty())
        {
            let more = if kind == "linesAndChars" {
                p.len("layout-grid-ruby-height").unwrap_or(0.0)
            } else {
                0.0
            };
            let _ = write!(
                o,
                "<docGrid type=\"{kind}\" linePitch=\"{}\"/>",
                twips(h + more)
            );
        }
        if p.at("writing-mode").is_some_and(|m| m.starts_with("tb")) {
            o.push_str("<textDirection val=\"tbRl\"/>");
        }
        let lines = self.o.common.get("linenumbering-configuration");
        if let Some(l) = lines
            .and_then(|t| t.values().next())
            .filter(|l| l.at("number-lines") != Some("false"))
        {
            let _ = write!(
                o,
                "<lnNumType countBy=\"{}\" distance=\"{}\" restart=\"{}\"/>",
                l.num("increment").unwrap_or(1.0).max(1.0),
                twips(l.at("offset").and_then(length).unwrap_or(14.0)),
                if l.at("restart-on-page") == Some("true") {
                    "newPage"
                } else {
                    "continuous"
                }
            );
        }
        o.push_str("</sectPr>");
        o
    }

    /// 一种版面的纸张、边距、边框和分栏。
    fn geometry(&self, master: &El, columns: Option<&El>, uneven: bool) -> String {
        let p = self.paper(master.at("name").unwrap_or(""));
        let side = |n: &str| margin(&p, n) + p.side("padding", n).and_then(length).unwrap_or(0.0);
        let layout = master
            .at("page-layout-name")
            .and_then(|n| self.o.style(MASTER, "page", n))
            .cloned()
            .unwrap_or_default();
        // 高度里已经算上了和正文之间的空。
        let band = |tag: &str| {
            let shown = master
                .kid(tag)
                .is_some_and(|h| h.at("display") != Some("false"));
            let h = layout
                .kid(&format!("{tag}-style"))
                .filter(|_| shown)
                .and_then(|h| h.kid("header-footer-properties"));
            h.and_then(|h| {
                h.at("min-height")
                    .or_else(|| h.at("height"))
                    .and_then(length)
            })
            .unwrap_or(0.0)
        };
        let (top, bottom, head, foot) =
            (side("top"), side("bottom"), band("header"), band("footer"));
        let l = |n: &str, d: f64| p.len(n).unwrap_or(d);
        let mut o = String::new();
        let _ = write!(
            o,
            "<pgSz w=\"{}\" h=\"{}\"/>",
            twips(l("page-width", 595.3)),
            twips(l("page-height", 841.9))
        );
        let _ = write!(
            o,
            "<pgMar top=\"{}\" right=\"{}\" bottom=\"{}\" left=\"{}\" header=\"{}\" footer=\"{}\" gutter=\"0\"/>",
            twips(top + head),
            twips(side("right")),
            twips(bottom + foot),
            twips(side("left")),
            twips(top),
            twips(bottom)
        );
        let mut edges = String::new();
        for n in ["top", "left", "bottom", "right"] {
            // 边框沿着页边距，把页眉页脚也圈在里面。
            edges.push_str(&edge(n, p.side("border", n), margin(&p, n)).unwrap_or_default());
        }
        if !edges.is_empty() {
            let _ = write!(o, "<pgBorders offsetFrom=\"page\">{edges}</pgBorders>");
        }
        let room = l("page-width", 595.3) - side("left") - side("right");
        let cols = columns.or_else(|| p.kid("columns"));
        if let Some(c) = cols.filter(|c| c.num("column-count").unwrap_or(1.0) > 1.0) {
            let gap = c.at("column-gap").and_then(length).unwrap_or(0.0);
            let own: Vec<(f64, f64, f64)> = c
                .all("column")
                .map(|c| {
                    let l = |n: &str| c.at(n).and_then(length).unwrap_or(0.0);
                    (
                        c.at("rel-width")
                            .and_then(|w| number(w.trim_end_matches('*')))
                            .unwrap_or(1.0),
                        l("start-indent"),
                        l("end-indent"),
                    )
                })
                .collect();
            let sep = u8::from(c.kid("column-sep").is_some());
            let count = c.num("column-count").unwrap_or(1.0);
            let even = own.windows(2).all(|w| (w[0].0 - w[1].0).abs() < 2.0);
            let space = if gap > 0.0 {
                gap
            } else {
                own.windows(2)
                    .map(|w| w[0].2 + w[1].1)
                    .next()
                    .unwrap_or(0.0)
            };
            let _ = write!(
                o,
                "<cols num=\"{count}\" sep=\"{sep}\" level=\"{}\" space=\"{}\" equalWidth=\"{}\">",
                u8::from(!uneven),
                twips(space),
                u8::from(even || own.is_empty())
            );
            if !even {
                let sum: f64 = own.iter().map(|c| c.0).sum::<f64>().max(1.0);
                for (i, c) in own.iter().enumerate() {
                    let space = c.2 + own.get(i + 1).map_or(0.0, |n| n.1);
                    let _ = write!(
                        o,
                        "<col w=\"{}\" space=\"{}\"/>",
                        twips(room * c.0 / sum - c.1 - c.2),
                        twips(space)
                    );
                }
            }
            o.push_str("</cols>");
        }
        o
    }

    /// 整页的底色、底图和影子：垫在最下面的方块，放在页眉里，每页都有。
    fn backing(&mut self, p: &Props) -> String {
        let (w, h) = (
            p.len("page-width").unwrap_or(595.3),
            p.len("page-height").unwrap_or(841.9),
        );
        // 没写的，底色铺满整张纸；带影子的是一块“纸”，只到页边距。
        let framed = p.at("shadow").is_some_and(|s| s != "none");
        let whole = match p.at("background-size") {
            Some("border") => false,
            Some(_) => true,
            None => !framed,
        };
        let (l, t) = (margin(p, "left"), margin(p, "top"));
        let area = if whole {
            (0.0, 0.0, w, h)
        } else {
            (
                l,
                t,
                w - l - margin(p, "right"),
                h - t - margin(p, "bottom"),
            )
        };
        let rect = |(x, y, w, h): (f64, f64, f64, f64), fill: &str| {
            format!(
                "<r><drawing><anchor behindDoc=\"1\" paper=\"1\"><positionH relativeFrom=\"page\"><posOffset>{}</posOffset></positionH><positionV relativeFrom=\"page\"><posOffset>{}</posOffset></positionV>\
                 <extent cx=\"{2}\" cy=\"{3}\"/><wrapNone/><graphic><graphicData><wsp><spPr><xfrm><off x=\"0\" y=\"0\"/><ext cx=\"{2}\" cy=\"{3}\"/></xfrm><prstGeom prst=\"rect\"/>{fill}<ln><noFill/></ln></spPr></wsp></graphicData></graphic></anchor></drawing></r>",
                emu(x),
                emu(y),
                emu(w),
                emu(h)
            )
        };
        let mut o = String::new();
        let mut fill = self.fill(p, false);
        if let Some((c, x, y)) = p
            .at("shadow")
            .and_then(super::draw::cast)
            .filter(|_| !whole)
        {
            o.push_str(&rect(
                (area.0 + x, area.1 + y, area.2, area.3),
                &format!("<solidFill><srgbClr val=\"{c}\"/></solidFill>"),
            ));
            if fill == "<noFill/>" {
                fill = "<solidFill><srgbClr val=\"FFFFFF\"/></solidFill>".into();
            }
        }
        if fill != "<noFill/>" {
            o.push_str(&rect(area, &fill));
        }
        // 只放一张、不铺满的底图。
        let one = p
            .kid("background-image")
            .filter(|i| i.at("repeat") == Some("no-repeat"))
            .cloned();
        if let Some(i) = one.filter(|_| p.at("fill").is_none())
            && let Some((iw, ih)) = self.natural(&i)
            && let Some(id) = self.picture(&i)
        {
            let at = i.at("position").unwrap_or("center").to_owned();
            let put = |low: &str, high: &str, from: f64, room: f64, size: f64| {
                if at.contains(low) {
                    from
                } else if at.contains(high) {
                    from + room - size
                } else {
                    from + (room - size) / 2.0
                }
            };
            let (iw, ih) = (iw.min(area.2), ih.min(area.3));
            let spot = (
                put("left", "right", area.0, area.2, iw),
                put("top", "bottom", area.1, area.3, ih),
                iw,
                ih,
            );
            o.push_str(&rect(
                spot,
                &format!(
                    "<blipFill><blip r:embed=\"{id}\"/><stretch><fillRect/></stretch></blipFill>"
                ),
            ));
        }
        o
    }

    /// 一种版面的页眉页脚；`first` 只要首页的。
    fn heads(&mut self, master: &El, first: bool) -> String {
        let key = format!("{}|{first}", master.at("name").unwrap_or(""));
        if let Some(h) = self.text.heads.get(&key) {
            return h.clone();
        }
        let mut o = String::new();
        for (tag, kind, short) in [("header", "header", "hdr"), ("footer", "footer", "ftr")] {
            let pick: &[(&str, &str)] = if first {
                &[("", "first")]
            } else {
                &[("", "default"), ("-left", "even"), ("-first", "first")]
            };
            for (more, to) in pick {
                let e = master
                    .kid(&format!("{tag}{more}"))
                    .filter(|h| h.at("display") != Some("false"));
                if e.is_none() && !more.is_empty() {
                    continue;
                }
                self.text.even |= *to == "even";
                let path = format!("word/{tag}{}.xml", self.next());
                let part = std::mem::replace(&mut self.part, path.clone());
                let scope = std::mem::replace(&mut self.scope, MASTER);
                let flow = std::mem::take(&mut self.text.flow);
                let mut body = String::new();
                if let Some(e) = e {
                    self.blocks(&e.kids, None, &mut body);
                }
                // 内容和正文之间至少留这么多；写了 dynamic-spacing 的可以挤掉。
                let look = master
                    .at("page-layout-name")
                    .and_then(|n| self.o.style(MASTER, "page", n));
                let look = look.and_then(|l| {
                    l.kid(&format!("{tag}-style"))?
                        .kid("header-footer-properties")
                });
                let gap = look
                    .filter(|h| h.at("dynamic-spacing") != Some("true"))
                    .and_then(|h| {
                        h.at(if tag == "header" {
                            "margin-bottom"
                        } else {
                            "margin-top"
                        })
                        .and_then(length)
                    });
                if let Some(look) = look.filter(|_| !body.is_empty()) {
                    // 有自己的底色、边框和最小高度；和正文之间的空在框外面。
                    let p = Props(vec![look.clone()]);
                    let low = p
                        .at("min-height")
                        .or_else(|| p.at("height"))
                        .and_then(length)
                        .unwrap_or(0.0);
                    let space = p
                        .side("margin", if tag == "header" { "bottom" } else { "top" })
                        .and_then(length)
                        .unwrap_or(0.0);
                    let mut b = format!(
                        "<band min=\"{}\" gap=\"{}\" after=\"{}\"",
                        twips((low - space).max(0.0)),
                        twips(gap.unwrap_or(0.0)),
                        u8::from(tag == "header")
                    );
                    if let Some(c) = p.at("background-color").and_then(ink).or_else(|| {
                        p.at("fill-color")
                            .filter(|_| p.at("fill") == Some("solid"))
                            .and_then(ink)
                    }) {
                        let _ = write!(b, " fill=\"{c}\"");
                    }
                    for n in ["left", "right"] {
                        let _ = write!(
                            b,
                            " {n}=\"{}\"",
                            twips(p.side("margin", n).and_then(length).unwrap_or(0.0))
                        );
                    }
                    b.push('>');
                    for n in ["top", "right", "bottom", "left"] {
                        b.push_str(
                            &edge(
                                n,
                                p.side("border", n),
                                p.side("padding", n).and_then(length).unwrap_or(0.0),
                            )
                            .unwrap_or_default(),
                        );
                    }
                    b.push_str("</band>");
                    body.push_str(&b);
                }
                if body.is_empty() {
                    // 没有页眉也要写明，不然会接着用上一节的。
                    body.push_str("<p><pPr><spacing line=\"1\" lineRule=\"exact\"/></pPr></p>");
                }
                if tag == "header" {
                    let back = self.backing(&self.paper(master.at("name").unwrap_or("")));
                    if !back.is_empty() {
                        body = format!(
                            "<p><pPr><spacing line=\"1\" lineRule=\"exact\"/></pPr>{back}</p>{body}"
                        );
                    }
                }
                self.text.flow = flow;
                self.scope = scope;
                self.part = part;
                self.parts
                    .put(&path, format!("<{short} {NS}>{body}</{short}>"));
                let id = self.parts.link(DOC, kind, &path);
                let _ = write!(o, "<{kind}Reference type=\"{to}\" r:id=\"{id}\"/>");
            }
        }
        self.text.heads.insert(key, o.clone());
        o
    }

    /// 在这里结束一节。
    fn cut(&mut self, out: &mut String) {
        let s = self.section();
        match self.text.flow.tail.take() {
            Some(at) => out.insert_str(at, &s),
            None => {
                let _ = write!(
                    out,
                    "<p><pPr><spacing before=\"0\" after=\"0\" line=\"20\" lineRule=\"exact\"/>{s}</pPr></p>"
                );
            }
        }
    }

    // ---- 一块一块的内容 ----

    fn blocks(&mut self, kids: &[El], item: Option<&Item>, out: &mut String) {
        for k in kids {
            match &*k.name {
                "p" | "h" => {
                    let item = item.cloned().or_else(|| self.numbered(k));
                    self.paragraph(k, item, out);
                }
                "list" => self.list(k, None, out),
                "table" => self.table(k, out),
                "section" if k.at("display") == Some("none") => {}
                "section" => {
                    let s = self
                        .o
                        .style(self.scope, "section", k.at("style-name").unwrap_or(""))
                        .cloned();
                    let uneven = s
                        .as_ref()
                        .and_then(|s| s.kid("section-properties")?.at("dont-balance-text-columns"))
                        == Some("true");
                    let own = s.as_ref().and_then(|s| s.kid("section-properties"));
                    let own = Props(own.cloned().into_iter().collect());
                    let side = |n: &str| own.side("margin", n).and_then(length).unwrap_or(0.0);
                    let (l, r) = self.text.inset;
                    let tint = own.at("background-color").and_then(ink);
                    let tint = tint.or_else(|| self.text.tint.clone());
                    let tint = std::mem::replace(&mut self.text.tint, tint);
                    self.text.inset = (l + side("left"), r + side("right"));
                    let cols = s.and_then(|s| s.down("section-properties/columns").cloned());
                    if !self.text.flow.top
                        || cols
                            .as_ref()
                            .is_none_or(|c| c.num("column-count").unwrap_or(1.0) < 2.0)
                    {
                        self.blocks(&k.kids, None, out);
                        (self.text.tint, self.text.inset) = (tint, (l, r));
                        continue;
                    }
                    if !out.is_empty() {
                        self.cut(out);
                        self.text.section.follows = true;
                        self.text.section.start = None;
                    }
                    let old = std::mem::replace(&mut self.text.section.columns, cols);
                    self.text.section.uneven = uneven;
                    self.blocks(&k.kids, None, out);
                    self.cut(out);
                    self.text.section.columns = old;
                    self.text.section.uneven = false;
                    self.text.section.follows = true;
                    self.text.section.start = None;
                    (self.text.tint, self.text.inset) = (tint, (l, r));
                }
                "index-body" | "table-of-content" | "illustration-index" | "table-index"
                | "object-index" | "user-index" | "alphabetical-index" | "bibliography"
                | "index-title" => self.blocks(&k.kids, None, out),
                // 单独一段的列表项，靠编号认出是不是同一个列表。
                "numbered-paragraph" => {
                    let style = k
                        .at("style-name")
                        .and_then(|n| self.o.style(self.scope, "list", n))
                        .cloned()
                        .or_else(|| Some(plain_list()));
                    let id = k.at("list-id").map(|i| format!("numbered {i}"));
                    let known = id.as_ref().and_then(|i| self.text.by_id.get(i)).copied();
                    let list = known.unwrap_or_else(|| self.new_list(style.as_ref(), None));
                    if let Some(i) = id {
                        self.text.by_id.insert(i, list);
                    }
                    let item = Item {
                        list,
                        style,
                        level: k.num("level").unwrap_or(1.0).clamp(1.0, 10.0) as usize,
                        label: true,
                    };
                    self.blocks(&k.kids, Some(&item), out);
                }
                "a" => self.blocks(&k.kids, None, out),
                "frame" | "g" => self.text.flow.pending.push(k.clone()),
                n if draw::is_shape(n) => self.text.flow.pending.push(k.clone()),
                _ => {}
            }
        }
    }

    /// 标题自己带的编号，不在列表里。
    fn numbered(&mut self, e: &El) -> Option<Item> {
        let level = e
            .num("outline-level")
            .filter(|_| e.is("h") && e.at("is-list-header") != Some("true"))?
            as usize;
        let style = self.o.style(MASTER, "list", OUTLINE).cloned();
        let l = level_of(style.as_ref(), level)?;
        if l.at("num-format").unwrap_or("").is_empty()
            && l.at("num-prefix").is_none()
            && l.at("num-suffix").is_none()
        {
            return None;
        }
        let list = self.headings(style.as_ref());
        Some(Item {
            list,
            style,
            level,
            label: true,
        })
    }

    fn headings(&mut self, style: Option<&El>) -> u32 {
        if let Some(n) = self.text.outline {
            return n;
        }
        let n = self.new_list(style, None);
        self.text.outline = Some(n);
        n
    }

    fn new_list(&mut self, style: Option<&El>, start: Option<(usize, f64)>) -> u32 {
        self.text.lists += 1;
        let n = self.text.lists;
        let mut o = format!("<abstractNum abstractNumId=\"{n}\">");
        for level in 1..=10 {
            let Some(l) = level_of(style, level) else {
                continue;
            };
            let from = start
                .filter(|s| s.0 == level)
                .map(|s| s.1)
                .or_else(|| l.num("start-value"))
                .unwrap_or(1.0);
            let _ = write!(o, "<lvl ilvl=\"{}\"><start val=\"{from}\"/>", level - 1);
            let (before, after) = (
                l.at("num-prefix").unwrap_or(""),
                l.at("num-suffix").unwrap_or(""),
            );
            if let Some(c) = l.at("bullet-char") {
                // 前后缀不管：LibreOffice 会把符号又写一遍在后缀里，它自己也不显示。
                let _ = write!(
                    o,
                    "<numFmt val=\"bullet\"/><lvlText val=\"{}\"/>",
                    escape(c)
                );
            } else if l.name.ends_with("-image") {
                o.push_str("<numFmt val=\"bullet\"/><lvlText val=\"•\"/>");
                // 图片当符号：图片登记在编号那一份里。
                let part = std::mem::replace(&mut self.part, "word/numbering.xml".into());
                if let Some(id) = self.picture(l) {
                    let k = self.next();
                    let _ = write!(o, "<lvlPicBulletId val=\"{k}\"/>");
                    let _ = write!(
                        self.text.numbering,
                        "<numPicBullet numPicBulletId=\"{k}\"><pict><imagedata r:id=\"{id}\"/></pict></numPicBullet>"
                    );
                }
                self.part = part;
            } else {
                if l.at("is-legal") == Some("true") {
                    o.push_str("<isLgl/>");
                }
                let f = l.at("num-format").unwrap_or("");
                let text = match l.at("num-list-format") {
                    // 新的写法：`%1%.%2%.`。
                    Some(t) if !f.is_empty() => (1..=10).fold(t.to_owned(), |t, i| {
                        t.replace(&format!("%{i}%"), &format!("%{i}"))
                    }),
                    _ => {
                        let shown = l
                            .num("display-levels")
                            .unwrap_or(1.0)
                            .clamp(1.0, level as f64) as usize;
                        let list: Vec<String> = (level - shown + 1..=level)
                            .filter(|i| {
                                level_of(style, *i)
                                    .is_some_and(|l| !l.at("num-format").unwrap_or("").is_empty())
                            })
                            .map(|i| format!("%{i}"))
                            .collect();
                        format!("{before}{}{after}", list.join("."))
                    }
                };
                // 没有数字、只有前后缀的也要显示。
                let kind = if f.is_empty() {
                    "bullet"
                } else {
                    count_name(f)
                };
                let _ = write!(
                    o,
                    "<numFmt val=\"{kind}\"/><lvlText val=\"{}\"/>",
                    escape(&text)
                );
            }
            let lp = l.kid("list-level-properties").cloned().unwrap_or_default();
            let after = lp
                .kid("list-level-label-alignment")
                .and_then(|a| a.at("label-followed-by"))
                .unwrap_or("listtab");
            let _ = write!(
                o,
                "<suff val=\"{}\"/>",
                match after {
                    "space" => "space",
                    "nothing" => "nothing",
                    _ => "tab",
                }
            );
            let jc = match lp.at("text-align") {
                Some("end" | "right") => "right",
                Some("center") => "center",
                _ => "left",
            };
            let _ = write!(o, "<lvlJc val=\"{jc}\"/>");
            // 编号自己的样子：字符样式，再加上写在级别里的。
            let mut p = Props(l.kid("text-properties").cloned().into_iter().collect());
            p.0.extend(
                Props::of(
                    &self
                        .o
                        .chain(self.scope, "text", l.at("style-name").unwrap_or("")),
                    "text-properties",
                )
                .0,
            );
            o.push_str(&self.mark_look(&p));
            o.push_str("</lvl>");
        }
        let _ = write!(
            o,
            "</abstractNum><num numId=\"{n}\"><abstractNumId val=\"{n}\"/></num>"
        );
        self.text.numbering.push_str(&o);
        n
    }

    /// 编号的字：只写明白说了的，其余跟着段落。
    fn mark_look(&self, p: &Props) -> String {
        if p.0.is_empty() {
            return String::new();
        }
        let f = self.o.face(p, false, 0.0);
        let mut o = String::from("<rPr>");
        if !f.latin.is_empty() {
            let _ = write!(
                o,
                "<rFonts ascii=\"{0}\" hAnsi=\"{0}\" eastAsia=\"{0}\"/>",
                escape(&f.latin)
            );
        }
        for (n, tag, on) in [("font-weight", "b", f.bold), ("font-style", "i", f.italic)] {
            if p.at(n).is_some() {
                let _ = write!(o, "<{tag} val=\"{}\"/>", u8::from(on));
            }
        }
        if let Some(c) = &f.color {
            let _ = write!(o, "<color val=\"{c}\"/>");
        }
        if f.size > 1.0 {
            let _ = write!(o, "<sz val=\"{}\"/>", f.size * 2.0);
        }
        o.push_str("</rPr>");
        o
    }

    fn list(&mut self, e: &El, outer: Option<&Item>, out: &mut String) {
        let name = e.at("style-name").map(str::to_owned);
        let style = match &name {
            Some(n) => self.o.style(self.scope, "list", n).cloned(),
            None => outer.and_then(|o| o.style.clone()),
        };
        let style = style.or_else(|| Some(plain_list()));
        let level = outer.map_or(1, |o| o.level + 1);
        let is_outline = style.as_ref().is_some_and(|s| s.is("outline-style"));
        let same = |a: &Option<El>, b: &Option<El>| {
            a.as_ref().and_then(|s| s.at("name")) == b.as_ref().and_then(|s| s.at("name"))
        };
        let key = style
            .as_ref()
            .and_then(|s| s.at("name"))
            .unwrap_or("")
            .to_owned();
        let mut list = if is_outline {
            self.headings(style.as_ref())
        } else if let Some(o) = outer.filter(|o| same(&o.style, &style)) {
            o.list
        } else if let Some(n) = e.at("continue-list").and_then(|i| self.text.by_id.get(i)) {
            *n
        } else if let Some(n) = self
            .text
            .by_style
            .get(&key)
            .filter(|_| e.at("continue-numbering") == Some("true"))
        {
            *n
        } else {
            self.new_list(style.as_ref(), None)
        };
        let note = |m: &mut Self, list: u32| {
            if let Some(i) = e.at("id") {
                m.text.by_id.insert(i.to_owned(), list);
            }
            m.text.by_style.insert(key.clone(), list);
        };
        note(self, list);
        for i in e
            .kids
            .iter()
            .filter(|k| k.is("list-item") || k.is("list-header"))
        {
            if let Some(v) = i.num("start-value") {
                list = self.new_list(style.as_ref(), Some((level, v)));
                note(self, list);
            }
            let mut label = i.is("list-item");
            for k in &i.kids {
                let item = Item {
                    list,
                    style: style.clone(),
                    level,
                    label,
                };
                match &*k.name {
                    "p" | "h" => {
                        let label =
                            std::mem::take(&mut label) && k.at("is-list-header") != Some("true");
                        self.paragraph(k, Some(Item { label, ..item }), out);
                    }
                    "list" => {
                        self.list(k, Some(&item), out);
                        label = false;
                    }
                    _ => self.blocks(std::slice::from_ref(k), None, out),
                }
            }
        }
    }

    fn face(&mut self, w: &Walk, east: bool) -> (String, Face) {
        let key = (self.scope, w.key.clone(), east);
        if let Some(f) = self.text.faces.get(&key) {
            return f.clone();
        }
        let mut p = w.props.clone();
        p.0.extend(self.text.base.text.0.iter().cloned());
        let f = self.o.face(&p, east, 12.0);
        let v = (f.word(), f);
        self.text.faces.insert(key, v.clone());
        v
    }

    fn paragraph(&mut self, e: &El, item: Option<Item>, out: &mut String) {
        let o = self.o;
        let name = e.at("style-name").unwrap_or("");
        let chain = o.chain(self.scope, "paragraph", name);
        let mut p = Props::of(&chain, "paragraph-properties");
        p.0.extend(self.text.base.para.0.iter().cloned());
        let mut text = Props::of(&chain, "text-properties");
        if self.text.base.key.is_empty() {
            let d = o.defaults("paragraph");
            p.0.extend(
                d.as_ref()
                    .and_then(|d| d.kid("paragraph-properties").cloned()),
            );
            text.0
                .extend(d.as_ref().and_then(|d| d.kid("text-properties").cloned()));
        }
        // 换一种版面，就要分节。
        let master = chain
            .iter()
            .find_map(|s| s.at("master-page-name"))
            .filter(|m| !m.is_empty() && self.text.flow.top)
            .map(str::to_owned);
        if let Some(m) = master.filter(|m| o.master(m).is_some()) {
            let start = p.at("page-number").and_then(number);
            if !out.is_empty() {
                self.cut(out);
            }
            let columns = self.text.section.columns.take();
            let uneven = self.text.section.uneven;
            self.text.section = Section {
                master: m,
                start,
                follows: false,
                columns,
                uneven,
            };
            self.text.flow.broken = false;
        }

        let mut walk = Walk {
            props: text,
            key: format!("{}|{name}", self.text.base.key),
            blank: true,
            raw: false,
            link: None,
        };
        let pending = std::mem::take(&mut self.text.flow.pending);
        let label = self.text.flow.label.take();
        let mut sink = Runs {
            m: self,
            out: String::new(),
        };
        if let Some(l) = label {
            let look = sink.m.sign(&walk, l.end, false);
            let mark = match l.own {
                // 有的软件在正文里又写了一遍。
                Some(m) if e.words().trim_start().starts_with(&m) => String::new(),
                Some(m) => format!("<t>{}</t>", escape(&m)),
                None if l.end => "<endnoteRef/>".into(),
                None => "<footnoteRef/>".into(),
            };
            if !mark.is_empty() {
                let _ = write!(sink.out, "<r>{look}{mark}</r><r>{look}<t> </t></r>");
            }
        }
        for f in &pending {
            sink.thing(&walk, f);
        }
        o.inline(sink.m.scope, e, &mut walk, &mut sink);
        let mut runs = sink.out;
        out.push_str(&std::mem::take(&mut self.text.flow.before));
        // 首字下沉：头几个字单独放在一个框里，占几行就放大几倍。
        if let Some(d) = p.kid("drop-cap")
            && let Some(lines) = d.num("lines").filter(|n| *n > 1.0)
            && let Some((cap, rest)) = first_letters(&runs, d.at("length").unwrap_or("1"))
        {
            let size = self.face(&walk, true).1.size;
            let gap = d.at("distance").and_then(length).unwrap_or(0.0);
            let _ = write!(
                out,
                "<p><pPr><framePr dropCap=\"drop\" lines=\"{lines}\" wrap=\"around\" hSpace=\"{}\"/><spacing before=\"0\" after=\"0\" line=\"{}\" lineRule=\"exact\"/></pPr>{}</p>",
                twips(gap),
                twips(size * 1.3 * lines),
                resized(&cap, size * 1.3 * lines * 0.93)
            );
            runs = rest;
        }

        let mut pr = String::new();
        if let Some(s) = chain.iter().filter_map(|s| s.at("name")).find(|n| {
            o.common
                .get("paragraph")
                .is_some_and(|t| t.contains_key(*n))
        }) {
            let _ = write!(pr, "<pStyle val=\"{}\"/>", escape(s));
        }
        for (n, tag) in [
            ("keep-with-next", "keepNext"),
            ("keep-together", "keepLines"),
        ] {
            if p.at(n) == Some("always") {
                let _ = write!(pr, "<{tag}/>");
            }
        }
        if p.at("break-before") == Some("page") || std::mem::take(&mut self.text.flow.broken) {
            pr.push_str("<pageBreakBefore/>");
        }
        if p.at("break-before") == Some("column") {
            pr.push_str("<columnBreakBefore/>");
        }
        self.text.flow.broken = p.at("break-after") == Some("page");
        let few = |n: &str| p.at(n).and_then(number).unwrap_or(0.0) >= 2.0;
        let _ = write!(
            pr,
            "<widowControl val=\"{}\"/>",
            u8::from(few("widows") || few("orphans"))
        );

        let face = self.face(&walk, true).1;
        // 缩进：列表的，除非这一段自己另写了。
        let own = Props(
            chain
                .first()
                .filter(|s| {
                    s.at("name").is_some_and(|n| {
                        o.auto[self.scope]
                            .get("paragraph")
                            .is_some_and(|t| t.contains_key(n))
                    })
                })
                .and_then(|s| s.kid("paragraph-properties"))
                .cloned()
                .into_iter()
                .collect(),
        );
        let side = |p: &Props, n: &str| p.side("margin", n).and_then(length);
        let mut left = side(&p, "left").unwrap_or(0.0);
        // 缩进可以写成“两个字宽”：`2ic`。
        let indent = |p: &Props| {
            let v = p.at("text-indent")?;
            length(v).or_else(|| Some(number(v.strip_suffix("ic")?)? * face.size))
        };
        let mut first = indent(&p).unwrap_or(0.0);
        let mut stop = None;
        if let Some(i) = &item {
            let l = level_of(i.style.as_ref(), i.level);
            let lp = l.and_then(|l| l.kid("list-level-properties"));
            if let Some(a) = lp.and_then(|l| l.kid("list-level-label-alignment")) {
                let get = |n: &str| a.at(n).and_then(length);
                left = side(&own, "left")
                    .or_else(|| get("margin-left"))
                    .unwrap_or(0.0);
                first = indent(&own).or_else(|| get("text-indent")).unwrap_or(0.0);
                stop = get("list-tab-stop-position");
            } else if let Some(l) = lp {
                let get = |n: &str| l.at(n).and_then(length).unwrap_or(0.0);
                left = side(&own, "left").unwrap_or(0.0)
                    + get("space-before")
                    + get("min-label-width");
                first = indent(&own).unwrap_or(0.0) - get("min-label-width");
            }
            if i.label {
                let _ = write!(
                    pr,
                    "<numPr><ilvl val=\"{}\"/><numId val=\"{}\"/></numPr>",
                    i.level - 1,
                    i.list
                );
            }
        }
        let left = left + self.text.inset.0;
        let right = side(&p, "right").unwrap_or(0.0) + self.text.inset.1;
        let _ = write!(
            pr,
            "<ind left=\"{}\" right=\"{}\" {}=\"{}\"/>",
            twips(left),
            twips(right),
            if first < 0.0 { "hanging" } else { "firstLine" },
            twips(first.abs())
        );
        let _ = write!(
            pr,
            "<spacing before=\"{}\" after=\"{}\"",
            twips(side(&p, "top").unwrap_or(0.0)),
            twips(side(&p, "bottom").unwrap_or(0.0))
        );
        // 行高的几种写法，近的那一级说了算。
        let height = p.0.iter().find_map(|e| {
            let at = |n: &str| e.at(n).and_then(length).filter(|l| *l > 0.0);
            if let Some(k) = e.at("line-height").and_then(percent) {
                return Some(((k * 240.0).round(), "auto"));
            }
            at("line-height")
                .map(|l| (l * 20.0, "exact"))
                .or_else(|| at("line-height-at-least").map(|l| (l * 20.0, "atLeast")))
                .or_else(|| e.at("line-height").map(|_| (240.0, "auto")))
        });
        let (h, rule) = height.unwrap_or((240.0, "auto"));
        let _ = write!(pr, " line=\"{}\" lineRule=\"{rule}\"/>", h.round());
        // 左右说的是纸上的左右；Word 里从右往左的段落，说的是开头和结尾。
        let turned = p.at("writing-mode") == Some("rl-tb");
        let jc = match p.at("text-align") {
            Some("center") => "center",
            Some("left" | "start") if turned => "right",
            Some("end" | "right") if !turned => "right",
            Some("justify") if p.at("text-align-last") == Some("justify") => "distribute",
            Some("justify") => "both",
            _ => "left",
        };
        let _ = write!(pr, "<jc val=\"{jc}\"/>");
        if turned {
            pr.push_str("<bidi/>");
        }
        if p.at("number-lines") == Some("false") {
            pr.push_str("<suppressLineNumbers/>");
        }
        let tint = self.text.tint.clone();
        if let Some(c) = p.at("background-color").and_then(ink).or(tint) {
            let _ = write!(pr, "<shd val=\"clear\" fill=\"{c}\"/>");
        }
        let edges: String = ["top", "left", "bottom", "right"]
            .iter()
            .filter_map(|n| {
                edge(
                    n,
                    p.side("border", n),
                    p.side("padding", n).and_then(length).unwrap_or(0.0),
                )
            })
            .collect();
        let cast = p
            .at("shadow")
            .and_then(draw::cast)
            .map(|(c, x, y)| format!("<cast color=\"{c}\" x=\"{x}\" y=\"{y}\"/>"));
        let edges = edges + &cast.unwrap_or_default();
        if !edges.is_empty() {
            let _ = write!(pr, "<pBdr>{edges}</pBdr>");
        }
        let from = if self.text.relative_tabs { left } else { 0.0 };
        let mut tabs = String::new();
        if let Some(s) = stop {
            let _ = write!(tabs, "<tab val=\"left\" pos=\"{}\"/>", twips(s));
        }
        for t in p.kid("tab-stops").iter().flat_map(|t| t.all("tab-stop")) {
            let kind = match t.at("type") {
                Some("center") => "center",
                Some("right") => "right",
                Some("char") => "decimal",
                _ => "left",
            };
            let leader = match (t.at("leader-style").unwrap_or("none"), t.at("leader-text")) {
                ("none", None) => "",
                (_, Some("·")) => "middleDot",
                (_, Some("-")) | ("dash", _) => "hyphen",
                (_, Some("_")) | ("solid", _) => "underscore",
                (_, Some(" ")) => "",
                _ => "dot",
            };
            let at = t.at("position").and_then(length).unwrap_or(0.0) + from;
            let _ = write!(
                tabs,
                "<tab val=\"{kind}\" pos=\"{}\" leader=\"{leader}\"/>",
                twips(at)
            );
        }
        if !tabs.is_empty() {
            let _ = write!(pr, "<tabs>{tabs}</tabs>");
        }
        if p.at("snap-to-layout-grid") == Some("false") {
            pr.push_str("<snapToGrid val=\"0\"/>");
        }
        if p.on("contextual-spacing") {
            pr.push_str("<contextualSpacing/>");
        }
        if p.at("text-autospace") == Some("none") {
            pr.push_str("<autoSpaceDE val=\"0\"/>");
        }
        if let Some(l) = e
            .num("outline-level")
            .filter(|_| e.is("h") && self.text.flow.top)
        {
            let _ = write!(pr, "<outlineLvl val=\"{}\"/>", l.clamp(1.0, 9.0) - 1.0);
        }
        pr.push_str(&self.face(&walk, false).0);
        let _ = write!(out, "<p><pPr>{pr}");
        self.text.flow.tail = Some(out.len());
        let _ = write!(out, "</pPr>{runs}</p>");
    }

    // ---- 表格 ----

    fn table(&mut self, t: &El, out: &mut String) {
        out.push_str(&std::mem::take(&mut self.text.flow.before));
        let chain = self
            .o
            .chain(self.scope, "table", t.at("style-name").unwrap_or(""));
        let p = Props::of(&chain, "table-properties");
        // 表格也能要求换页、换版面。
        let master = chain
            .iter()
            .find_map(|s| s.at("master-page-name"))
            .filter(|m| !m.is_empty())
            .map(str::to_owned);
        if self.text.flow.top
            && let Some(m) = master.filter(|m| self.o.master(m).is_some())
        {
            if !out.is_empty() {
                self.cut(out);
            }
            self.text.section = Section {
                master: m,
                start: p.at("page-number").and_then(number),
                ..Section::default()
            };
        } else if p.at("break-before") == Some("page") && !out.is_empty() && self.text.flow.top {
            out.push_str(
                "<p><pPr><pageBreakBefore/><spacing line=\"20\" lineRule=\"exact\"/></pPr></p>",
            );
        }
        let mut cols = Vec::new();
        columns(self, t, &mut cols);
        let room = self.text.room;
        // “贴着两边”的表格，存下来的宽度可能是换纸以前的。
        let sides = p.side("margin", "left").and_then(length).unwrap_or(0.0)
            + p.side("margin", "right").and_then(length).unwrap_or(0.0);
        let full = (p.at("align") == Some("margins")).then_some(room - sides);
        let width = p
            .at("rel-width")
            .and_then(percent)
            .map(|k| k * room)
            .or(full)
            .or_else(|| p.len("width"));
        let known: f64 = cols.iter().map(|c| c.0).sum();
        let shares: f64 = cols.iter().map(|c| c.1).sum();
        let total = width
            .unwrap_or(if known > 0.0 { known } else { room })
            .clamp(1.0, 5000.0);
        let count = cols.len().max(1) as f64;
        let widths: Vec<f64> = cols
            .iter()
            .map(|c| {
                if shares > 0.0 {
                    c.1 / shares * total
                } else if known > 0.0 {
                    c.0 * total / known
                } else {
                    total / count
                }
            })
            .collect();
        // 占满或者占几成的，跟着所在的那一栏走。
        let part = p
            .at("rel-width")
            .and_then(percent)
            .or(full.map(|w| w / room));
        let (w, kind) = part.map_or((twips(total), "dxa"), |k| {
            ((k * 5000.0).round() as i64, "pct")
        });
        let _ = write!(
            out,
            "<tbl><tblPr><tblW w=\"{w}\" type=\"{kind}\"/><tblLayout type=\"fixed\"/><tblLook val=\"0000\"/>"
        );
        let mirrored = p.at("writing-mode") == Some("rl-tb");
        if mirrored {
            out.push_str("<bidiVisual/>");
        }
        let mirrored = std::mem::replace(&mut self.text.mirrored, mirrored);
        match p.at("align") {
            Some("center") => out.push_str("<jc val=\"center\"/>"),
            Some("right") => out.push_str("<jc val=\"right\"/>"),
            _ => {
                let _ = write!(
                    out,
                    "<tblInd w=\"{}\" type=\"dxa\"/>",
                    twips(p.side("margin", "left").and_then(length).unwrap_or(0.0))
                );
            }
        }
        out.push_str("<tblCellMar><left w=\"0\" type=\"dxa\"/><right w=\"0\" type=\"dxa\"/></tblCellMar></tblPr><tblGrid>");
        for w in &widths {
            let _ = write!(out, "<gridCol w=\"{}\"/>", twips(*w));
        }
        out.push_str("</tblGrid>");
        let back = p.at("background-color").and_then(ink);
        let mut rows = Vec::new();
        gather(t, false, &mut rows);
        // 往下跨的格子：还剩几行，占几列。
        let mut open: Vec<(usize, usize)> = vec![(0, 1); widths.len()];
        for (row, head) in rows {
            let times = row
                .num("number-rows-repeated")
                .unwrap_or(1.0)
                .clamp(1.0, 2000.0) as usize;
            for _ in 0..times {
                self.row(&row, head, &widths, back.as_deref(), &mut open, out);
            }
        }
        out.push_str("</tbl>");
        self.text.mirrored = mirrored;
        self.text.flow.tail = None;
    }

    fn row(
        &mut self,
        row: &El,
        head: bool,
        widths: &[f64],
        back: Option<&str>,
        open: &mut [(usize, usize)],
        out: &mut String,
    ) {
        let p = Props::of(
            &self
                .o
                .chain(self.scope, "table-row", row.at("style-name").unwrap_or("")),
            "table-row-properties",
        );
        out.push_str("<tr><trPr>");
        if let Some(h) = p.len("row-height") {
            let _ = write!(out, "<trHeight val=\"{}\" hRule=\"exact\"/>", twips(h));
        } else if let Some(h) = p.len("min-row-height") {
            let _ = write!(out, "<trHeight val=\"{}\"/>", twips(h));
        }
        if head {
            out.push_str("<tblHeader/>");
        }
        if p.at("keep-together").is_some_and(|k| k != "auto") {
            out.push_str("<cantSplit/>");
        }
        out.push_str("</trPr>");
        let back = p
            .at("background-color")
            .and_then(ink)
            .or_else(|| back.map(str::to_owned));
        let default = row.at("default-cell-style-name").unwrap_or("");
        let mut c = 0;
        for cell in row
            .kids
            .iter()
            .filter(|k| k.is("table-cell") || k.is("covered-table-cell"))
        {
            for _ in 0..cell
                .num("number-columns-repeated")
                .unwrap_or(1.0)
                .clamp(1.0, 1000.0) as usize
            {
                if c >= widths.len() {
                    break;
                }
                if open[c].0 > 0 {
                    let span = open[c].1;
                    open[c].0 -= 1;
                    let _ = write!(
                        out,
                        "<tc><tcPr><gridSpan val=\"{span}\"/><vMerge/></tcPr><p/></tc>"
                    );
                    c += 1;
                    continue;
                }
                if cell.is("covered-table-cell") {
                    c += 1;
                    continue;
                }
                let span = (cell.num("number-columns-spanned").unwrap_or(1.0).max(1.0) as usize)
                    .min(widths.len() - c);
                let down = cell.num("number-rows-spanned").unwrap_or(1.0).max(1.0) as usize;
                self.cell(
                    cell,
                    default,
                    widths[c..c + span].iter().sum(),
                    span,
                    down,
                    back.as_deref(),
                    out,
                );
                if down > 1 {
                    open[c] = (down - 1, span);
                }
                c += 1;
            }
        }
        out.push_str("</tr>");
    }

    #[allow(clippy::too_many_arguments, reason = "只在一处用")]
    fn cell(
        &mut self,
        e: &El,
        default: &str,
        width: f64,
        span: usize,
        down: usize,
        back: Option<&str>,
        out: &mut String,
    ) {
        let p = Props::of(
            &self.o.chain(
                self.scope,
                "table-cell",
                e.at("style-name").unwrap_or(default),
            ),
            "table-cell-properties",
        );
        let _ = write!(out, "<tc><tcPr><tcW w=\"{}\" type=\"dxa\"/>", twips(width));
        if span > 1 {
            let _ = write!(out, "<gridSpan val=\"{span}\"/>");
        }
        if down > 1 {
            out.push_str("<vMerge val=\"restart\"/>");
        }
        out.push_str("<tcBorders>");
        let real = |n: &'static str| match n {
            "left" if self.text.mirrored => "right",
            "right" if self.text.mirrored => "left",
            n => n,
        };
        for n in ["top", "left", "bottom", "right"] {
            out.push_str(
                &edge(n, p.side("border", real(n)), 0.0)
                    .unwrap_or_else(|| format!("<{n} val=\"nil\"/>")),
            );
        }
        for (n, a) in [("tl2br", "diagonal-tl-br"), ("tr2bl", "diagonal-bl-tr")] {
            out.push_str(&edge(n, p.at(a), 0.0).unwrap_or_default());
        }
        out.push_str("</tcBorders><tcMar>");
        let pad = |n: &str| p.side("padding", n).and_then(length).unwrap_or(0.0);
        for n in ["top", "left", "bottom", "right"] {
            let _ = write!(out, "<{n} w=\"{}\" type=\"dxa\"/>", twips(pad(real(n))));
        }
        out.push_str("</tcMar>");
        if let Some(c) = p
            .at("background-color")
            .and_then(ink)
            .or_else(|| back.map(str::to_owned))
        {
            let _ = write!(out, "<shd val=\"clear\" fill=\"{c}\"/>");
        }
        let image = p.kid("background-image").filter(|i| {
            i.at("href").is_some_and(|h| !h.is_empty()) || i.kid("binary-data").is_some()
        });
        if let Some(i) = image.cloned()
            && let Some(id) = self.picture(&i)
        {
            let at: Vec<&str> = i
                .at("position")
                .unwrap_or("center")
                .split_whitespace()
                .filter(|w| ["left", "right", "top", "bottom", "center"].contains(w))
                .collect();
            let _ = write!(
                out,
                "<cellImage r:embed=\"{id}\" how=\"{}\" at=\"{}\"/>",
                match i.at("repeat") {
                    Some("stretch") => "stretch",
                    Some("no-repeat") => "no-repeat",
                    _ => "repeat",
                },
                at.join(" ")
            );
        }
        match p.at("vertical-align") {
            Some("middle") => out.push_str("<vAlign val=\"center\"/>"),
            Some("bottom") => out.push_str("<vAlign val=\"bottom\"/>"),
            _ => {}
        }
        if p.at("writing-mode").is_some_and(|m| m.starts_with("tb")) {
            out.push_str("<textDirection val=\"tbRl\"/>");
        }
        out.push_str("</tcPr>");
        let mut inner = String::new();
        let flow = std::mem::take(&mut self.text.flow);
        let room = std::mem::replace(
            &mut self.text.room,
            (width - pad("left") - pad("right")).max(1.0),
        );
        // 节的底色、缩进只管节里直接的段落。
        let (tint, inset) = (self.text.tint.take(), std::mem::take(&mut self.text.inset));
        self.blocks(&e.kids, None, &mut inner);
        (self.text.tint, self.text.inset) = (tint, inset);
        self.text.room = room;
        self.text.flow = flow;
        if inner.is_empty() || inner.ends_with("</tbl>") {
            inner.push_str("<p><pPr><spacing before=\"0\" after=\"0\" line=\"20\" lineRule=\"exact\"/></pPr></p>");
        }
        let _ = write!(out, "{inner}</tc>");
    }

    // ---- 浮着的东西 ----

    /// 形状和文本框里的段落。
    pub fn boxed(&mut self, kids: &[El], chain: &[El], spot: Spot, shape: bool) -> String {
        let flow = std::mem::take(&mut self.text.flow);
        let base = self.text.base.clone();
        if shape {
            // 画出来的形状，字的默认样子跟着形状走；文本框里就是普通的段落。
            let d = self.o.defaults("graphic");
            let all = |kind: &str| {
                let mut p = Props::of(chain, kind);
                p.0.extend(d.as_ref().and_then(|d| d.kid(kind).cloned()));
                p
            };
            let key = chain
                .first()
                .and_then(|s| s.at("name"))
                .unwrap_or("\u{1}shape")
                .to_owned();
            self.text.base = Base {
                key,
                text: all("text-properties"),
                para: all("paragraph-properties"),
            };
        }
        let room = std::mem::replace(&mut self.text.room, spot.w.max(10.0));
        let mut out = String::new();
        self.blocks(kids, None, &mut out);
        self.text.room = room;
        self.text.base = base;
        self.text.flow = flow;
        out
    }

    /// 段落里的图形：跟着字走的，或者浮在旁边的。
    fn float(&mut self, e: &El, out: &mut String) {
        let mut e = e.clone();
        let chain = self
            .o
            .shape_chain(self.scope, e.at("style-name").unwrap_or(""));
        let mut p = Props::of(&chain, "graphic-properties");
        let anchor = e
            .at("anchor-type")
            .or_else(|| p.at("anchor-type"))
            .unwrap_or("paragraph")
            .to_owned();
        p.0.extend(
            self.o
                .defaults("graphic")
                .and_then(|d| d.kid("graphic-properties").cloned()),
        );
        if let Some(k) = e.at("rel-width").and_then(percent) {
            // 宽度是所在栏的百分之几。
            let mut n = (*e).clone();
            n.attrs.retain(|a| &*a.0 != "width");
            n.attrs
                .push(("width".into(), format!("{}pt", k * self.text.room).into()));
            e = n.into();
        }
        let grows = e.is("frame")
            && e.kid("text-box").is_some()
            && e.at("height").and_then(length).is_none();
        let sheet = (anchor == "page")
            .then(|| e.num("anchor-page-number"))
            .flatten()
            .filter(|n| *n > 1.0);
        if grows && anchor != "as-char" && self.text.base.key.is_empty() && sheet.is_none() {
            let t = self.growing(&e, &p, &chain);
            self.text.flow.before.push_str(&t);
            return;
        }
        let Some(mut spot) = self.spot(&e) else {
            return;
        };
        if grows {
            let b = e.kid("text-box").cloned().unwrap_or_default();
            spot.h = spot.h.max(self.guess(&b.kids, spot.w));
            let mut n = (*e).clone();
            n.attrs
                .push(("height".into(), format!("{}pt", spot.h).into()));
            e = n.into();
        }
        let Some(Drawn { spot, xml }) = self.shape(&e, (spot.x, spot.y)) else {
            return;
        };
        // 图表单独放，不套一层框。
        let xml = match (
            xml.strip_prefix("<graphicFrame>"),
            xml.find("<graphicData>"),
            xml.find("</graphicData>"),
        ) {
            (Some(_), Some(a), Some(b)) => xml[a + 13..b].to_owned(),
            _ => xml,
        };
        let size = format!("<extent cx=\"{}\" cy=\"{}\"/>", emu(spot.w), emu(spot.h));
        let graphic = format!("<graphic><graphicData>{xml}</graphicData></graphic>");
        if anchor == "as-char" {
            // 图的上边离基线多远；默认坐在基线上。
            let drop = match (p.at("vertical-pos"), p.at("vertical-rel")) {
                (Some("from-top"), Some("baseline") | None) => {
                    e.at("y").and_then(length).map_or(0.0, |y| y + spot.h)
                }
                (Some("middle"), Some("baseline")) => spot.h / 2.0,
                (Some("middle"), _) => spot.h / 2.0 - 4.0,
                (Some("bottom"), Some("baseline")) => spot.h,
                _ => 0.0,
            };
            let look = if drop.abs() > 0.3 {
                format!("<rPr><position val=\"{}\"/></rPr>", (-drop * 2.0).round())
            } else {
                String::new()
            };
            let _ = write!(
                out,
                "<r>{look}<drawing><inline>{size}{graphic}</inline></drawing></r>"
            );
            return;
        }
        let (h, v) = position(&p, &anchor, spot);
        let gap = |n: &str| emu(p.side("margin", n).and_then(length).unwrap_or(0.0));
        let _ = write!(
            out,
            "<r><drawing><anchor distT=\"{}\" distB=\"{}\" distL=\"{}\" distR=\"{}\" relativeHeight=\"{}\" behindDoc=\"{}\"{}>",
            gap("top"),
            gap("bottom"),
            gap("left"),
            gap("right"),
            e.num("z-index").unwrap_or(0.0),
            u8::from(
                p.at("run-through") == Some("background") && p.at("wrap") == Some("run-through")
            ),
            sheet.map_or_else(String::new, |n| format!(" onPage=\"{}\"", n - 1.0))
        );
        let _ = write!(
            out,
            "<positionH relativeFrom=\"{}\">{}</positionH><positionV relativeFrom=\"{}\">{}</positionV>{size}",
            h.0, h.1, v.0, v.1
        );
        // 画的形状默认浮在字上面，框默认把字推开。
        let wrap = p
            .at("wrap")
            .unwrap_or(if e.is("frame") { "none" } else { "run-through" });
        out.push_str(match wrap {
            "run-through" => "<wrapNone/>",
            "none" => "<wrapTopAndBottom/>",
            "left" => "<wrapSquare wrapText=\"left\"/>",
            "right" => "<wrapSquare wrapText=\"right\"/>",
            "parallel" => "<wrapSquare wrapText=\"bothSides\"/>",
            _ => "<wrapSquare wrapText=\"largest\"/>",
        });
        let _ = write!(out, "{graphic}</anchor></drawing></r>");
    }

    /// 高度跟着内容走的文本框（带说明的图片就是这样）：用一格的浮动表格，自己会长高。
    fn growing(&mut self, e: &El, p: &Props, chain: &[El]) -> String {
        let b = e.kid("text-box").cloned().unwrap_or_default();
        let Some(mut spot) = self.spot(e) else {
            return String::new();
        };
        if spot.w <= 1.0 {
            spot.w = self.text.room;
        }
        let anchor = e
            .at("anchor-type")
            .or_else(|| p.at("anchor-type"))
            .unwrap_or("paragraph")
            .to_owned();
        let pad = |n: &str| p.side("padding", n).and_then(length).unwrap_or(0.0);
        let inner = self.boxed(
            &b.kids,
            chain,
            Spot {
                w: spot.w - pad("left") - pad("right"),
                ..spot
            },
            false,
        );
        let (h, v) = position(p, &anchor, spot);
        let at = |way: &(String, String), axis: &str| match way.1.strip_prefix("<align>") {
            Some(a) => format!(" tblp{axis}Spec=\"{}\"", a.trim_end_matches("</align>")),
            None => {
                let v = way
                    .1
                    .trim_start_matches("<posOffset>")
                    .trim_end_matches("</posOffset>");
                format!(
                    " tblp{axis}=\"{}\"",
                    (number(v).unwrap_or(0.0) / 635.0).round()
                )
            }
        };
        let from = |w: &str| match w {
            "page" | "leftMargin" | "rightMargin" => "page",
            "margin" => "margin",
            _ => "text",
        };
        let gap = |n: &str| twips(p.side("margin", n).and_then(length).unwrap_or(0.0));
        let wrap = match p.at("wrap").unwrap_or("none") {
            "run-through" => ("none", "both"),
            "none" => ("topAndBottom", "both"),
            w @ ("left" | "right") => ("square", w),
            "parallel" => ("square", "both"),
            _ => ("square", "largest"),
        };
        let mut o = format!(
            "<tbl><tblPr><tblW w=\"{0}\" type=\"dxa\"/><tblLayout type=\"fixed\"/><tblLook val=\"0000\"/>\
             <tblpPr z=\"{12}\" wrap=\"{10}\" side=\"{11}\" horzAnchor=\"{1}\" vertAnchor=\"{2}\"{3}{4} leftFromText=\"{5}\" rightFromText=\"{6}\" topFromText=\"{7}\" bottomFromText=\"{8}\"/>\
             <tblCellMar><left w=\"0\" type=\"dxa\"/><right w=\"0\" type=\"dxa\"/></tblCellMar></tblPr><tblGrid><gridCol w=\"{0}\"/></tblGrid>\
             <tr><trPr><trHeight val=\"{9}\"/></trPr><tc><tcPr><tcW w=\"{0}\" type=\"dxa\"/><tcBorders>",
            twips(spot.w),
            from(&h.0),
            from(&v.0),
            at(&h, "X"),
            at(&v, "Y"),
            gap("left"),
            gap("right"),
            gap("top"),
            gap("bottom"),
            twips(spot.h),
            wrap.0,
            wrap.1,
            e.num("z-index").unwrap_or(0.0)
        );
        for n in ["top", "left", "bottom", "right"] {
            o.push_str(
                &edge(n, p.side("border", n), 0.0).unwrap_or_else(|| format!("<{n} val=\"nil\"/>")),
            );
        }
        o.push_str("</tcBorders><tcMar>");
        for n in ["top", "left", "bottom", "right"] {
            let _ = write!(o, "<{n} w=\"{}\" type=\"dxa\"/>", twips(pad(n)));
        }
        o.push_str("</tcMar>");
        let back = p.at("background-color").and_then(ink).or_else(|| {
            p.at("fill-color")
                .filter(|_| p.at("fill") == Some("solid"))
                .and_then(ink)
        });
        if let Some(c) = back {
            let _ = write!(o, "<shd val=\"clear\" fill=\"{c}\"/>");
        }
        let _ = write!(
            o,
            "</tcPr>{}</tc></tr></tbl>",
            if inner.is_empty() { "<p/>" } else { &inner }
        );
        o
    }

    /// 没写高度时，估一下字有多高。
    fn guess(&self, kids: &[El], width: f64) -> f64 {
        let mut sum = 0.0;
        for k in kids {
            let size = Props::of(
                &self
                    .o
                    .chain(self.scope, "paragraph", k.at("style-name").unwrap_or("")),
                "text-properties",
            )
            .len("font-size")
            .unwrap_or(12.0);
            let wide: f64 = k
                .words()
                .chars()
                .map(|c| if c.is_ascii() { 0.5 } else { 1.0 })
                .sum::<f64>()
                * size;
            let art = k
                .find("frame")
                .and_then(|f| f.at("height"))
                .and_then(length)
                .unwrap_or(0.0);
            sum += (wide / width.max(10.0)).ceil().max(1.0) * size * 1.3 + art;
        }
        sum
    }

    /// 注释编号的样子：正文里的，和注释开头的。
    fn sign(&mut self, w: &Walk, end: bool, anchor: bool) -> String {
        let kind = if end { "endnote" } else { "footnote" };
        let set = self
            .o
            .common
            .get("notes")
            .and_then(|n| n.get(kind))
            .and_then(|c| {
                c.at(if anchor {
                    "citation-body-style-name"
                } else {
                    "citation-style-name"
                })
            });
        let usual = format!(
            "{}_20_{}",
            if end { "Endnote" } else { "Footnote" },
            if anchor { "anchor" } else { "Symbol" }
        );
        let name = set.map_or(usual, str::to_owned);
        let mut p = Props::of(&self.o.chain(MASTER, "text", &name), "text-properties");
        if p.0.is_empty() && anchor {
            return self
                .face(w, false)
                .0
                .replace("<sz ", "<vertAlign val=\"superscript\"/><sz ");
        }
        p.0.extend(w.props.0.iter().cloned());
        let w = Walk {
            props: p,
            key: format!("{}|\u{1}{name}", w.key),
            ..Walk::default()
        };
        self.face(&w, false).0
    }

    fn note(&mut self, e: &El, w: &Walk) -> String {
        let which = usize::from(e.at("note-class") == Some("endnote"));
        let tag = ["footnote", "endnote"][which];
        let id = self.next() + 10;
        let path = format!("word/{tag}s.xml");
        let part = std::mem::replace(&mut self.part, path);
        let flow = std::mem::take(&mut self.text.flow);
        let base = std::mem::take(&mut self.text.base);
        let own = e.kid("note-citation").and_then(|c| c.at("label"));
        let own = own.filter(|l| !l.is_empty()).map(str::to_owned);
        self.text.flow.label = Some(Mark {
            end: which == 1,
            own: own.clone(),
        });
        let (tint, inset) = (self.text.tint.take(), std::mem::take(&mut self.text.inset));
        let mut body = String::new();
        if let Some(b) = e.kid("note-body") {
            self.blocks(&b.kids, None, &mut body);
        }
        (self.text.tint, self.text.inset) = (tint, inset);
        self.text.base = base;
        self.text.flow = flow;
        self.part = part;
        let _ = write!(self.text.notes[which], "<{tag} id=\"{id}\">{body}</{tag}>");
        let look = self.sign(w, which == 1, true);
        match own {
            Some(l) => format!(
                "<r>{look}<{tag}Reference id=\"{id}\" customMarkFollows=\"1\"/><t>{}</t></r>",
                escape(&l)
            ),
            None => format!("<r>{look}<{tag}Reference id=\"{id}\"/></r>"),
        }
    }
}

/// 连在一起的文本框：哪个框是第几串的第几个。
fn chains(body: &El) -> HashMap<String, (usize, usize)> {
    let mut frames = Vec::new();
    body.find_all("frame", &mut frames);
    let next: HashMap<&str, &str> = frames
        .iter()
        .filter_map(|f| Some((f.at("name")?, f.kid("text-box")?.at("chain-next-name")?)))
        .filter(|(_, n)| !n.is_empty())
        .collect();
    let mut out = HashMap::new();
    let mut heads: Vec<&str> = next.keys().copied().collect();
    heads.retain(|n| !next.values().any(|v| v == n));
    heads.sort_unstable();
    for (i, head) in heads.into_iter().enumerate() {
        let mut at = Some(head);
        for k in 0..200 {
            let Some(n) = at.filter(|n| !out.contains_key(*n)) else {
                break;
            };
            out.insert(n.to_owned(), (i, k));
            at = next.get(n).copied();
        }
    }
    out
}

/// 从一串 `<r>` 里取下开头的几个字：几个，或者第一个词（`word`）。返回取下的和剩下的。
fn first_letters(runs: &str, many: &str) -> Option<(String, String)> {
    let from = runs.find("<t xml:space=\"preserve\">")?;
    // 前面有图、有域的不动。
    let run = runs[..from].rfind("<r>")?;
    if runs[..run].contains("<drawing>") || runs[..run].contains("fldChar") {
        return None;
    }
    let text = from + "<t xml:space=\"preserve\">".len();
    let end = text + runs[text..].find("</t>")?;
    let words = &runs[text..end];
    if words.starts_with('&') || words.trim().is_empty() {
        return None;
    }
    let n = match many {
        "word" => words
            .find(|c: char| c.is_whitespace() || c == '&')
            .unwrap_or(words.len()),
        n => {
            let n = number(n).unwrap_or(1.0).clamp(1.0, 20.0) as usize;
            let n = words.char_indices().nth(n).map_or(words.len(), |c| c.0);
            words[..n].find('&').unwrap_or(n)
        }
    };
    let look = &runs[run..text];
    let cap = format!("{look}{}</t></r>", &words[..n]);
    let rest = format!("{}{look}{}", &runs[..run], &runs[text + n..]);
    Some((cap, rest))
}

/// 换一个字号。
fn resized(run: &str, size: f64) -> String {
    let sz = format!("<sz val=\"{}\"/>", (size * 2.0).round());
    match run.find("<sz val=") {
        Some(a) => {
            let z = a + run[a..].find("/>").map_or(0, |i| i + 2);
            format!("{}{sz}{}", &run[..a], &run[z..])
        }
        None => run.to_owned(),
    }
}

/// 横竖两个方向放在哪：相对什么，和位置。
fn position(p: &Props, anchor: &str, spot: Spot) -> ((String, String), (String, String)) {
    let to = |rel: Option<&str>, page: &str, own: &str| -> String {
        match rel {
            Some("page") => "page",
            Some("page-content") => "margin",
            Some("page-start-margin") => "leftMargin",
            Some("page-end-margin") => "rightMargin",
            Some("char") if own == "column" => "character",
            Some("line") => "line",
            // 跟着页面走的框没有段落可依。
            _ if anchor == "page" => page,
            _ => own,
        }
        .to_owned()
    };
    let put = |v: f64| format!("<posOffset>{}</posOffset>", emu(v));
    let align = |a: &str| format!("<align>{a}</align>");
    let h = match p.at("horizontal-pos") {
        Some(a @ ("left" | "center" | "right" | "inside" | "outside")) => align(a),
        _ => put(spot.x),
    };
    let v = match p.at("vertical-pos") {
        Some("top") => align("top"),
        Some("middle") => align("center"),
        Some("bottom") => align("bottom"),
        _ => put(spot.y),
    };
    (
        (to(p.at("horizontal-rel"), "page", "column"), h),
        (to(p.at("vertical-rel"), "page", "paragraph"), v),
    )
}

/// 页边距；没写的按 LibreOffice 的老规矩，两厘米。
fn margin(p: &Props, side: &str) -> f64 {
    p.side("margin", side).and_then(length).unwrap_or(56.7)
}

/// 一条边框。写明没有的是 `nil`，没提的是 `None`。
fn edge(name: &str, s: Option<&str>, space: f64) -> Option<String> {
    let Some((w, kind, color)) = border(s?) else {
        return Some(format!("<{name} val=\"nil\"/>"));
    };
    let (kind, w) = match kind {
        "double" => ("double", w / 3.0),
        "dotted" => ("dotted", w),
        "dashed" | "fine-dashed" => ("dashed", w),
        "dash-dot" => ("dotDash", w),
        "dash-dot-dot" => ("dotDotDash", w),
        "groove" | "inset" => ("inset", w),
        "ridge" | "outset" => ("outset", w),
        k if k.starts_with("double") || k.ends_with("gap") => ("double", w / 3.0),
        _ => ("single", w),
    };
    Some(format!(
        "<{name} val=\"{kind}\" sz=\"{}\" space=\"{}\" color=\"{color}\"/>",
        (w * 8.0).round().max(1.0),
        space.round()
    ))
}

/// 每列多宽：长度，和 `3*` 这样的份数。
fn columns(m: &Maker<'_>, t: &El, out: &mut Vec<(f64, f64)>) {
    for k in &t.kids {
        match &*k.name {
            "table-column" => {
                let p = Props::of(
                    &m.o.chain(m.scope, "table-column", k.at("style-name").unwrap_or("")),
                    "table-column-properties",
                );
                let share = p
                    .at("rel-column-width")
                    .and_then(|w| number(w.trim_end_matches('*')))
                    .unwrap_or(0.0);
                let n = k
                    .num("number-columns-repeated")
                    .unwrap_or(1.0)
                    .clamp(1.0, 1000.0) as usize;
                let w = p.len("column-width").unwrap_or(0.0);
                out.extend(std::iter::repeat_n(
                    (w, if w > 0.0 { 0.0 } else { share }),
                    n,
                ));
            }
            "table-columns" | "table-header-columns" | "table-column-group" => columns(m, k, out),
            _ => {}
        }
    }
    // 有的写了宽度，有的只写了份数：都按宽度来。
    if out.iter().any(|c| c.0 > 0.0) {
        out.iter_mut().for_each(|c| c.1 = 0.0);
    }
}

fn gather(t: &El, head: bool, out: &mut Vec<(El, bool)>) {
    for k in &t.kids {
        match &*k.name {
            "table-row" => out.push((k.clone(), head)),
            "table-header-rows" => gather(k, true, out),
            "table-rows" | "table-row-group" => gather(k, head, out),
            _ => {}
        }
    }
}

/// 写成 Word 的一段段文字。
struct Runs<'m, 'a> {
    m: &'m mut Maker<'a>,
    out: String,
}

impl Runs<'_, '_> {
    /// `from` 以后写的都套上超链接。
    fn tie(&mut self, w: &Walk, from: usize) {
        if let Some(to) = w.link.as_deref().filter(|_| self.out.len() > from) {
            self.out
                .insert_str(from, &format!("<hyperlink href=\"{}\">", escape(to)));
            self.out.push_str("</hyperlink>");
        }
    }
}

impl Runs<'_, '_> {
    /// 批注：内容另放一处，这里只留个记号。
    fn remark(&mut self, e: &El) {
        let n = self.m.next();
        let named = e.at("name").map(str::to_owned);
        let id = named.clone().unwrap_or_else(|| format!("#{n}"));
        let (who, when, text) = super::said(e);
        let mut more = String::new();
        if e.at("resolved") == Some("true") {
            more.push_str(" done=\"1\"");
        }
        if let Some(p) = e.at("parent-name") {
            let _ = write!(more, " parent=\"{}\"", escape(p));
        }
        // `__Annotation__30_3810900012`：头一个数是编号。
        let order = named
            .as_deref()
            .and_then(|n| n.strip_prefix("__Annotation__"))
            .and_then(|n| n.split('_').next()?.parse().ok())
            .unwrap_or(u64::from(n));
        let xml = review::comment(&id, &who, &when, &more, &text);
        self.m.text.remarks.push((order, xml));
        let id = escape(&id);
        if named.is_some_and(|n| self.m.text.ends.contains(&n)) {
            let _ = write!(self.out, "<commentRangeStart id=\"{id}\"/>");
        } else {
            let _ = write!(self.out, "<r><commentReference id=\"{id}\"/></r>");
        }
    }

    fn change(&mut self, w: &Walk, e: &El) {
        let Some(id) = e.at("change-id") else { return };
        let Some(r) = self.m.text.regions.get(id).cloned() else {
            return;
        };
        let (who, when, text) = super::said(&r);
        let by = format!("author=\"{}\" date=\"{}\"", escape(&who), escape(&when));
        let id = escape(id);
        if e.is("change-start") {
            let kind = if r.is("insertion") { "ins" } else { "look" };
            let _ = write!(self.out, "<changeStart id=\"{id}\" kind=\"{kind}\" {by}/>");
        } else if r.is("deletion") {
            let look = self.m.face(w, false).0;
            let lines: Vec<String> = text
                .split('\n')
                .map(|l| format!("<t xml:space=\"preserve\">{}</t>", escape(l)))
                .collect();
            let _ = write!(
                self.out,
                "<del {by}><r>{look}{}</r></del>",
                lines.join("<br/>")
            );
        }
    }
}

impl Sink for Runs<'_, '_> {
    fn review(&mut self, w: &Walk, e: &El) {
        match &*e.name {
            "annotation" => self.remark(e),
            "annotation-end" => {
                let id = escape(e.at("name").unwrap_or(""));
                let _ = write!(self.out, "<commentRangeEnd id=\"{id}\"/>");
            }
            "change-end" => {
                let id = escape(e.at("change-id").unwrap_or(""));
                let _ = write!(self.out, "<changeEnd id=\"{id}\"/>");
            }
            _ => self.change(w, e),
        }
    }

    fn text(&mut self, w: &Walk, s: &str) {
        let from = self.out.len();
        let (look, f) = self.m.face(w, false);
        let (east, g) = self.m.face(w, true);
        // 每个词的头一个字母大写。
        let raised;
        let s = if w.props.at("text-transform") == Some("capitalize") {
            let mut inside = self.out[..from]
                .strip_suffix("</t></r>")
                .and_then(|o| o.chars().next_back())
                .is_some_and(char::is_alphanumeric);
            let mut t = String::with_capacity(s.len());
            for c in s.chars() {
                if inside {
                    t.push(c);
                } else {
                    t.extend(c.to_uppercase());
                }
                inside = c.is_alphanumeric() || c == '\'' || c == '’';
            }
            raised = t;
            &raised
        } else {
            s
        };
        let t = |s: &str| format!("<t xml:space=\"preserve\">{}</t>", escape(s));
        if (f.size - g.size).abs() < 0.01 && f.bold == g.bold && f.italic == g.italic {
            let _ = write!(self.out, "<r>{look}{}</r>", t(s));
            self.tie(w, from);
            return;
        }
        // 中文和西文的大小、粗细不一样，分开写。
        for (is_east, s) in super::super::draw::split_scripts(s, false) {
            let _ = write!(
                self.out,
                "<r>{}{}</r>",
                if is_east { &east } else { &look },
                t(&s)
            );
        }
        self.tie(w, from);
    }

    fn thing(&mut self, w: &Walk, e: &El) {
        let field = |look: String, code: &str| {
            format!("<fldSimple instr=\" {code} \"><r>{look}<t>1</t></r></fldSimple>")
        };
        let from = self.out.len();
        match &*e.name {
            "tab" | "line-break" => {
                let look = self.m.face(w, false).0;
                let _ = write!(
                    self.out,
                    "<r>{look}<{}/></r>",
                    if e.is("tab") { "tab" } else { "br" }
                );
            }
            "page-number" => {
                let look = self.m.face(w, false).0;
                self.out.push_str(&field(look, "PAGE"));
            }
            "page-count" => {
                let look = self.m.face(w, false).0;
                self.out.push_str(&field(look, "NUMPAGES"));
            }
            "note" => {
                let n = self.m.note(e, w);
                self.out.push_str(&n);
            }
            "ruby" => {
                let mut part = |n: &str| {
                    let Some(k) = e.kid(n) else {
                        return String::new();
                    };
                    let mut inner = Runs {
                        m: self.m,
                        out: String::new(),
                    };
                    let mut w = w.clone();
                    let o = inner.m.o;
                    let scope = inner.m.scope;
                    if n == "ruby-text" {
                        // 注音默认是正文的一半大。
                        let name = k.at("style-name").unwrap_or("");
                        let mut v = Props::of(&o.chain(scope, "text", name), "text-properties").0;
                        if !v.iter().any(|p| p.at("font-size").is_some()) {
                            v.push(
                                super::super::xml::Node {
                                    attrs: vec![
                                        ("font-size".into(), "50%".into()),
                                        ("font-size-asian".into(), "50%".into()),
                                    ],
                                    ..Default::default()
                                }
                                .into(),
                            );
                        }
                        v.append(&mut w.props.0);
                        w.props.0 = v;
                        w.key = format!("{}|\u{1}ruby{name}", w.key);
                    }
                    o.inline(scope, k, &mut w, &mut inner);
                    inner.out
                };
                let (b, t) = (part("ruby-base"), part("ruby-text"));
                let _ = write!(
                    self.out,
                    "<r><ruby><rt>{t}</rt><rubyBase>{b}</rubyBase></ruby></r>"
                );
            }
            "control" => {}
            "bookmark" | "bookmark-start" => {
                let name = escape(e.at("name").unwrap_or(""));
                let _ = write!(self.out, "<bookmarkStart name=\"{name}\"/>");
                return;
            }
            // 公式跟着字排，不当图。
            "frame" if e.at("anchor-type") == Some("as-char") && self.math(e) => {}
            "header" | "footer" | "date-time" => self.text(w, &e.words()),
            _ => {
                let mut o = String::new();
                self.m.float(e, &mut o);
                self.out.push_str(&o);
            }
        }
        if !matches!(&*e.name, "header" | "footer" | "date-time") {
            self.tie(w, from);
        }
    }
}

impl Runs<'_, '_> {
    fn math(&mut self, e: &El) -> bool {
        let Some((o, _)) = e.kid("object").and_then(|k| self.m.object(k)) else {
            return false;
        };
        if o.is("math") {
            self.out.push_str(&super::super::math::raw(&o));
        }
        o.is("math")
    }
}
