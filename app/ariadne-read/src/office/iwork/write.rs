//! 文字和演示：换写成不打包的 OpenDocument。

use std::collections::HashMap;
use std::fmt::Write;

use base64::Engine;

use super::super::xml::escape;
use super::model::*;
use super::{attr, code};

const NAMES: [(&str, &str); 10] = [
    ("office", "office"),
    ("style", "style"),
    ("text", "text"),
    ("table", "table"),
    ("draw", "drawing"),
    ("presentation", "presentation"),
    ("fo", "xsl-fo-compatible"),
    ("svg", "svg-compatible"),
    ("number", "datastyle"),
    ("chart", "chart"),
];

#[derive(Default)]
struct Flat {
    named: String,
    auto: String,
    masters: String,
    count: usize,
    known: HashMap<String, String>,
    /// 图片的数据 → 写好的文字，同一张图只编一次码。
    data: HashMap<usize, String>,
    show: bool,
}

pub fn write(doc: &Doc) -> String {
    let mut f = Flat::default();
    let (kind, body) = match &doc.body {
        Body::Text {
            paper,
            sections,
            story,
            floats,
        } => ("text", f.document(paper, sections, story, floats)),
        Body::Show {
            size,
            slides,
            drawing,
        } => {
            f.show = true;
            let kind = if *drawing { "drawing" } else { "presentation" };
            let kind = if kind == "drawing" { "graphics" } else { kind };
            (kind, f.slides(*size, slides))
        }
        Body::Sheets(_) => ("spreadsheet", String::new()),
    };
    let tag = if kind == "graphics" { "drawing" } else { kind };
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document");
    for (p, long) in NAMES {
        let _ = write!(
            s,
            " xmlns:{p}=\"urn:oasis:names:tc:opendocument:xmlns:{long}:1.0\""
        );
    }
    let _ = write!(
        s,
        " xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" office:mimetype=\"application/vnd.oasis.opendocument.{kind}\"><office:styles><style:default-style style:family=\"paragraph\"><style:text-properties fo:font-size=\"12pt\"/></style:default-style>{}</office:styles><office:automatic-styles>{}</office:automatic-styles><office:master-styles>{}</office:master-styles><office:body><office:{tag}>{body}</office:{tag}></office:body></office:document>",
        f.named, f.auto, f.masters
    );
    s
}

fn pt(v: f64) -> String {
    format!("{}pt", (v * 1000.0).round() / 1000.0)
}

fn percent(v: f64) -> String {
    format!("{}%", (v * 1000.0).round() / 10.0)
}

/// 一条线，写成 `0.5pt solid #000000`。
fn line(e: &Edge) -> String {
    let kind = match e.dash {
        Dash::Solid => "solid",
        Dash::Dots => "dotted",
        Dash::Dashes => "dashed",
    };
    format!("{} {kind} #{}", pt(e.wide.max(0.05)), e.ink.hex())
}

impl Flat {
    fn next(&mut self, kind: &str) -> String {
        self.count += 1;
        format!("{kind}{}", self.count)
    }

    /// 样子一样的只写一个；`body` 里的名字用不着。
    fn style(&mut self, family: &str, more: &str, body: &str) -> String {
        let key = format!("{family}|{more}|{body}");
        if let Some(n) = self.known.get(&key) {
            return n.clone();
        }
        let n = self.next("s");
        let _ = write!(
            self.auto,
            "<style:style style:family=\"{family}\" style:name=\"{n}\"{more}>{body}</style:style>"
        );
        self.known.insert(key, n.clone());
        n
    }

    // ---- 文字文稿 ----

    fn document(
        &mut self,
        paper: &Paper,
        sections: &[Section],
        story: &Story,
        floats: &[(usize, Frame)],
    ) -> String {
        let usual = [Section::default()];
        let sections = if sections.is_empty() {
            &usual[..]
        } else {
            sections
        };
        let layouts: Vec<String> = sections.iter().map(|s| self.section(paper, s)).collect();
        let mut out = String::new();
        for (page, f) in floats {
            let more = format!(
                " text:anchor-type=\"page\" text:anchor-page-number=\"{}\"",
                page + 1
            );
            // 字盖在它上面还是绕开它：Pages 里摆着的东西默认在字的下面。
            let look = " style:wrap=\"run-through\" style:run-through=\"background\" style:vertical-pos=\"from-top\" style:vertical-rel=\"page\" style:horizontal-pos=\"from-left\" style:horizontal-rel=\"page\"";
            self.frame(f, &more, look, 0, &mut out);
        }
        let mut turn = (0, true);
        for p in story {
            let new = p.section.filter(|s| *s < layouts.len());
            if let Some(s) = new {
                turn = (s, true);
            }
            let page = turn.1.then(|| layouts[turn.0].clone());
            let start = sections[turn.0].start.filter(|_| turn.1);
            turn.1 = false;
            self.para(p, page.as_deref(), start, 0, &mut out);
        }
        out
    }

