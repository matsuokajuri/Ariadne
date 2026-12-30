//! Mathematica 笔记本（`.nb`、`.cdf`）：整个文件是一个表达式。标题、正文、代码和存着的
//! 结果照样排成笔记本；式子用 MathML，图照里面的线条、多边形重新画。什么都不运行。

mod boxes;
mod chars;
mod expr;
mod pack;
mod plot;
mod space;

use std::sync::Arc;

use specular_core::Source;
use specular_decode::notebook::{Cell, Notebook, Output, render};
use specular_decode::text_dec::{Page, open_page};
use specular_decode::{Format, Result, Session};
use specular_textdoc::TextFile;
use specular_textdoc::markdown::Formulas;

use self::boxes::{CODE, TEXT, linear};
use self::expr::{Ex, option, rule};
use crate::markdown;
use crate::office::xml::escape;

/// 是笔记本，不是别的叫 `.nb` 的。
pub fn is(b: &[u8]) -> bool {
    let head = &b[..b.len().min(4096)];
    let has = |w: &[u8]| memchr::memmem::find(head, w).is_some();
    has(b"Notebook[{") || has(b"Content-type: application/") && has(b"athematica")
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let text = String::from_utf8_lossy(source.bytes());
    // 前后都有注释，还有一段缓存的位置；正文从 `Notebook[` 开始。
    let from = text
        .find("\nNotebook[")
        .map_or_else(|| text.find("Notebook["), |i| Some(i + 1))?;
    let Some(book) = expr::parse(&text[from..]) else {
        return Some(Err(crate::broken()));
    };
    let mut book = match book {
        e if e.is("Notebook") => Book::read(&e),
        _ => return Some(Err(crate::broken())),
    };
    if book.cells.is_empty() {
        book.cells.push(cell("markdown", String::new()));
    }
    let codes = book.cells.iter().filter(|c| c.kind == "code");
    let codes: Vec<&str> = codes.map(|c| c.source.as_str()).collect();
    let code = Arc::new(codes.join("\n\n").into_bytes());
    let nb = Notebook {
        language: Some("mathematica".into()),
        bare: !book.numbered,
        cells: book.cells,
        ..Notebook::default()
    };
    let lost = book.lost;
    let name = source.path().file_name()?.to_string_lossy().into_owned();
    let page = |how| {
        let r = render(&nb, &name, how);
        Page {
            doc: r.doc,
            not_shown: r.missing + r.not_shown + lost,
            formulas: r.formulas,
            unset_formulas: r.unset_formulas,
        }
    };
    if let Some(s) = markdown::set(page(Formulas::MathMl), source, Format::Markdown) {
        return Some(Ok(s));
    }
    let file = TextFile::open(code, false, &|| false).ok()?;
    let own = page(Formulas::Source);
    Some(open_page(Arc::clone(source), file, &own, "Mathematica"))
}

fn cell(kind: &str, source: String) -> Cell {
    Cell {
        kind: kind.to_owned(),
        source,
        count: None,
        outputs: Vec::new(),
    }
}

#[derive(Default)]
struct Book {
    cells: Vec<Cell>,
    /// 有编了号的输入。
    numbered: bool,
    /// 画不出来的图、控件。
    lost: usize,
    /// 编号的条目数到几了。
    items: [usize; 3],
}

impl Book {
    fn read(e: &Ex) -> Book {
        let mut book = Book::default();
        if let Some(Ex::List(all)) = e.args().first() {
            all.iter().for_each(|c| book.cell(c, 0));
        }
        book
    }

