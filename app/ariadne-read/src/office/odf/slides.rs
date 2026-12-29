//! 演示文稿：每页连同母版上的东西，一起摆成一张幻灯片。

use std::collections::HashMap;
use std::fmt::Write;

use super::super::old::NS;
use super::super::xml::{El, Package, escape, number};
use super::draw::Spot;
use super::text::count_name;
use super::{
    BODY, Face, Kind, MASTER, Maker, Props, Sink, Walk, border, emu, ink, length, percent,
};

const SHOW: &str = "ppt/presentation.xml";

#[derive(Default)]
pub struct State {
    /// 这一页的页眉、页脚、日期。
    fields: HashMap<&'static str, String>,
    page: usize,
    pages: usize,
    /// 下一个编号要重新数起；列表项自己写的号码。
    anew: bool,
    start: Option<f64>,
    faces: HashMap<(usize, String, bool, bool), (String, Face)>,
    /// 页面的底是不是深色；正在写的字底下是不是。没定颜色的字在深色上用白的。
    dark: bool,
    under: bool,
}

/// 一段一行的字。
fn spoken(e: &El, out: &mut Vec<String>) {
    fn line(e: &El, out: &mut String) {
        out.push_str(&e.text);
        for k in &e.kids {
            match &*k.name {
                "s" => {
                    let n = k.num("c").unwrap_or(1.0).clamp(1.0, 2000.0) as usize;
                    out.extend(std::iter::repeat_n(' ', n));
                }
                "tab" => out.push('\t'),
                "line-break" => out.push('\n'),
                "annotation" => {}
                _ => line(k, out),
            }
        }
    }
    for k in &e.kids {
        if k.is("p") || k.is("h") {
            let mut s = String::new();
            line(k, &mut s);
            out.push(s);
        } else {
            spoken(k, out);
        }
    }
}