    fn section(&mut self, paper: &Paper, s: &Section) -> String {
        let n = self.next("M");
        let (w, h) = paper.size;
        let [left, mut top, right, mut bottom] = paper.margin;
        let (mut bands, mut words) = (String::new(), String::new());
        for (tag, all, far, side) in [
            ("header", &s.heads, paper.bands.0, &mut top),
            ("footer", &s.feet, paper.bands.1, &mut bottom),
        ] {
            let mut text = |s: &Option<Story>| {
                let s = s.as_ref()?;
                let mut o = String::new();
                for p in s {
                    self.para(p, None, None, 1, &mut o);
                }
                Some(o)
            };
            let (first, left, right) = (text(&all[0]), text(&all[1]), text(&all[2]));
            if first.is_none() && left.is_none() && right.is_none() {
                continue;
            }
            let _ = write!(
                words,
                "<style:{tag}>{}</style:{tag}>",
                right.unwrap_or_default()
            );
            if let Some(t) = left {
                let _ = write!(words, "<style:{tag}-left>{t}</style:{tag}-left>");
            }
            if let Some(t) = first {
                let _ = write!(words, "<style:{tag}-first>{t}</style:{tag}-first>");
            }
            // 页边距是正文离纸边多远，页眉在它里面。
            let far = far.clamp(0.0, (*side - 1.0).max(0.0));
            let _ = write!(
                bands,
                "<style:{tag}-style><style:header-footer-properties fo:min-height=\"{}\"/></style:{tag}-style>",
                pt(*side - far)
            );
            *side = far;
        }
        let mut look = String::new();
        for (n, v) in [
            ("fo:page-width", w),
            ("fo:page-height", h),
            ("fo:margin-top", top),
            ("fo:margin-bottom", bottom),
            ("fo:margin-left", left),
            ("fo:margin-right", right),
        ] {
            attr(&mut look, n, &pt(v));
        }
        if w > h {
            attr(&mut look, "style:print-orientation", "landscape");
        }
        let cols = s.columns.filter(|c| c.0 > 1).map(|(n, gap)| {
            format!(
                "<style:columns fo:column-count=\"{n}\" fo:column-gap=\"{}\"/>",
                pt(gap)
            )
        });
        let _ = write!(
            self.auto,
            "<style:page-layout style:name=\"{n}\"><style:page-layout-properties{look}>{}</style:page-layout-properties>{bands}</style:page-layout>",
            cols.unwrap_or_default()
        );
        let _ = write!(
            self.masters,
            "<style:master-page style:name=\"{n}\" style:page-layout-name=\"{n}\">{words}</style:master-page>"
        );
        n
    }

    // ---- 幻灯片 ----

    fn slides(&mut self, (w, h): (f64, f64), all: &[Slide]) -> String {
        let _ = write!(
            self.auto,
            "<style:page-layout style:name=\"M\"><style:page-layout-properties fo:page-width=\"{}\" fo:page-height=\"{}\" fo:margin=\"0pt\"/></style:page-layout>",
            pt(w),
            pt(h)
        );
        self.masters
            .push_str("<style:master-page style:name=\"M\" style:page-layout-name=\"M\"/>");
        let mut out = String::new();
        for s in all {
            let mut look = String::new();
            if let Some(f) = &s.back {
                self.fill(Some(f), 1.0, &mut look);
            }
            if s.hidden {
                attr(&mut look, "presentation:visibility", "hidden");
            }
            let look = format!("<style:drawing-page-properties{look}/>");
            let style = self.style("drawing-page", "", &look);
            out.push_str("<draw:page");
            attr(&mut out, "draw:name", &s.name);
            let _ = write!(
                out,
                " draw:style-name=\"{style}\" draw:master-page-name=\"M\">"
            );
            for f in &s.things {
                self.frame(f, "", "", 0, &mut out);
            }
            if !s.notes.is_empty() {
                out.push_str(
                    "<presentation:notes><draw:frame presentation:class=\"notes\"><draw:text-box>",
                );
                for p in &s.notes {
                    self.para(p, None, None, 1, &mut out);
                }
                out.push_str("</draw:text-box></draw:frame></presentation:notes>");
            }
            out.push_str("</draw:page>");
        }
        out
    }

    // ---- 段落 ----

    /// 一段。里面有表格的，在那里断开。
    fn para(
        &mut self,
        p: &Para,
        page: Option<&str>,
        start: Option<u32>,
        deep: usize,
        out: &mut String,
    ) {
        if deep > 12 {
            return;
        }
        let mut page = page;
        let mut start = start;
        let mut turn = None;
        let mut words = String::new();
        let mut first = true;
        let tables = p.runs.iter().any(|r| matches!(r, Run::Table(_)));
        // 前后的字和表格各成一段；只有表格的，不留空行。
        let end = |f: &mut Self,
                   words: &mut String,
                   page: &mut Option<&str>,
                   start: &mut Option<u32>,
                   turn: &mut Option<&'static str>,
                   first: &mut bool,
                   out: &mut String| {
            let name = f.form(p, page.take(), start.take(), turn.take());
            let tag = if p.level.is_some() && !f.show {
                "h"
            } else {
                "p"
            };
            let mut s = format!("<text:{tag} text:style-name=\"{name}\"");
            if let Some(l) = p.level.filter(|_| tag == "h") {
                let _ = write!(s, " text:outline-level=\"{l}\"");
            }
            let _ = write!(s, ">{words}</text:{tag}>");
            words.clear();
            match p.label.as_ref().filter(|_| *first) {
                Some(l) => {
                    let list = f.label(l);
                    let _ = write!(
                        out,
                        "<text:list text:style-name=\"{list}\"><text:list-item>{s}</text:list-item></text:list>"
                    );
                }
                None => out.push_str(&s),
            }
            *first = false;
        };
        for r in &p.runs {
            match r {
                Run::Text { text, look, link } => {
                    self.words(text, look, link.as_deref(), &mut words)
                }
                Run::Line => words.push_str("<text:line-break/>"),
                Run::Page | Run::Column => {
                    if !self.show {
                        end(
                            self, &mut words, &mut page, &mut start, &mut turn, &mut first, out,
                        );
                        turn = Some(if matches!(r, Run::Page) {
                            "page"
                        } else {
                            "column"
                        });
                    }
                }
                Run::Number(l) => {
                    let s = self.letters(l);
                    let _ = write!(
                        words,
                        "<text:span text:style-name=\"{s}\"><text:page-number>1</text:page-number></text:span>"
                    );
                }
                Run::Count(l) => {
                    let s = self.letters(l);
                    let _ = write!(
                        words,
                        "<text:span text:style-name=\"{s}\"><text:page-count>1</text:page-count></text:span>"
                    );
                }
                Run::Note { end, story } => {
                    let kind = if *end { "endnote" } else { "footnote" };
                    let id = self.next("n");
                    let _ = write!(
                        words,
                        "<text:note text:note-class=\"{kind}\" text:id=\"{id}\"><text:note-citation/><text:note-body>"
                    );
                    for p in story {
                        self.para(p, None, None, deep + 1, &mut words);
                    }
                    words.push_str("</text:note-body></text:note>");
                }
                Run::Remark { who, when, text } => {
                    let _ = write!(
                        words,
                        "<office:annotation><dc:creator>{}</dc:creator><dc:date>{}</dc:date><text:p>{}</text:p></office:annotation>",
                        escape(who),
                        escape(when),
                        escape(text)
                    );
                }
                Run::Thing(f) => {
                    self.frame(f, " text:anchor-type=\"as-char\"", "", deep + 1, &mut words);
                }
                Run::Table(g) => {
                    if !words.is_empty() {
                        end(
                            self, &mut words, &mut page, &mut start, &mut turn, &mut first, out,
                        );
                    }
                    self.table(g, page.take(), turn.take().is_some(), deep + 1, out);
                }
            }
        }
        if !words.is_empty() || !tables {
            end(
                self, &mut words, &mut page, &mut start, &mut turn, &mut first, out,
            );
        }
    }