    fn cell(&mut self, e: &Ex, deep: usize) {
        if deep > 60 {
            return;
        }
        let a = e.args();
        // 一组单元格。
        if let Some(group) = a.first().filter(|g| g.is("CellGroupData")) {
            if let Some(Ex::List(all)) = group.args().first() {
                all.iter().for_each(|c| self.cell(c, deep + 1));
            }
            return;
        }
        let Some(what) = a.first().filter(|_| e.is("Cell")) else {
            return;
        };
        let style = a.get(1).and_then(Ex::str).unwrap_or("Text");
        if !matches!(
            style,
            "ItemNumbered" | "SubitemNumbered" | "SubsubitemNumbered"
        ) && !style.ends_with("Paragraph")
        {
            self.items = [0; 3];
        }
        // 旧文件里存着一份 PostScript 的图：同一格里已经有图形了。
        let what = match what {
            Ex::Call(n, a) if &**n == "GraphicsData" => {
                self.lost += usize::from(!a.is_empty());
                return;
            }
            w => w,
        };
        let label = option(a, "CellLabel").and_then(Ex::str);
        let count = label.and_then(|l| l.split_once('[')?.1.split_once(']')?.0.parse().ok());
        let own = |tag: &str, s: &str| format!("<{tag}>{s}</{tag}>");
        match style {
            "Input"
            | "Code"
            | "InitializationCell"
            | "ExternalLanguage"
            | "NaturalLanguageInput"
            | "WolframAlphaShort"
            | "WolframAlphaLong" => {
                let s = match what {
                    Ex::Str(s) => chars::plain(s),
                    e => linear(e, &CODE),
                };
                self.numbered |= count.is_some();
                let mut made = cell("code", s.trim_matches('\n').to_owned());
                made.count = count;
                // 输入里贴着的图。
                if boxes::has_picture(what) {
                    let html = boxes::html(what, &mut self.lost, 0);
                    made.outputs.push(data("text/html", html, None));
                }
                self.cells.push(made);
            }
            "Output" | "Print" | "Echo" | "EchoBefore" | "EchoAfter" | "Message" | "MSG"
            | "Graphics" | "PrintUsage" | "PrintTemporary" => {
                let made = self.result(what, style, count);
                match self.cells.last_mut().filter(|c| c.kind == "code") {
                    Some(last) => last.outputs.extend(made),
                    // 没有输入的结果。
                    None => {
                        let mut own = cell("code", String::new());
                        own.outputs.extend(made);
                        self.cells.push(own);
                    }
                }
            }
            "PageBreak" => {}
            "Program" | "Verbatim" => {
                let s = self.words(what);
                self.html(own("pre", &s.replace("<br/>", "\n")));
            }
            "Title"
            | "Chapter"
            | "Subchapter"
            | "Section"
            | "Subsection"
            | "Subsubsection"
            | "Subsubsubsection"
            | "TitleSlide"
            | "Subsubsubsubsection" => {
                let tag = match style {
                    "Title" | "Chapter" | "TitleSlide" => "h1",
                    "Section" | "Subchapter" => "h2",
                    "Subsection" => "h3",
                    "Subsubsection" => "h4",
                    _ => "h5",
                };
                let s = self.words(what);
                self.html(own(tag, &s));
            }
            "Subtitle" | "Subsubtitle" | "Author" | "Affiliation" => {
                let s = self.words(what);
                let tag = if style == "Subtitle" { "big" } else { "i" };
                self.html(own("p", &own(tag, &s)));
            }
            "DisplayFormula" | "DisplayFormulaNumbered" | "NumberedEquation" => {
                self.html(boxes::formula(what, true));
            }
            "Item" | "Subitem" | "Subsubitem" | "ItemNumbered" | "SubitemNumbered"
            | "SubsubitemNumbered" => {
                let s = self.words(what);
                let level = match style {
                    s if s.starts_with("Item") => 0,
                    s if s.starts_with("Subitem") => 1,
                    _ => 2,
                };
                let mut list = match style.ends_with("Numbered") {
                    true => {
                        self.items[level] += 1;
                        self.items[level + 1..].fill(0);
                        format!("<ol start=\"{}\"><li>{s}</li></ol>", self.items[level])
                    }
                    false => format!("<ul><li>{s}</li></ul>"),
                };
                for _ in 0..level {
                    list = own("blockquote", &list);
                }
                self.html(list);
            }
            "Quote" | "ItemParagraph" | "SubitemParagraph" => {
                let s = self.words(what);
                self.html(own("blockquote", &s));
            }
            _ => {
                let s = self.words(what);
                if !s.trim().is_empty() {
                    self.html(own("p", &s));
                }
            }
        }
    }

    fn html(&mut self, s: String) {
        // 空行会把一段 HTML 断开。
        self.cells
            .push(cell("markdown", s.replace("\n\n", "\n\u{200b}\n")));
    }

    /// 存着的一份结果。
    fn result(&mut self, what: &Ex, style: &str, count: Option<i64>) -> Option<Output> {
        if matches!(style, "Message" | "MSG") {
            return Some(Output::Stream {
                name: "stderr".into(),
                text: linear(what, &TEXT),
            });
        }
        let e = boxes::shown(what);
        if matches!(e.name(), "GraphicsBox" | "Graphics3DBox") {
            let made = boxes::picture(&e, &mut self.lost);
            return Some(match made {
                Some(svg) => data("image/svg+xml", svg, count),
                None => Output::Other(e.name().trim_end_matches("Box").to_owned()),
            });
        }
        if e.is("DynamicBox") || controls(&e, 0) {
            return Some(Output::Other("Dynamic".into()));
        }
        if boxes::is_flat(&e) {
            let s = linear(&e, &TEXT);
            return Some(match count {
                Some(_) => data("text/plain", s, count),
                None => Output::Stream {
                    name: "stdout".into(),
                    text: s,
                },
            });
        }
        let html = match boxes::has_picture(&e) || e.is("GridBox") {
            true => boxes::html(&e, &mut self.lost, 0),
            false => boxes::formula(&e, false),
        };
        Some(data("text/html", format!("<div>{html}</div>"), count))
    }

    /// 正文：字、样式、链接、夹在里面的式子。
    fn words(&mut self, e: &Ex) -> String {
        let mut out = String::new();
        self.inline(e, &mut out, 0);
        out
    }