impl Maker<'_> {
    pub fn show(mut self) -> Option<Package> {
        self.parts.link("", "officeDocument", SHOW);
        let body = self.o.body.clone();
        let pages: Vec<&El> = body.all("page").collect();
        self.slides.pages = pages.len();
        let mut ids = String::new();
        for (i, p) in pages.iter().enumerate() {
            let master = self
                .o
                .master(p.at("master-page-name").unwrap_or(""))
                .cloned()
                .unwrap_or_default();
            let l = master
                .at("page-layout-name")
                .and_then(|n| self.o.style(MASTER, "page", n))
                .and_then(|l| l.kid("page-layout-properties"));
            let get = |n: &str| l.and_then(|l| l.at(n)).and_then(length);
            // 绘图的每一页可以不一样大。
            let size = [("page-width", 720.0), ("page-height", 540.0)]
                .map(|(n, d)| get(n).filter(|v| *v > 1.0).unwrap_or(d));
            let edge = ["left", "top", "right", "bottom"]
                .map(|n| get(&format!("margin-{n}")).unwrap_or(0.0).max(0.0));
            self.slides.page = i + 1;
            let path = format!("ppt/slides/slide{}.xml", i + 1);
            self.part.clone_from(&path);
            let slide = self.slide(p, &master, &body, size, edge);
            self.parts.put(&path, slide);
            let _ = write!(
                ids,
                "<sldId r:id=\"{}\"/>",
                self.parts.link(SHOW, "slide", &path)
            );
        }
        self.parts.put(SHOW, format!("<presentation {NS} open=\"{}\" drawing=\"{}\"><sldIdLst>{ids}</sldIdLst></presentation>", u8::from(!self.o.microsoft), u8::from(self.o.drawing)));
        Some(self.parts.finish())
    }

    fn slide(
        &mut self,
        page: &El,
        master: &El,
        body: &El,
        size: [f64; 2],
        edge: [f64; 4],
    ) -> String {
        let look = |m: &Self, scope: usize, e: &El| {
            Props::of(
                &m.o.chain(scope, "drawing-page", e.at("style-name").unwrap_or("")),
                "drawing-page-properties",
            )
        };
        let own = look(self, BODY, page);
        let base = look(self, MASTER, master);
        for (n, tag, by) in [
            ("footer", "footer-decl", "use-footer-name"),
            ("header", "header-decl", "use-header-name"),
            ("date-time", "date-time-decl", "use-date-time-name"),
        ] {
            let name = page.at(by);
            let d = name.and_then(|n| body.all(tag).find(|d| d.at("name") == Some(n)));
            let v = match d {
                Some(d) if d.at("source") == Some("current-date") => {
                    let (y, m, d) =
                        super::super::format::civil(super::super::local_now() as i64 - 25569);
                    format!("{y}/{m}/{d}")
                }
                Some(d) => d.words(),
                None => String::new(),
            };
            self.slides.fields.insert(n, v);
        }
        // 背景：自己的，没有就用母版的；渐变和图片的名字在各自的地方找。
        let mut back = String::new();
        // 背景只铺页边距以内的。
        let mut within = false;
        let shows = own.at("background-visible") != Some("false");
        // LibreOffice 把母版的背景写在“母版名-background”这个样式里。
        let named = Props::of(
            &self.o.chain(
                MASTER,
                "presentation",
                &format!("{}-background", master.at("name").unwrap_or("")),
            ),
            "graphic-properties",
        );
        for (p, scope) in [(&own, BODY), (&named, MASTER), (&base, MASTER)] {
            if (back.is_empty() || back == "<noFill/>")
                && p.at("fill").is_some()
                && (scope == BODY || shows)
            {
                self.scope = scope;
                back = self.fill(p, false);
                within = p.at("background-size") == Some("border");
            }
        }
        let back = if back.is_empty() || back == "<noFill/>" {
            "<solidFill><srgbClr val=\"FFFFFF\"/></solidFill>".into()
        } else {
            back
        };
        self.slides.dark = dark(&back).unwrap_or(false);
        self.slides.under = self.slides.dark;
        let mut tree = String::new();
        let back = if within && edge.iter().any(|e| *e > 0.0) {
            let spot = Spot {
                x: edge[0],
                y: edge[1],
                w: (size[0] - edge[0] - edge[2]).max(0.0),
                h: (size[1] - edge[1] - edge[3]).max(0.0),
                ..Spot::default()
            };
            tree = format!(
                "<sp><spPr>{}<prstGeom prst=\"rect\"/>{back}</spPr></sp>",
                spot.xml((0.0, 0.0))
            );
            "<solidFill><srgbClr val=\"FFFFFF\"/></solidFill>".into()
        } else {
            back
        };
        if own.at("background-objects-visible") != Some("false") {
            self.scope = MASTER;
            for k in &master.kids {
                let kind = k.at("class").unwrap_or("");
                let shown = match kind {
                    "" => true,
                    "footer" | "header" | "date-time" | "page-number" => {
                        own.at(&format!("display-{kind}")) == Some("true")
                    }
                    _ => false,
                };
                if shown && let Some(d) = self.shape(k, (0.0, 0.0)) {
                    tree.push_str(&d.xml);
                }
            }
        }
        self.scope = BODY;
        for k in &page.kids {
            // 没填内容的占位符只剩底色；图片、表格这些的只是个提示图标，不要。
            if k.at("placeholder") == Some("true") && k.kid("text-box").is_none() {
                continue;
            }
            if let Some(d) = self.shape(k, (0.0, 0.0)) {
                tree.push_str(&d.xml);
            }
        }
        self.remarks(page);
        self.speech(page);
        let hidden = if own.at("visibility") == Some("hidden") {
            " show=\"0\""
        } else {
            ""
        };
        format!(
            "<sld {NS}{hidden} name=\"{}\" cx=\"{}\" cy=\"{}\"><cSld><bg><bgPr>{back}</bgPr></bg><spTree>{tree}</spTree></cSld></sld>",
            escape(page.at("name").unwrap_or("")),
            emu(size[0]),
            emu(size[1])
        )
    }

    /// 这一页的批注。
    fn remarks(&mut self, page: &El) {
        let mut all = String::new();
        for (i, e) in page.all("annotation").enumerate() {
            let (who, when, text) = super::said(e);
            let at = |n: &str| e.at(n).and_then(length).unwrap_or(0.0);
            // 幻灯片的批注按 1/576 英寸记位置。
            let _ = write!(
                all,
                "<cm author=\"{}\" idx=\"{i}\" dt=\"{}\"><pos x=\"{}\" y=\"{}\"/><text>{}</text></cm>",
                escape(&who),
                escape(&when),
                (at("x") * 8.0).round(),
                (at("y") * 8.0).round(),
                escape(&text)
            );
        }
        if !all.is_empty() {
            let path = format!("ppt/comments/comment{}.xml", self.slides.page);
            self.parts.put(&path, format!("<cmLst>{all}</cmLst>"));
            self.parts.link(&self.part, "comments", &path);
        }
    }

    /// 演讲者备注。
    fn speech(&mut self, page: &El) {
        let Some(notes) = page.kid("notes") else {
            return;
        };
        let mut lines = Vec::new();
        for f in notes.all("frame") {
            // 备注页上还有页眉、页码这些；没填内容的是提示。
            if f.at("placeholder") == Some("true")
                || !matches!(f.at("class"), None | Some("notes" | "outline"))
            {
                continue;
            }
            if let Some(b) = f.kid("text-box") {
                spoken(b, &mut lines);
            }
        }
        if lines.iter().all(|l| l.trim().is_empty()) {
            return;
        }
        let path = format!("ppt/notesSlides/notesSlide{}.xml", self.slides.page);
        let text: String = lines
            .iter()
            .map(|l| format!("<p><r><t>{}</t></r></p>", escape(l)))
            .collect();
        self.parts.put(
            &path,
            format!("<notes {NS}><cSld><spTree><sp><nvSpPr><nvPr><ph type=\"body\"/></nvPr></nvSpPr><txBody>{text}</txBody></sp></spTree></cSld></notes>"),
        );
        self.parts.link(&self.part, "notesSlide", &path);
    }

    /// 形状里的段落。`e` 是形状，`chain` 是它的样式。
    pub fn paragraphs(&mut self, kids: &[El], e: &El, chain: &[El]) -> String {
        let all = |m: &Self, kind: &str| {
            let mut p = Props::of(
                &m.o.chain(m.scope, "paragraph", e.at("text-style-name").unwrap_or("")),
                kind,
            );
            p.0.extend(Props::of(chain, kind).0);
            p.0.extend(m.o.defaults("graphic").and_then(|d| d.kid(kind).cloned()));
            p
        };
        let size = if self.kind == Kind::Sheet { 10.0 } else { 18.0 };
        let base = Shape {
            key: format!(
                "{}|{}",
                e.at("style-name").unwrap_or(""),
                e.at("text-style-name").unwrap_or("")
            ),
            text: all(self, "text-properties"),
            para: all(self, "paragraph-properties"),
            outline: chain
                .iter()
                .filter_map(|s| s.at("name"))
                .find_map(|n| n.strip_suffix("outline1"))
                .map(str::to_owned),
            size,
        };
        let mut out = String::new();
        self.lines(kids, &base, None, &mut out);
        if out.is_empty() { "<p/>".into() } else { out }
    }

    fn lines(
        &mut self,
        kids: &[El],
        base: &Shape,
        item: Option<(&El, usize, bool)>,
        out: &mut String,
    ) {
        for k in kids {
            match &*k.name {
                "p" | "h" => self.line(k, base, item, out),
                "list" => {
                    let level = item.map_or(1, |i| i.1 + 1);
                    let own = k
                        .at("style-name")
                        .and_then(|n| self.o.style(self.scope, "list", n))
                        .cloned();
                    let style = own
                        .or_else(|| item.map(|i| i.0.clone()))
                        .unwrap_or_default();
                    // 没写明接着前面数的，从头数起。
                    let goes_on = k.at("continue-numbering") == Some("true")
                        || k.at("continue-list").is_some();
                    self.slides.anew = level == 1 && !goes_on;
                    for i in k
                        .kids
                        .iter()
                        .filter(|k| k.is("list-item") || k.is("list-header"))
                    {
                        let mut label = i.is("list-item");
                        self.slides.start = i.num("start-value");
                        for x in &i.kids {
                            let is_text = x.is("p") || x.is("h");
                            self.lines(
                                std::slice::from_ref(x),
                                base,
                                Some((&style, level, label && is_text)),
                                out,
                            );
                            label &= !is_text;
                        }
                    }
                }
                "section" => self.lines(&k.kids, base, item, out),
                _ => {}
            }
        }
    }

    fn line(&mut self, e: &El, base: &Shape, item: Option<(&El, usize, bool)>, out: &mut String) {
        let o = self.o;
        let name = e.at("style-name").unwrap_or("");
        let chain = o.chain(self.scope, "paragraph", name);
        let mut p = Props::of(&chain, "paragraph-properties");
        let mut t = Props::of(&chain, "text-properties");
        let mut key = format!("{}|{name}", base.key);
        // 大纲的第二级起，各有各的样式。
        if let (Some(o1), Some((_, level @ 2.., _))) = (&base.outline, item) {
            let more = o.chain(self.scope, "presentation", &format!("{o1}outline{level}"));
            p.0.extend(Props::of(&more, "paragraph-properties").0);
            t.0.extend(Props::of(&more, "text-properties").0);
            let _ = write!(key, "|{level}");
        }
        p.0.extend(base.para.0.iter().cloned());
        t.0.extend(base.text.0.iter().cloned());

        let mut walk = Walk {
            props: t,
            key,
            blank: true,
            raw: false,
            link: None,
        };
        let mut runs = Runs {
            m: self,
            out: String::new(),
            size: base.size,
        };
        o.inline(runs.m.scope, e, &mut walk, &mut runs);
        let words = runs.out;
        // 空行有多高，看里面那个空的片段。
        if let Some(s) = e
            .kids
            .iter()
            .rfind(|k| k.is("span"))
            .filter(|_| words.is_empty())
        {
            let own = Props::of(
                &o.chain(self.scope, "text", s.at("style-name").unwrap_or("")),
                "text-properties",
            );
            walk.props.0.splice(0..0, own.0);
            let _ = write!(walk.key, "|{}", s.at("style-name").unwrap_or(""));
        }
        let (_, face) = self.slide_face(&walk, false, base.size);

        let mut left = p.side("margin", "left").and_then(length).unwrap_or(0.0);
        let mut first = p.len("text-indent").unwrap_or(0.0);
        let mut mark = String::from("<buNone/>");
        if let Some((style, level, label)) = item {
            let l = style
                .kids
                .iter()
                .find(|l| l.num("level") == Some(level as f64))
                .cloned()
                .unwrap_or_default();
            if let Some(lp) = l.kid("list-level-properties") {
                let get = |n: &str| lp.at(n).and_then(length);
                if let Some(a) = lp.kid("list-level-label-alignment") {
                    left = a.at("margin-left").and_then(length).unwrap_or(left);
                    first = a.at("text-indent").and_then(length).unwrap_or(first);
                } else if o.microsoft
                    && chain.iter().any(|s| {
                        s.kid("paragraph-properties")
                            .is_some_and(|p| p.at("margin-left").is_some())
                    })
                {
                    // 微软的 Office 在段落上写的已经是总的缩进。
                } else if get("space-before").is_some() || get("min-label-width").is_some() {
                    let own = Props(
                        chain
                            .iter()
                            .filter_map(|s| s.kid("paragraph-properties"))
                            .cloned()
                            .collect(),
                    );
                    let width = get("min-label-width").unwrap_or(0.0);
                    left = own.side("margin", "left").and_then(length).unwrap_or(0.0)
                        + get("space-before").unwrap_or(0.0)
                        + width;
                    first = own.len("text-indent").unwrap_or(0.0) - width;
                }
            }
            if label {
                mark = self.bullet(&l, face.size);
            }
        }
        let algn = match p.at("text-align") {
            Some("center") => "ctr",
            Some("end" | "right") => "r",
            Some("justify") => "just",
            _ => "l",
        };
        let _ = write!(
            out,
            "<p><pPr marL=\"{}\" indent=\"{}\" algn=\"{algn}\" lvl=\"{}\"",
            emu(left),
            emu(first),
            item.map_or(0, |i| i.1.clamp(1, 9) - 1)
        );
        if let Some(r) = p
            .side("margin", "right")
            .and_then(length)
            .filter(|r| *r != 0.0)
        {
            let _ = write!(out, " marR=\"{}\"", emu(r));
        }
        if p.at("writing-mode") == Some("rl-tb") {
            out.push_str(" rtl=\"1\"");
        }
        out.push('>');
        let height = p
            .at("line-height")
            .or_else(|| p.at("line-height-at-least"))
            .unwrap_or("100%");
        match (percent(height), length(height)) {
            (Some(k), _) => {
                let _ = write!(
                    out,
                    "<lnSpc><spcPct val=\"{}\"/></lnSpc>",
                    (k * 100_000.0).round()
                );
            }
            (_, Some(l)) if l > 0.0 => {
                let _ = write!(
                    out,
                    "<lnSpc><spcPts val=\"{}\"/></lnSpc>",
                    (l * 100.0).round()
                );
            }
            _ => {}
        }
        for (n, tag) in [("top", "spcBef"), ("bottom", "spcAft")] {
            let v = p.side("margin", n).and_then(length).unwrap_or(0.0);
            let _ = write!(
                out,
                "<{tag}><spcPts val=\"{}\"/></{tag}>",
                (v * 100.0).round()
            );
        }
        out.push_str(&mark);
        let mut tabs = String::new();
        for t in p.kid("tab-stops").iter().flat_map(|t| t.all("tab-stop")) {
            let kind = match t.at("type") {
                Some("center") => "ctr",
                Some("right") => "r",
                Some("char") => "dec",
                _ => "l",
            };
            let _ = write!(
                tabs,
                "<tab pos=\"{}\" algn=\"{kind}\"/>",
                emu(t.at("position").and_then(length).unwrap_or(0.0) + left)
            );
        }
        if !tabs.is_empty() {
            let _ = write!(out, "<tabLst>{tabs}</tabLst>");
        }
        let _ = write!(out, "</pPr>{words}{}</p>", face.slide("endParaRPr"));
    }

    fn bullet(&mut self, l: &El, size: f64) -> String {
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
        let face = self.o.face(&p, false, 0.0);
        let mut o = String::new();
        if let Some(c) = &face.color {
            let _ = write!(o, "<buClr><srgbClr val=\"{c}\"/></buClr>");
        }
        let k = l
            .at("bullet-relative-size")
            .or_else(|| p.at("font-size"))
            .and_then(percent);
        if let Some(k) = k.filter(|k| (k - 1.0).abs() > 0.001) {
            let _ = write!(o, "<buSzPct val=\"{}\"/>", (k * 100_000.0).round());
        } else if face.size > 1.0 && (face.size - size).abs() > 0.1 {
            let _ = write!(o, "<buSzPts val=\"{}\"/>", (face.size * 100.0).round());
        }
        if let Some(c) = l.at("bullet-char").filter(|c| !c.is_empty()) {
            if !face.latin.is_empty() {
                let _ = write!(o, "<buFont typeface=\"{}\"/>", escape(&face.latin));
            }
            let _ = write!(o, "<buChar char=\"{}\"/>", escape(c));
            return o;
        }
        if l.name.ends_with("-image") {
            let id = self.picture(l);
            return id.map_or_else(
                || "<buChar char=\"•\"/>".into(),
                |id| format!("{o}<buBlip><blip r:embed=\"{id}\"/></buBlip>"),
            );
        }
        let f = l.at("num-format").unwrap_or("");
        if f.is_empty() {
            return "<buNone/>".into();
        }
        let own = |n: &str| l.at(n).unwrap_or("").to_owned();
        let kind = format!(
            "={}|{}|{}",
            count_name(f),
            own("num-prefix"),
            own("num-suffix").trim_end()
        );
        let start = self.slides.start.take();
        let anew = std::mem::take(&mut self.slides.anew) || start.is_some();
        let start = start.or(l.num("start-value")).unwrap_or(1.0).max(1.0);
        let _ = write!(
            o,
            "<buAutoNum type=\"{}\" startAt=\"{start}\" anew=\"{}\"/>",
            escape(&kind),
            u8::from(anew)
        );
        o
    }

    fn slide_face(&mut self, w: &Walk, east: bool, size: f64) -> (String, Face) {
        let key = (self.scope, w.key.clone(), east, self.slides.under);
        if let Some(f) = self.slides.faces.get(&key) {
            return f.clone();
        }
        let mut f = self.o.face(&w.props, east, size);
        if f.color.is_none() && self.slides.under {
            f.color = Some("FFFFFF".into());
        }
        let v = (f.slide("rPr"), f);
        self.slides.faces.insert(key, v.clone());
        v
    }

    /// 幻灯片上的表格。
    pub fn slide_table(&mut self, t: &El, spot: Spot) -> String {
        let mut cols: Vec<f64> = Vec::new();
        for c in t.kids.iter().flat_map(|k| {
            if k.is("table-column") {
                vec![k]
            } else if k.name.starts_with("table-") && k.name.contains("column") {
                k.all("table-column").collect()
            } else {
                vec![]
            }
        }) {
            let p = Props::of(
                &self
                    .o
                    .chain(self.scope, "table-column", c.at("style-name").unwrap_or("")),
                "table-column-properties",
            );
            let n = c
                .num("number-columns-repeated")
                .unwrap_or(1.0)
                .clamp(1.0, 1000.0) as usize;
            cols.extend(std::iter::repeat_n(p.len("column-width").unwrap_or(0.0), n));
        }
        let sum: f64 = cols.iter().sum();
        if sum > 0.0 && spot.w > 0.0 {
            cols.iter_mut().for_each(|c| *c *= spot.w / sum);
        } else {
            let n = cols.len().max(1) as f64;
            cols.iter_mut().for_each(|c| *c = spot.w / n);
        }
        // 套用的表格样式：首行、末行、隔行各一种格子。
        let template = t
            .at("template-name")
            .and_then(|n| self.o.style(self.scope, "table-template", n))
            .cloned()
            .unwrap_or_default();
        let uses = |n: &str| t.at(n) == Some("true");
        let mut o = String::from("<tbl><tblPr/><tblGrid>");
        for c in &cols {
            let _ = write!(o, "<gridCol w=\"{}\"/>", emu(*c));
        }
        o.push_str("</tblGrid>");
        let rows: Vec<&El> = t
            .kids
            .iter()
            .flat_map(|k| match &*k.name {
                "table-row" => vec![k],
                "table-header-rows" | "table-rows" => k.all("table-row").collect(),
                _ => vec![],
            })
            .collect();
        for (r, row) in rows.iter().enumerate() {
            let p = Props::of(
                &self
                    .o
                    .chain(self.scope, "table-row", row.at("style-name").unwrap_or("")),
                "table-row-properties",
            );
            let h = p
                .len("row-height")
                .or_else(|| p.len("min-row-height"))
                .unwrap_or(spot.h / rows.len().max(1) as f64);
            let _ = write!(o, "<tr h=\"{}\">", emu(h));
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
                    if c >= cols.len() {
                        break;
                    }
                    if cell.is("covered-table-cell") {
                        o.push_str("<tc hMerge=\"1\"/>");
                        c += 1;
                        continue;
                    }
                    let kind = match (r, c) {
                        (0, _) if uses("use-first-row-styles") => "first-row",
                        (r, _) if r + 1 == rows.len() && uses("use-last-row-styles") => "last-row",
                        (_, 0) if uses("use-first-column-styles") => "first-column",
                        (_, c) if c + 1 == cols.len() && uses("use-last-column-styles") => {
                            "last-column"
                        }
                        (r, _)
                            if uses("use-banding-rows-styles")
                                && (r + usize::from(!uses("use-first-row-styles"))) % 2 == 0 =>
                        {
                            "even-rows"
                        }
                        (_, _) if uses("use-banding-rows-styles") => "odd-rows",
                        _ => "body",
                    };
                    let from = |n: &str| {
                        template
                            .kid(n)
                            .and_then(|k| k.at("style-name"))
                            .unwrap_or("")
                            .to_owned()
                    };
                    let default = row.at("default-cell-style-name").unwrap_or("");
                    let mut chain = self.o.chain(
                        self.scope,
                        "table-cell",
                        cell.at("style-name").unwrap_or(default),
                    );
                    let painted = Props::of(&chain, "table-cell-properties")
                        .at("background-color")
                        .is_some()
                        || Props::of(&chain, "graphic-properties").at("fill").is_some();
                    let band = self.o.chain(self.scope, "table-cell", &from(kind));
                    let body = self.o.chain(self.scope, "table-cell", &from("body"));
                    if self.o.microsoft && !painted && kind == "odd-rows" {
                        // 微软的两套“浅色”表格，隔行的底色是半透明的，写成 ODF 时丢了；不补上字都看不清。
                        let b = Props::of(&body, "table-cell-properties");
                        if b.at("background-color") == Some("transparent") {
                            let k = if b.side("border", "left").is_some() {
                                40
                            } else {
                                20
                            };
                            chain.extend(super::super::xml::parse(&format!(
                                "<style><table-cell-properties opacity=\"{k}%\"/></style>"
                            )));
                        }
                    }
                    chain.extend(band);
                    // 整张表的样式只有上下两条边的，是说表的最上和最下，不是每一行。
                    let b = Props::of(&body, "table-cell-properties");
                    let has = |n: &str| b.side("border", n).and_then(border).is_some();
                    if (has("top") || has("bottom")) && !has("left") && !has("right") {
                        let mut x = String::from("<style><table-cell-properties");
                        if r > 0 {
                            x.push_str(" border-top=\"none\"");
                        }
                        if r + 1 < rows.len() {
                            x.push_str(" border-bottom=\"none\"");
                        }
                        x.push_str("/></style>");
                        chain.extend(super::super::xml::parse(&x));
                    }
                    chain.extend(body);
                    if !self.o.microsoft {
                        // 格子里的字没说清楚的，跟“标准”图形样式走。
                        chain.extend(self.o.chain(self.scope, "graphic", "standard").iter().map(
                            |s| {
                                let mut n = (**s).clone();
                                n.kids.retain(|k| k.is("text-properties"));
                                El::from(n)
                            },
                        ));
                    }
                    let x = self.slide_cell(cell, &chain);
                    o.push_str(&x);
                    c += 1;
                }
            }
            o.push_str("</tr>");
        }
        o.push_str("</tbl>");
        o
    }

    /// 接下来的字写在这种填充上。
    pub fn ground(&mut self, fill: &str) {
        self.slides.under = dark(fill).unwrap_or(self.slides.dark);
    }

    fn slide_cell(&mut self, e: &El, chain: &[El]) -> String {
        // 格子的样子有的写在 graphic-properties 里，有的写在 table-cell-properties 里。
        let mut p = Props::of(chain, "graphic-properties");
        p.0.extend(Props::of(chain, "table-cell-properties").0);
        let edges = {
            let mut b = Props::of(chain, "paragraph-properties");
            b.0.extend(p.0.iter().cloned());
            b
        };
        let span = |n: &str| e.num(n).unwrap_or(1.0).max(1.0);
        let mut o = format!(
            "<tc gridSpan=\"{}\" rowSpan=\"{}\">",
            span("number-columns-spanned"),
            span("number-rows-spanned")
        );
        let fill = if p.at("fill").is_some()
            || p.at("background-color").and_then(ink).is_some()
            || p.at("fill-color").is_some()
        {
            self.fill(&p, true)
        } else {
            "<noFill/>".into()
        };
        self.ground(&fill);
        let _ = write!(
            o,
            "<txBody><bodyPr/>{}</txBody>",
            self.paragraphs(&e.kids, e, chain)
        );
        let pad = |n: &str, d: f64| emu(p.side("padding", n).and_then(length).unwrap_or(d));
        let _ = write!(
            o,
            "<tcPr marL=\"{}\" marR=\"{}\" marT=\"{}\" marB=\"{}\"",
            pad("left", 7.1),
            pad("right", 7.1),
            pad("top", 3.55),
            pad("bottom", 3.55)
        );
        o.push_str(
            match p
                .at("textarea-vertical-align")
                .or_else(|| p.at("vertical-align"))
            {
                Some("middle") => " anchor=\"ctr\"",
                Some("bottom") => " anchor=\"b\"",
                _ => "",
            },
        );
        let way = edges.at("writing-mode").unwrap_or("");
        o.push_str(
            match p.at("rotation-angle").and_then(number).unwrap_or(0.0) as i32 {
                90 => " vert=\"vert270\"",
                270 => " vert=\"vert\"",
                _ if way.starts_with("tb") => " vert=\"eaVert\"",
                _ if way.starts_with("bt") => " vert=\"vert270\"",
                _ => "",
            },
        );
        o.push('>');
        for (n, tag) in [
            ("left", "lnL"),
            ("right", "lnR"),
            ("top", "lnT"),
            ("bottom", "lnB"),
        ] {
            match edges.side("border", n).and_then(border) {
                Some((w, style, c)) => {
                    let (kind, dash) = match style {
                        "dashed" => ("sng", "dash"),
                        "dotted" => ("sng", "sysDot"),
                        "double" => ("dbl", "solid"),
                        _ => ("sng", "solid"),
                    };
                    let _ = write!(
                        o,
                        "<{tag} w=\"{}\" cmpd=\"{kind}\"><solidFill><srgbClr val=\"{c}\"/></solidFill><prstDash val=\"{dash}\"/></{tag}>",
                        emu(w)
                    );
                }
                None => {
                    let _ = write!(o, "<{tag}><noFill/></{tag}>");
                }
            }
        }
        let _ = write!(o, "{fill}</tcPr></tc>");
        o
    }
}