    fn words(&mut self, text: &str, look: &Look, link: Option<&str>, out: &mut String) {
        if text.is_empty() {
            return;
        }
        if let Some(l) = link {
            out.push_str("<text:a xlink:type=\"simple\"");
            attr(out, "xlink:href", l);
            out.push('>');
        }
        let s = self.letters(look);
        let _ = write!(
            out,
            "<text:span text:style-name=\"{s}\">{}</text:span>",
            super::super::uof::spaced(text)
        );
        if link.is_some() {
            out.push_str("</text:a>");
        }
    }

    fn letters(&mut self, l: &Look) -> String {
        let body = format!("<style:text-properties{}/>", letters(l));
        self.style("text", "", &body)
    }

    fn form(
        &mut self,
        p: &Para,
        page: Option<&str>,
        start: Option<u32>,
        turn: Option<&str>,
    ) -> String {
        let f = &p.form;
        let mut o = String::from("<style:paragraph-properties");
        // 样子都写全：没写的是 0，不跟着默认样式走。
        let left = p.label.as_ref().map_or(f.left.unwrap_or(0.0), |l| l.words);
        let first = match &p.label {
            Some(l) => l.at - l.words,
            None => f.first.map_or(0.0, |v| v - left),
        };
        for (n, v) in [
            ("fo:margin-left", left),
            ("fo:margin-right", f.right.unwrap_or(0.0)),
            ("fo:text-indent", first),
            ("fo:margin-top", f.before.unwrap_or(0.0).max(0.0)),
            ("fo:margin-bottom", f.after.unwrap_or(0.0).max(0.0)),
        ] {
            attr(&mut o, n, &pt(v.clamp(-3000.0, 3000.0)));
        }
        let way = match f.way.unwrap_or(Way::Natural) {
            Way::Left => "left",
            Way::Right => "right",
            Way::Center => "center",
            Way::Justify => "justify",
            Way::Natural => "start",
        };
        attr(&mut o, "fo:text-align", way);
        match f.lead {
            Some(Lead::Times(v)) => attr(&mut o, "fo:line-height", &percent(v.clamp(0.1, 20.0))),
            Some(Lead::Exact(v)) => attr(&mut o, "fo:line-height", &pt(v.max(1.0))),
            Some(Lead::AtLeast(v)) => attr(&mut o, "style:line-height-at-least", &pt(v)),
            Some(Lead::Between(v)) => {
                // 行间另外空开的，加在一行的高度上。
                let size = p.look.size.unwrap_or(12.0);
                attr(&mut o, "fo:line-height", &pt((size * 1.2 + v).max(1.0)));
            }
            None => {}
        }
        if let Some(Some(c)) = f.back {
            attr(&mut o, "fo:background-color", &format!("#{}", c.hex()));
        }
        if let Some(Some(e)) = &f.rule {
            let sides = f.sides.unwrap_or(0);
            for (bit, n) in [(1, "top"), (2, "bottom"), (4, "left"), (8, "right")] {
                if sides & bit != 0 {
                    attr(&mut o, &format!("fo:border-{n}"), &line(e));
                }
            }
        }
        let turn = turn.or(f.turn.unwrap_or(false).then_some("page"));
        if let Some(t) = turn {
            attr(&mut o, "fo:break-before", t);
        }
        if f.keep == Some(true) {
            attr(&mut o, "fo:keep-together", "always");
        }
        if f.next == Some(true) {
            attr(&mut o, "fo:keep-with-next", "always");
        }
        if f.rtl == Some(true) {
            attr(&mut o, "style:writing-mode", "rl-tb");
        }
        if let Some(n) = start {
            attr(&mut o, "style:page-number", &n.to_string());
        }
        o.push('>');
        if let Some(all) = f.stops.as_ref().filter(|s| !s.is_empty()) {
            o.push_str("<style:tab-stops>");
            for t in all {
                // 从段落的左边算起。
                let _ = write!(o, "<style:tab-stop style:position=\"{}\"", pt(t.at - left));
                match t.kind {
                    1 => attr(&mut o, "style:type", "center"),
                    2 => attr(&mut o, "style:type", "right"),
                    3 => {
                        attr(&mut o, "style:type", "char");
                        attr(&mut o, "style:char", ".");
                    }
                    _ => {}
                }
                if !t.lead.trim().is_empty() {
                    attr(&mut o, "style:leader-style", "solid");
                    attr(&mut o, "style:leader-text", &t.lead);
                }
                o.push_str("/>");
            }
            o.push_str("</style:tab-stops>");
        }
        let _ = write!(
            o,
            "</style:paragraph-properties><style:text-properties{}/>",
            letters(&p.look)
        );
        let more = page
            .map(|n| format!(" style:master-page-name=\"{n}\""))
            .unwrap_or_default();
        self.style("paragraph", &more, &o)
    }