    fn inline(&mut self, e: &Ex, out: &mut String, deep: usize) {
        if deep > 60 {
            return;
        }
        let a = e.args();
        match e {
            Ex::Str(s) => *out += &escape(&chars::plain(s)).replace('\n', "<br/>"),
            Ex::List(all) => all.iter().for_each(|k| self.inline(k, out, deep + 1)),
            Ex::Call(name, _) => match &**name {
                "TextData" => a.iter().for_each(|k| self.inline(k, out, deep + 1)),
                "StyleBox" => {
                    let set = |k: &str| option(a, k).and_then(Ex::str).unwrap_or_default();
                    let named = a.get(1).and_then(Ex::str).unwrap_or_default();
                    let lines = option(a, "FontVariations")
                        .map(Ex::args)
                        .unwrap_or_default();
                    let on = |k: &str| {
                        lines
                            .iter()
                            .filter_map(rule)
                            .any(|(n, v)| n.str() == Some(k) && !matches!(v.name(), "False"))
                    };
                    let mut tags = Vec::new();
                    if set("FontWeight") == "Bold" || named == "TB" {
                        tags.push("b");
                    }
                    if set("FontSlant") == "Italic" || matches!(named, "TI" | "Emphasis") {
                        tags.push("i");
                    }
                    if on("Underline") {
                        tags.push("u");
                    }
                    if on("StrikeThrough") {
                        tags.push("s");
                    }
                    if matches!(named, "Input" | "Code" | "InlineCode" | "MR" | "Program") {
                        tags.push("code");
                    }
                    let color = plot::color_of(a);
                    if let Some(c) = &color {
                        *out += &format!("<font color=\"{c}\">");
                    }
                    tags.iter().for_each(|t| *out += &format!("<{t}>"));
                    if let Some(k) = a.first() {
                        self.inline(k, out, deep + 1);
                    }
                    tags.iter().rev().for_each(|t| *out += &format!("</{t}>"));
                    if color.is_some() {
                        *out += "</font>";
                    }
                }
                "ButtonBox" => {
                    let to = option(a, "ButtonData").and_then(address);
                    if let Some(to) = &to {
                        *out += &format!("<a href=\"{}\">", escape(to));
                    }
                    if let Some(k) = a.first() {
                        self.inline(k, out, deep + 1);
                    }
                    if to.is_some() {
                        *out += "</a>";
                    }
                }
                "TemplateBox" if option(a, "DisplayFunction").is_none() => {
                    let args = a.first().map(Ex::args).unwrap_or_default();
                    let tag = a.get(1).and_then(Ex::str).unwrap_or_default();
                    match args
                        .get(1)
                        .filter(|_| tag.contains("Hyperlink"))
                        .and_then(address)
                    {
                        Some(to) => {
                            let s = linear(&args[0], &TEXT);
                            *out += &format!("<a href=\"{}\">{}</a>", escape(&to), escape(&s));
                        }
                        None => *out += &boxes::html(e, &mut self.lost, 0),
                    }
                }
                // 夹在字里的单元格。
                "Cell" => match a.first() {
                    Some(k @ Ex::Str(_)) => self.inline(k, out, deep + 1),
                    Some(k) if k.is("TextData") => self.inline(k, out, deep + 1),
                    Some(k) => *out += &boxes::html(k, &mut self.lost, 0),
                    None => {}
                },
                "FormBox" | "TagBox" | "InterpretationBox"
                    if a.first().is_some_and(|k| matches!(k, Ex::Str(_))) =>
                {
                    self.inline(&a[0], out, deep + 1);
                }
                _ => *out += &boxes::html(e, &mut self.lost, 0),
            },
            _ => {}
        }
    }
}

fn data(kind: &str, s: String, count: Option<i64>) -> Output {
    Output::Data {
        count,
        bundle: vec![(kind.to_owned(), s)],
    }
}

/// 链接去哪里：`URL["…"]` 在列表里或者单独一个。
fn address(e: &Ex) -> Option<String> {
    if e.is("URL") {
        return e.args().first()?.str().map(str::to_owned);
    }
    match e {
        Ex::List(l) => l.iter().find_map(address),
        Ex::Str(s) if s.starts_with("http") => Some(s.trim_matches('"').to_owned()),
        _ => None,
    }
}

/// 能动的控件（`Manipulate` 一类）：要运行才看得到。
fn controls(e: &Ex, deep: usize) -> bool {
    if deep > 12 || boxes::has_picture(e) {
        return false;
    }
    let e = boxes::shown(e);
    e.is("DynamicBox") || matches!(&*e, Ex::Call(n, _) if n.ends_with("ManipulateBoxes")) || {
        let kids = e.args();
        !kids.is_empty() && kids.len() < 8 && kids.iter().any(|k| controls(k, deep + 1))
    }
}

#[cfg(test)]
mod tests;