/// 写好的填充是不是深色；没有填充，或者是图片，说不上来。
fn dark(fill: &str) -> Option<bool> {
    let all: Vec<f64> = fill
        .match_indices("srgbClr val=\"")
        .filter_map(|(i, m)| {
            let c = fill.get(i + m.len()..)?.get(..6)?;
            // 亮度按人眼算；0.18 上下黑字白字一样清楚。
            let v = |i: usize| {
                u8::from_str_radix(c.get(i..i + 2)?, 16)
                    .ok()
                    .map(|v| (f64::from(v) / 255.0).powf(2.2))
            };
            Some(v(0)? * 0.2126 + v(2)? * 0.7152 + v(4)? * 0.0722)
        })
        .collect();
    (!all.is_empty()).then(|| all.iter().sum::<f64>() / all.len() as f64 <= 0.18)
}

/// 形状给里面的字定的样子。
struct Shape {
    key: String,
    text: Props,
    para: Props,
    /// 大纲占位符的样式，去掉末尾的级别。
    outline: Option<String>,
    size: f64,
}

struct Runs<'m, 'a> {
    m: &'m mut Maker<'a>,
    out: String,
    size: f64,
}

impl Sink for Runs<'_, '_> {
    fn text(&mut self, w: &Walk, s: &str) {
        let (mut look, f) = self.m.slide_face(w, false, self.size);
        let (mut east, g) = self.m.slide_face(w, true, self.size);
        if let Some(to) = &w.link {
            let end = format!("<hlinkClick href=\"{}\"/></rPr>", escape(to));
            look = look.replace("</rPr>", &end);
            east = east.replace("</rPr>", &end);
        }
        if (f.size - g.size).abs() < 0.01 && f.bold == g.bold && f.italic == g.italic {
            let _ = write!(self.out, "<r>{look}<t>{}</t></r>", escape(s));
            return;
        }
        for (is_east, s) in super::super::draw::split_scripts(s, false) {
            let _ = write!(
                self.out,
                "<r>{}<t>{}</t></r>",
                if is_east { &east } else { &look },
                escape(&s)
            );
        }
    }

    fn thing(&mut self, w: &Walk, e: &El) {
        let look = self.m.slide_face(w, false, self.size).0;
        let n = &*e.name;
        if n.starts_with("bookmark") {
            return;
        }
        let t = match n {
            "tab" => "\t".into(),
            "line-break" => {
                let _ = write!(self.out, "<br>{look}</br>");
                return;
            }
            "page-number" => self.m.slides.page.to_string(),
            "page-count" => self.m.slides.pages.to_string(),
            "header" | "footer" | "date-time" => {
                self.m.slides.fields.get(n).cloned().unwrap_or_default()
            }
            _ => e.words(),
        };
        let _ = write!(self.out, "<r>{look}<t>{}</t></r>", escape(&t));
    }
}