    /// 行首的记号：数字也是算好了的，都当作符号写。
    fn label(&mut self, l: &Label) -> String {
        let look = letters(&l.look);
        let key = format!("list|{l:?}");
        if let Some(n) = self.known.get(&key) {
            return n.clone();
        }
        let n = self.next("L");
        let o = &mut self.auto;
        let _ = write!(
            o,
            "<text:list-style style:name=\"{n}\"><text:list-level-style-bullet text:level=\"1\""
        );
        attr(o, "text:bullet-char", &l.text);
        let _ = write!(
            o,
            "><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" text:list-tab-stop-position=\"{0}\" fo:margin-left=\"{0}\" fo:text-indent=\"{1}\"/></style:list-level-properties><style:text-properties{look}/></text:list-level-style-bullet></text:list-style>",
            pt(l.words),
            pt(l.at - l.words)
        );
        self.known.insert(key, n.clone());
        n
    }

    // ---- 表格 ----

    fn table(&mut self, g: &Grid, page: Option<&str>, turn: bool, deep: usize, out: &mut String) {
        if g.columns.is_empty() || g.rows.is_empty() {
            return;
        }
        let more = page
            .map(|n| format!(" style:master-page-name=\"{n}\""))
            .unwrap_or_default();
        let mut look = format!(" style:width=\"{}\" table:align=\"left\"", pt(g.wide()));
        if turn {
            attr(&mut look, "fo:break-before", "page");
        }
        let name = self.style("table", &more, &format!("<style:table-properties{look}/>"));
        let _ = write!(out, "<table:table table:style-name=\"{name}\">");
        for w in &g.columns {
            let body = format!(
                "<style:table-column-properties style:column-width=\"{}\"/>",
                pt(w.max(1.0))
            );
            let n = self.style("table-column", "", &body);
            let _ = write!(out, "<table:table-column table:style-name=\"{n}\"/>");
        }
        let spans: HashMap<(u32, u32), (u32, u32)> =
            g.spans.iter().map(|s| ((s.0, s.1), (s.2, s.3))).collect();
        let mut held = std::collections::HashSet::new();
        for s in &g.spans {
            for r in s.0..s.0.saturating_add(s.2).min(g.rows.len() as u32) {
                for c in s.1..s.1.saturating_add(s.3).min(g.columns.len() as u32) {
                    if (r, c) != (s.0, s.1) {
                        held.insert((r, c));
                    }
                }
            }
        }
        let heads = if self.show {
            0
        } else {
            g.heads.0.min(g.rows.len() - 1)
        };
        for (r, row) in g.rows.iter().enumerate() {
            if r == 0 && heads > 0 {
                out.push_str("<table:table-header-rows>");
            }
            if !row.hidden {
                let body = format!(
                    "<style:table-row-properties style:min-row-height=\"{}\"/>",
                    pt(row.high.max(1.0))
                );
                let n = self.style("table-row", "", &body);
                let _ = write!(out, "<table:table-row table:style-name=\"{n}\">");
                for c in 0..g.columns.len() {
                    let at = (r as u32, c as u32);
                    if held.contains(&at) {
                        out.push_str("<table:covered-table-cell/>");
                        continue;
                    }
                    let span = spans.get(&at).copied().unwrap_or((1, 1));
                    self.cell(g.cells.get(&at), span, deep, out);
                }
                out.push_str("</table:table-row>");
            }
            if heads > 0 && r + 1 == heads {
                out.push_str("</table:table-header-rows>");
            }
        }
        out.push_str("</table:table>");
    }

    fn cell(&mut self, c: Option<&Cell>, (tall, wide): (u32, u32), deep: usize, out: &mut String) {
        let mut look = String::new();
        let usual = Cell::default();
        let c = c.unwrap_or(&usual);
        let s = &*c.style;
        if let Some(f) = &s.fill {
            // 格子的底色只能是一种颜色。
            if let Some(i) = plain(f) {
                attr(&mut look, "fo:background-color", &format!("#{}", i.hex()));
            }
        }
        for (e, n) in s.edges.iter().zip(["left", "top", "right", "bottom"]) {
            let v = e.as_ref().map_or_else(|| "none".to_owned(), line);
            attr(&mut look, &format!("fo:border-{n}"), &v);
        }
        for (v, n) in s
            .pad
            .unwrap_or([4.0; 4])
            .iter()
            .zip(["left", "top", "right", "bottom"])
        {
            attr(&mut look, &format!("fo:padding-{n}"), &pt(v.max(0.0)));
        }
        let up = match s.up {
            Up::Top => "top",
            Up::Middle => "middle",
            Up::Bottom => "bottom",
        };
        attr(&mut look, "style:vertical-align", up);
        let body = format!("<style:table-cell-properties{look}/>");
        let n = self.style("table-cell", "", &body);
        let _ = write!(out, "<table:table-cell table:style-name=\"{n}\"");
        if (tall, wide) != (1, 1) {
            let _ = write!(
                out,
                " table:number-rows-spanned=\"{tall}\" table:number-columns-spanned=\"{wide}\""
            );
        }
        out.push('>');
        if let Some(t) = &c.story {
            for p in t {
                self.para(p, None, None, deep + 1, out);
            }
        } else {
            let mut form = s.form.clone();
            if matches!(form.way, None | Some(Way::Natural)) {
                form.way = Some(match c.value {
                    Value::Number(_) | Value::Date(_) | Value::Span(_) => Way::Right,
                    Value::Bool(_) => Way::Center,
                    _ => Way::Natural,
                });
            }
            let shown = code::shown(&c.value, c.code.as_deref());
            for one in shown.split('\n') {
                let p = Para {
                    form: form.clone(),
                    look: s.look.clone(),
                    runs: vec![Run::Text {
                        text: one.to_owned(),
                        look: s.look.clone(),
                        link: None,
                    }],
                    ..Para::default()
                };
                self.para(&p, None, None, deep + 1, out);
            }
        }
        out.push_str("</table:table-cell>");
    }

    // ---- 图形 ----

    fn picture(&mut self, data: &Bytes) -> &str {
        let key = std::sync::Arc::as_ptr(data) as usize;
        self.data
            .entry(key)
            .or_insert_with(|| base64::engine::general_purpose::STANDARD.encode(&**data))
    }

    fn graphic(&mut self, look: &str) -> String {
        self.style("graphic", "", &format!("<style:graphic-properties{look}/>"))
    }

    /// `more` 是写在元素上的，`look` 是位置和绕排这些样子。
    fn frame(&mut self, f: &Frame, more: &str, look: &str, deep: usize, out: &mut String) {
        if deep > 12 {
            return;
        }
        if let Some(l) = &f.link {
            out.push_str("<draw:a xlink:type=\"simple\"");
            attr(out, "xlink:href", l);
            out.push('>');
        }
        let mut look = look.to_owned();
        if let Some(s) = &f.shade {
            attr(&mut look, "draw:shadow", "visible");
            attr(&mut look, "draw:shadow-color", &format!("#{}", s.ink.hex()));
            attr(
                &mut look,
                "draw:shadow-opacity",
                &percent(s.ink.a * f.clear),
            );
            attr(&mut look, "draw:shadow-offset-x", &pt(s.x));
            attr(&mut look, "draw:shadow-offset-y", &pt(s.y));
            if s.blur > 0.0 {
                attr(&mut look, "loext:shadow-blur", &pt(s.blur));
            }
        }
        match &f.thing {
            Thing::Shape(g) => self.shape(f, g, more, look, deep, out),
            Thing::Image { data, crop, edge } => {
                let cut = crop.filter(|c| c.iter().any(|v| v.abs() > 1e-4));
                if let Some(e) = edge {
                    self.edge(Some(e), f.clear, &mut look);
                } else {
                    attr(&mut look, "draw:stroke", "none");
                }
                if f.clear < 1.0 {
                    attr(&mut look, "draw:image-opacity", &percent(f.clear));
                }
                if let Some(c) = cut
                    && let Some((w, h)) = super::super::odf::natural(data)
                {
                    // 按图片原来的大小量。
                    let v = format!(
                        "rect({}, {}, {}, {})",
                        pt(c[1] * h),
                        pt(c[2] * w),
                        pt(c[3] * h),
                        pt(c[0] * w)
                    );
                    attr(&mut look, "fo:clip", &v);
                }
                match f.flip {
                    (true, true) => attr(&mut look, "style:mirror", "horizontal vertical"),
                    (true, _) => attr(&mut look, "style:mirror", "horizontal"),
                    (_, true) => attr(&mut look, "style:mirror", "vertical"),
                    _ => {}
                }
                let n = self.graphic(&look);
                let _ = write!(
                    out,
                    "<draw:frame draw:style-name=\"{n}\"{more}{}><draw:image><office:binary-data>",
                    place(f.spot, f.turn)
                );
                out.push_str(self.picture(data));
                out.push_str("</office:binary-data></draw:image></draw:frame>");
            }
            Thing::Table(g) => {
                attr(&mut look, "draw:stroke", "none");
                attr(&mut look, "draw:fill", "none");
                for n in ["left", "right", "top", "bottom"] {
                    attr(&mut look, &format!("fo:padding-{n}"), "0pt");
                }
                let n = self.graphic(&look);
                let _ = write!(
                    out,
                    "<draw:frame draw:style-name=\"{n}\"{more}{}>",
                    place(f.spot, f.turn)
                );
                // 文字文稿的框里不能直接放表格。
                let boxed = !self.show;
                if boxed {
                    out.push_str("<draw:text-box>");
                }
                if boxed && g.titled && !g.name.is_empty() {
                    let n = self.style(
                        "paragraph",
                        "",
                        "<style:paragraph-properties fo:text-align=\"center\"/>",
                    );
                    let name = escape(&g.name);
                    let _ = write!(out, "<text:p text:style-name=\"{n}\">{name}</text:p>");
                }
                self.table(g, None, false, deep + 1, out);
                if boxed {
                    out.push_str("</draw:text-box>");
                }
                out.push_str("</draw:frame>");
            }
            Thing::Group(all) => {
                let n = self.graphic(&look);
                let _ = write!(out, "<draw:g draw:style-name=\"{n}\"{more}>");
                for k in all {
                    self.frame(k, "", "", deep + 1, out);
                }
                out.push_str("</draw:g>");
            }
            Thing::Chart(c) => {
                attr(&mut look, "draw:stroke", "none");
                attr(&mut look, "draw:fill", "none");
                let n = self.graphic(&look);
                let _ = write!(
                    out,
                    "<draw:frame draw:style-name=\"{n}\"{more}{}><draw:object>{}</draw:object></draw:frame>",
                    place(f.spot, f.turn),
                    chart(c, (f.spot.w, f.spot.h))
                );
            }
        }
        if f.link.is_some() {
            out.push_str("</draw:a>");
        }
    }

    fn shape(
        &mut self,
        f: &Frame,
        g: &Figure,
        more: &str,
        mut look: String,
        deep: usize,
        out: &mut String,
    ) {
        self.fill(g.fill.as_ref(), f.clear, &mut look);
        self.edge(g.edge.as_ref(), f.clear, &mut look);
        if g.edge.is_some() {
            for (e, side) in g.ends.iter().zip(["start", "end"]) {
                if let Some(e) = e {
                    attr(&mut look, &format!("draw:marker-{side}"), e);
                    let wide = g.edge.map_or(1.0, |e| e.wide).max(0.75) * 3.0;
                    attr(&mut look, &format!("draw:marker-{side}-width"), &pt(wide));
                }
            }
        }
        for (v, n) in g.pad.iter().zip(["left", "top", "right", "bottom"]) {
            attr(&mut look, &format!("fo:padding-{n}"), &pt(v.max(0.0)));
        }
        let up = match g.up {
            Up::Top => "top",
            Up::Middle => "middle",
            Up::Bottom => "bottom",
        };
        attr(&mut look, "draw:textarea-vertical-align", up);
        attr(&mut look, "draw:textarea-horizontal-align", "justify");
        if g.shrink {
            attr(&mut look, "draw:fit-to-size", "shrink-to-fit");
        }
        if g.upright {
            attr(&mut look, "style:writing-mode", "tb-rl");
        }
        let cols = g.columns.filter(|c| c.0 > 1).map(|(n, gap)| {
            format!(
                "<style:columns fo:column-count=\"{n}\" fo:column-gap=\"{}\"/>",
                pt(gap)
            )
        });
        let body = format!(
            "<style:graphic-properties{look}>{}</style:graphic-properties>",
            cols.unwrap_or_default()
        );
        let n = self.style("graphic", "", &body);
        let s = f.spot;
        // 两点的直线：没有面积的框，路径按比例算不出来。
        if let Some(p) = &g.path
            && g.text.is_empty()
            && let [Seg::Move(a, b), Seg::Line(c, d)] = p.segs[..]
        {
            let k = |v: f64, from: f64, all: f64| if all > 0.01 { v / all * from } else { v };
            let mut ends = [
                (k(a, s.w, p.size.0), k(b, s.h, p.size.1)),
                (k(c, s.w, p.size.0), k(d, s.h, p.size.1)),
            ];
            let (sin, cos) = f.turn.to_radians().sin_cos();
            for e in &mut ends {
                let (mut x, mut y) = (e.0 - s.w / 2.0, e.1 - s.h / 2.0);
                if f.flip.0 {
                    x = -x;
                }
                if f.flip.1 {
                    y = -y;
                }
                *e = (
                    s.x + s.w / 2.0 + x * cos - y * sin,
                    s.y + s.h / 2.0 + x * sin + y * cos,
                );
            }
            let _ = write!(
                out,
                "<draw:line draw:style-name=\"{n}\"{more} svg:x1=\"{}\" svg:y1=\"{}\" svg:x2=\"{}\" svg:y2=\"{}\"/>",
                pt(ends[0].0),
                pt(ends[0].1),
                pt(ends[1].0),
                pt(ends[1].1)
            );
            return;
        }
        let mut words = String::new();
        for p in &g.text {
            self.para(p, None, None, deep + 1, &mut words);
        }
        let _ = write!(
            out,
            "<draw:custom-shape draw:style-name=\"{n}\"{more}{}>{words}",
            place(s, f.turn)
        );
        match &g.path {
            Some(p) if !p.segs.is_empty() => {
                // 整数的坐标：一格百分之一点。
                let (w, h) = (p.size.0.max(0.01), p.size.1.max(0.01));
                let _ = write!(
                    out,
                    "<draw:enhanced-geometry svg:viewBox=\"0 0 {} {}\" draw:text-areas=\"0 0 {0} {1}\"",
                    (w * 100.0).round().max(1.0),
                    (h * 100.0).round().max(1.0)
                );
                mirror(f.flip, out);
                out.push_str(" draw:enhanced-path=\"");
                let c = |v: f64| (v * 100.0).round();
                for s in &p.segs {
                    let _ = match *s {
                        Seg::Move(x, y) => write!(out, "M {} {} ", c(x), c(y)),
                        Seg::Line(x, y) => write!(out, "L {} {} ", c(x), c(y)),
                        Seg::Quad(v) => {
                            write!(out, "Q {} {} {} {} ", c(v[0]), c(v[1]), c(v[2]), c(v[3]))
                        }
                        Seg::Curve(v) => write!(
                            out,
                            "C {} {} {} {} {} {} ",
                            c(v[0]),
                            c(v[1]),
                            c(v[2]),
                            c(v[3]),
                            c(v[4]),
                            c(v[5])
                        ),
                        Seg::Close => write!(out, "Z "),
                    };
                }
                if !p.closed() {
                    out.push_str("F ");
                }
                out.push_str("N\"/>");
            }
            _ => {
                out.push_str("<draw:enhanced-geometry draw:type=\"rectangle\"");
                out.push_str(" svg:viewBox=\"0 0 21600 21600\" draw:enhanced-path=\"M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N\"");
                mirror(f.flip, out);
                out.push_str("/>");
            }
        }
        out.push_str("</draw:custom-shape>");
    }

    fn edge(&mut self, e: Option<&Edge>, clear: f64, o: &mut String) {
        let Some(e) = e else {
            attr(o, "draw:stroke", "none");
            return;
        };
        if e.dash == Dash::Solid {
            attr(o, "draw:stroke", "solid");
        } else {
            let (n, long, gap) = match e.dash {
                Dash::Dots => ("Dots", 100, 100),
                _ => ("Dashes", 300, 300),
            };
            attr(o, "draw:stroke", "dash");
            attr(o, "draw:stroke-dash", n);
            if self.known.insert(n.into(), n.into()).is_none() {
                let _ = write!(
                    self.named,
                    "<draw:stroke-dash draw:name=\"{n}\" draw:style=\"rect\" draw:dots1=\"1\" draw:dots1-length=\"{long}%\" draw:distance=\"{gap}%\"/>"
                );
            }
        }
        attr(o, "svg:stroke-color", &format!("#{}", e.ink.hex()));
        attr(o, "svg:stroke-width", &pt(e.wide.max(0.1)));
        attr(o, "svg:stroke-opacity", &percent(e.ink.a * clear));
        attr(o, "draw:stroke-linejoin", "miter");
    }

    fn fill(&mut self, f: Option<&Fill>, clear: f64, o: &mut String) {
        match f {
            None => attr(o, "draw:fill", "none"),
            Some(Fill::Plain(c)) => {
                attr(o, "draw:fill", "solid");
                attr(o, "draw:fill-color", &format!("#{}", c.hex()));
                attr(o, "draw:opacity", &percent(c.a * clear));
            }
            Some(Fill::Ramp {
                round,
                angle,
                stops,
            }) => {
                let (Some(a), Some(z)) = (stops.first(), stops.last()) else {
                    attr(o, "draw:fill", "none");
                    return;
                };
                let n = self.next("ramp");
                let mut s = String::new();
                // 这里的圆形从外往里数。
                let list: Vec<(f64, Ink)> = if *round {
                    stops.iter().rev().map(|s| (1.0 - s.0, s.1)).collect()
                } else {
                    stops.clone()
                };
                for (at, c) in &list {
                    let _ = write!(
                        s,
                        "<loext:gradient-stop svg:offset=\"{at}\" loext:color-type=\"rgb\" loext:color-value=\"#{}\"/>",
                        c.hex()
                    );
                }
                let (a, z) = if *round { (z, a) } else { (a, z) };
                let kind = if *round { "radial" } else { "linear" };
                let _ = write!(
                    self.named,
                    "<draw:gradient draw:name=\"{n}\" draw:style=\"{kind}\" draw:start-color=\"#{}\" draw:end-color=\"#{}\" draw:angle=\"{}deg\" draw:border=\"0%\" draw:cx=\"50%\" draw:cy=\"50%\">{s}</draw:gradient>",
                    a.1.hex(),
                    z.1.hex(),
                    (90.0 - angle).rem_euclid(360.0)
                );
                attr(o, "draw:fill", "gradient");
                attr(o, "draw:fill-gradient-name", &n);
                let many = stops.len() as f64;
                let dim = stops.iter().map(|s| s.1.a).sum::<f64>() / many * clear;
                if dim < 1.0 {
                    attr(o, "draw:opacity", &percent(dim));
                }
            }
            Some(Fill::Picture { data, spread }) => {
                let key = format!("fill|{:p}", std::sync::Arc::as_ptr(data));
                let n = match self.known.get(&key) {
                    Some(n) => n.clone(),
                    None => {
                        let n = self.next("image");
                        let _ = write!(
                            self.named,
                            "<draw:fill-image draw:name=\"{n}\"><office:binary-data>"
                        );
                        let b = self.picture(data).to_owned();
                        self.named.push_str(&b);
                        self.named
                            .push_str("</office:binary-data></draw:fill-image>");
                        self.known.insert(key, n.clone());
                        n
                    }
                };
                attr(o, "draw:fill", "bitmap");
                attr(o, "draw:fill-image-name", &n);
                let how = match spread {
                    Spread::Natural => "no-repeat",
                    Spread::Stretch => "stretch",
                    Spread::Tile => "repeat",
                };
                attr(o, "style:repeat", how);
                if clear < 1.0 {
                    attr(o, "draw:opacity", &percent(clear));
                }
            }
        }
    }
}

fn mirror(flip: (bool, bool), o: &mut String) {
    for (yes, n) in [(flip.0, "horizontal"), (flip.1, "vertical")] {
        if yes {
            attr(o, &format!("draw:mirror-{n}"), "true");
        }
    }
}

/// 只能用一种颜色的地方。
pub fn plain(f: &Fill) -> Option<Ink> {
    match f {
        Fill::Plain(c) => Some(*c).filter(|c| c.a > 0.02).map(over_white),
        Fill::Ramp { stops, .. } => stops.first().map(|s| s.1),
        Fill::Picture { .. } => None,
    }
}

/// 半透明的底色，按白纸上看到的算。
pub fn over_white(c: Ink) -> Ink {
    Ink {
        rgb: c
            .rgb
            .map(|v| (f64::from(v) * c.a + 255.0 * (1.0 - c.a)).round() as u8),
        a: 1.0,
    }
}

/// 字的属性。
fn letters(l: &Look) -> String {
    let mut o = String::new();
    if let Some(s) = l.size.filter(|s| *s > 0.0) {
        attr(&mut o, "fo:font-size", &pt(s));
    }
    let named = l.font.as_deref().map(face);
    if let Some((f, ..)) = &named {
        for n in [
            "fo:font-family",
            "style:font-family-asian",
            "style:font-family-complex",
        ] {
            attr(&mut o, n, f);
        }
    }
    let (heavy, slant) = named.map_or((None, None), |n| (n.1, n.2));
    if let Some(b) = heavy.or(l.bold) {
        let b = if b { "bold" } else { "normal" };
        attr(&mut o, "fo:font-weight", b);
        attr(&mut o, "style:font-weight-asian", b);
    }
    if let Some(i) = slant.or(l.italic) {
        let i = if i { "italic" } else { "normal" };
        attr(&mut o, "fo:font-style", i);
        attr(&mut o, "style:font-style-asian", i);
    }
    if let Some(c) = l.ink {
        attr(&mut o, "fo:color", &format!("#{}", c.hex()));
        if c.a < 1.0 {
            attr(&mut o, "loext:opacity", &percent(c.a));
        }
    }
    if let Some(Some(c)) = l.back {
        attr(&mut o, "fo:background-color", &format!("#{}", c.hex()));
    }
    match l.under {
        Some(0) | None => attr(&mut o, "style:text-underline-style", "none"),
        Some(k) => {
            let style = if k == 3 { "wave" } else { "solid" };
            attr(&mut o, "style:text-underline-style", style);
            attr(&mut o, "style:text-underline-width", "auto");
            attr(&mut o, "style:text-underline-color", "font-color");
            if k == 2 {
                attr(&mut o, "style:text-underline-type", "double");
            }
        }
    }
    if let Some(k) = l.strike.filter(|k| *k > 0) {
        attr(&mut o, "style:text-line-through-style", "solid");
        let kind = if k > 1 { "double" } else { "single" };
        attr(&mut o, "style:text-line-through-type", kind);
    }
    match l.caps {
        Some(1) => attr(&mut o, "fo:text-transform", "uppercase"),
        Some(2) => attr(&mut o, "fo:font-variant", "small-caps"),
        Some(3) => attr(&mut o, "fo:text-transform", "capitalize"),
        _ => {}
    }
    let raise = l.raise.unwrap_or(0.0);
    match (l.script, l.size) {
        (Some(1), _) => attr(&mut o, "style:text-position", "33% 66%"),
        (Some(2), _) => attr(&mut o, "style:text-position", "-33% 66%"),
        (_, Some(s)) if raise.abs() > 0.05 && s > 0.0 => {
            let v = format!("{} 100%", percent((raise / s).clamp(-1.0, 1.0)));
            attr(&mut o, "style:text-position", &v);
        }
        _ => {}
    }
    if let Some(t) = l.track.filter(|t| t.abs() > 1e-4) {
        let v = t * l.size.unwrap_or(12.0);
        attr(&mut o, "fo:letter-spacing", &pt(v.clamp(-50.0, 200.0)));
    }
    o
}

/// 位置和大小；转过的，绕着中心转。
fn place(s: Spot, turn: f64) -> String {
    if turn.rem_euclid(360.0) == 0.0 {
        return format!(
            " svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"",
            pt(s.x),
            pt(s.y),
            pt(s.w),
            pt(s.h)
        );
    }
    let a = turn.to_radians();
    let (sin, cos) = a.sin_cos();
    let (hw, hh) = (s.w / 2.0, s.h / 2.0);
    format!(
        " svg:width=\"{}\" svg:height=\"{}\" draw:transform=\"rotate({}) translate({} {})\"",
        pt(s.w),
        pt(s.h),
        -a,
        pt(s.x + hw - (hw * cos - hh * sin)),
        pt(s.y + hh - (hw * sin + hh * cos))
    )
}

/// 图表也是一份小文档，数字写在它自己的表里。
fn chart(c: &Chart, (w, h): (f64, f64)) -> String {
    let class = match c.kind {
        Kind::Column | Kind::Bar => "bar",
        Kind::Line => "line",
        Kind::Area => "area",
        Kind::Pie => "circle",
        Kind::Ring => "ring",
        Kind::Radar => "radar",
    };
    let mut auto = String::from(
        "<style:style style:name=\"p\" style:family=\"chart\"><style:chart-properties",
    );
    if c.kind == Kind::Bar {
        attr(&mut auto, "chart:vertical", "true");
    }
    if c.stacked {
        attr(&mut auto, "chart:stacked", "true");
    }
    auto.push_str("/></style:style>");
    let mut body = String::new();
    let far = |i: usize| {
        // 第几列的字母。
        let (mut n, mut s) = (i, String::new());
        loop {
            s.insert(0, char::from(b'A' + (n % 26) as u8));
            if n < 26 {
                return s;
            }
            n = n / 26 - 1;
        }
    };
    let last = c.groups.len().max(1) + 1;
    for (i, (_, _, ink)) in c.series.iter().enumerate() {
        let n = far(i + 1);
        if let Some(k) = ink {
            let _ = write!(
                auto,
                "<style:style style:name=\"s{i}\" style:family=\"chart\"><style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"#{0}\" draw:stroke=\"solid\" svg:stroke-color=\"#{0}\"/></style:style>",
                k.hex()
            );
        }
        let _ = write!(
            body,
            "<chart:series{} chart:values-cell-range-address=\"local-table.{n}2:{n}{last}\" chart:label-cell-address=\"local-table.{n}1\" chart:class=\"chart:{class}\"/>",
            if ink.is_some() {
                format!(" chart:style-name=\"s{i}\"")
            } else {
                String::new()
            }
        );
    }
    let mut data = String::from(
        "<table:table table:name=\"local-table\"><table:table-header-rows><table:table-row><table:table-cell><text:p/></table:table-cell>",
    );
    for s in &c.series {
        let _ = write!(
            data,
            "<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>",
            escape(&s.0)
        );
    }
    data.push_str("</table:table-row></table:table-header-rows><table:table-rows>");
    for (r, g) in c.groups.iter().enumerate() {
        let _ = write!(
            data,
            "<table:table-row><table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>",
            escape(g)
        );
        for s in &c.series {
            match s.1.get(r).copied().flatten() {
                Some(v) => {
                    let _ = write!(
                        data,
                        "<table:table-cell office:value-type=\"float\" office:value=\"{v}\"><text:p>{v}</text:p></table:table-cell>"
                    );
                }
                None => data.push_str("<table:table-cell><text:p/></table:table-cell>"),
            }
        }
        data.push_str("</table:table-row>");
    }
    data.push_str("</table:table-rows></table:table>");
    let title = c
        .title
        .as_ref()
        .map(|t| format!("<chart:title><text:p>{}</text:p></chart:title>", escape(t)));
    let legend = if c.legend {
        "<chart:legend chart:legend-position=\"bottom\"/>"
    } else {
        ""
    };
    format!(
        "<office:document office:mimetype=\"application/vnd.oasis.opendocument.chart\"><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:chart><chart:chart svg:width=\"{}\" svg:height=\"{}\" chart:class=\"chart:{class}\">{}{legend}<chart:plot-area chart:style-name=\"p\" chart:data-source-has-labels=\"both\" table:cell-range-address=\"local-table.A1:{}{last}\"><chart:axis chart:dimension=\"x\" chart:name=\"primary-x\"><chart:categories table:cell-range-address=\"local-table.A2:A{last}\"/></chart:axis><chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"><chart:grid chart:class=\"major\"/></chart:axis>{body}</chart:plot-area>{data}</chart:chart></office:chart></office:body></office:document>",
        pt(w),
        pt(h),
        title.unwrap_or_default(),
        far(c.series.len()),
    )
}
