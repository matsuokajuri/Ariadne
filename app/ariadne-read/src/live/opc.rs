//! `.mlx`：`matlab/document.xml` 是正文，`matlab/output.xml` 是运行结果。

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value};
use specular_decode::notebook::{Cell, Output};

use super::{cell, output};
use crate::office::web_kind;
use crate::office::xml::{El, Package, Rels, parse};

pub fn read(b: &[u8]) -> Option<Vec<Cell>> {
    let pkg = Package::open(b.to_vec())?;
    let text = pkg.text("matlab/document.xml")?;
    // 新版本才有的写法另有一份给老版本看的，注明了要哪个版本；都看新的。
    let doc = parse(&newest(&text))?;
    let mut book = Book {
        pkg: &pkg,
        rels: pkg.rels("matlab/document.xml"),
        cells: Vec::new(),
        words: cell("markdown", String::new()),
        code: Vec::new(),
        blocks: Vec::new(),
        lines: 0,
    };
    for e in &doc.kid("body")?.kids {
        book.piece(e);
    }
    book.end_code();
    book.end_words();
    let Book {
        mut cells, blocks, ..
    } = book;
    if let Some(out) = pkg.xml("matlab/output.xml") {
        place(&out, &mut cells, &blocks);
    }
    Some(cells)
}

/// `Requires="R2018b"` 换成什么都不要求。
fn newest(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("Requires=\"") {
        let (head, tail) = rest.split_at(at + 10);
        out.push_str(head);
        rest = &tail[tail.find('"').unwrap_or(tail.len())..];
    }
    out + rest
}

struct Book<'a> {
    pkg: &'a Package,
    rels: Rels,
    cells: Vec<Cell>,
    words: Cell,
    code: Vec<String>,
    /// 每一格代码：是第几格，到第几行代码为止。
    blocks: Vec<(usize, usize)>,
    lines: usize,
}

impl Book<'_> {
    fn piece(&mut self, e: &El) {
        match &*e.name {
            "p" => self.paragraph(e),
            "tbl" => {
                self.end_code();
                let mut out = String::from("\n");
                for (i, r) in e.all("tr").enumerate() {
                    let cells = r.all("tc").map(|c| {
                        let all: Vec<String> = c.all("p").map(|p| self.runs(p)).collect();
                        all.join("<br>").replace('\n', "<br>")
                    });
                    let cells: Vec<String> = cells.collect();
                    out.push_str(&format!("| {} |\n", cells.join(" | ")));
                    if i == 0 {
                        out.push_str(&format!("|{}\n", " --- |".repeat(cells.len())));
                    }
                }
                self.words.source.push_str(&out);
                self.words.source.push('\n');
            }
            // 交互控件、任务外面的一层。
            _ => e.kids.iter().for_each(|k| self.piece(k)),
        }
    }

    fn paragraph(&mut self, p: &El) {
        let own = p.kid("pPr");
        let style = own.and_then(|o| o.val("pStyle")).unwrap_or("text");
        if style == "code" {
            self.end_words();
            let text = codes(p);
            self.lines += text.matches('\n').count() + 1;
            self.code.push(text);
            return;
        }
        self.end_code();
        if own.is_some_and(|o| o.kid("sectPr").is_some()) {
            self.words.source.push_str("\n***\n\n");
            return;
        }
        if style == "CodeExampleLine" || style.starts_with("CodeExample") {
            // 几行连着的是一段。
            let s = &mut self.words.source;
            if s.ends_with("\n```\n") && s.contains("```matlab\n") {
                s.truncate(s.len() - 4);
            } else {
                s.push_str("\n```matlab\n");
            }
            s.push_str(&codes(p));
            s.push_str("\n```\n");
            return;
        }
        let words = self.runs(p);
        if words.trim().is_empty() {
            return;
        }
        let words = words.trim().replace('\n', "  \n");
        let s = &mut self.words.source;
        if style == "ListParagraph" {
            let num = own.and_then(|o| o.kid("numPr"));
            let depth = num.and_then(|n| n.val_num("ilvl")).unwrap_or(0.0);
            let mark = match num.and_then(|n| n.val("numId")) {
                Some("1") | None => "-  ",
                _ => "1. ",
            };
            let pad = "   ".repeat(depth.clamp(0.0, 8.0) as usize);
            s.push_str(&format!("{pad}{mark}{words}\n"));
            return;
        }
        let level = match style {
            "title" => 1,
            "heading" => 2,
            _ => style
                .strip_prefix("heading")
                .and_then(|n| n.parse::<usize>().ok())
                .map_or(0, |n| (n + 1).min(6)),
        };
        let line = match level {
            0 => words,
            n => format!("{} {words}", "#".repeat(n)),
        };
        let side = own.and_then(|o| o.val("jc"));
        s.push_str(&match side {
            Some(a @ ("center" | "right")) => {
                format!("\n<div align=\"{a}\">\n\n{line}\n\n</div>\n\n")
            }
            _ => format!("\n{line}\n\n"),
        });
    }

    /// 一段里的文字、公式、图片，写成 Markdown。
    fn runs(&mut self, p: &El) -> String {
        let mut out = String::new();
        for k in &p.kids {
            match &*k.name {
                "r" => {
                    let words = escaped(&said(k));
                    if words.trim().is_empty() {
                        out.push_str(&words);
                        continue;
                    }
                    let own = k.kid("rPr");
                    let on = |n: &str| own.is_some_and(|o| o.on(n) == Some(true));
                    let font = own.and_then(|o| o.kid("rFonts")).and_then(|f| f.at("cs"));
                    let mut words = words;
                    let tags = [
                        (font.is_some_and(|f| f != "ansi"), "code"),
                        (on("b"), "b"),
                        (on("i"), "i"),
                        (own.is_some_and(|o| o.kid("u").is_some()), "u"),
                    ];
                    for (_, tag) in tags.iter().filter(|t| t.0) {
                        words = format!("<{tag}>{words}</{tag}>");
                    }
                    out.push_str(&words);
                }
                "customXml" => self.special(k, &mut out),
                "hyperlink" => {
                    let words = self.runs(k);
                    let to = k.at("r:id").and_then(|id| self.rels.link(id));
                    let to = to.or_else(|| k.at("docLocation").map(str::to_owned));
                    match to.filter(|t| !t.contains(['<', '>', '\n'])) {
                        Some(to) => out.push_str(&format!("[{words}](<{to}>)")),
                        None => out.push_str(&words),
                    }
                }
                "pPr" => {}
                _ => out.push_str(&self.runs(k)),
            }
        }
        out
    }

    fn special(&mut self, e: &El, out: &mut String) {
        let own = e.kid("customXmlPr");
        let at = |n: &str| {
            let mut all = own?.all("attr");
            all.find(|a| a.at("name") == Some(n))?.at("val")
        };
        match e.at("element") {
            Some("equation") => {
                let tex: String = e.all("r").map(said).collect();
                let tex = tex.trim();
                if tex.is_empty() {
                    // 只有 MathML 的那一份。
                    let part = at("relationshipId").and_then(|id| self.rels.target(id));
                    out.push_str(&part.and_then(|p| self.pkg.text(p)).unwrap_or_default());
                } else if at("displayStyle") == Some("true") {
                    out.push_str(&format!("\n\n$$\n{tex}\n$$\n\n"));
                } else {
                    out.push_str(&format!("${tex}$"));
                }
            }
            Some("image") => {
                let part = at("relationshipId").and_then(|id| self.rels.target(id));
                let name = format!("p{}", self.words.outputs.len());
                let alt = escaped(at("altText").unwrap_or(""));
                out.push_str(&format!("![{alt}](attachment:{name})"));
                if let Some(b) = part.and_then(|p| self.pkg.read(p)) {
                    let kind = web_kind(&b).unwrap_or("image/png");
                    self.words.outputs.push(Output::Data {
                        count: None,
                        bundle: vec![(
                            format!("attachment:{name}"),
                            format!("{kind};{}", STANDARD.encode(&b)),
                        )],
                    });
                }
            }
            _ => out.push_str(&self.runs(e)),
        }
    }

    fn end_code(&mut self) {
        let code = std::mem::take(&mut self.code).join("\n");
        if !code.trim().is_empty() {
            self.blocks.push((self.cells.len(), self.lines));
            self.cells.push(cell("code", code));
        }
    }

    fn end_words(&mut self) {
        let words = std::mem::replace(&mut self.words, cell("markdown", String::new()));
        if !words.source.trim().is_empty() {
            self.cells.push(words);
        }
    }
}

/// 一截里的文字和换行。
fn said(r: &El) -> String {
    let mut out = String::new();
    for k in &r.kids {
        match &*k.name {
            "t" => out.push_str(&k.words()),
            "tab" => out.push('\t'),
            "br" | "cr" => out.push('\n'),
            _ => {}
        }
    }
    out
}

/// 代码：不管外面套着什么，只要文字。
fn codes(p: &El) -> String {
    let mut out = String::new();
    for k in &p.kids {
        match &*k.name {
            "r" => out.push_str(&said(k)),
            "pPr" | "customXmlPr" | "sdtPr" => {}
            _ => out.push_str(&codes(k)),
        }
    }
    out
}

/// 照字面写的一段 Markdown。
fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        let start = i == 0 && "-+=".contains(c);
        // `1.` 开头的会变成列表。
        let point = c == '.' && i > 0 && s[..i].bytes().all(|b| b.is_ascii_digit());
        if start || point || "\\`*_[]<>#$~|&!".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// 结果放到它那段代码的下面。
fn place(root: &El, cells: &mut [Cell], blocks: &[(usize, usize)]) {
    let Some(last) = blocks.last() else {
        return;
    };
    let regions = root.kid("regionArray");
    let first = regions.and_then(|r| r.find("startLine")).map(|e| e.words());
    // 行号从 0 还是从 1 数起，看第一段代码从哪一行开始。
    let base = usize::from(first.is_some_and(|f| f.trim() == "1"));
    let outputs = root.kid("outputArray").into_iter();
    for o in outputs.flat_map(|a| a.all("element")) {
        let kind = o.kid("type").map(|t| t.words()).unwrap_or_default();
        let data = o.kid("outputData").map_or(Value::Null, json);
        let line = o.kid("lineNumbers").and_then(|l| {
            let all = l
                .all("element")
                .filter_map(|n| n.words().trim().parse::<usize>().ok());
            all.max()
        });
        let line = line.map_or(usize::MAX, |n| n.saturating_sub(base));
        let block = blocks.iter().find(|b| line < b.1).unwrap_or(last);
        cells[block.0].outputs.push(output(kind.trim(), &data));
    }
}

/// `type="array"` 的是一列，别的有子元素的按名字放，剩下的是文字。
fn json(e: &El) -> Value {
    let kids = || e.kids.iter().filter(|k| !k.name.is_empty());
    if e.at("type") == Some("array") {
        return Value::Array(kids().map(json).collect());
    }
    if kids().next().is_none() {
        return Value::String(e.words());
    }
    let mut all = Map::new();
    for k in kids() {
        all.insert(k.name.to_string(), json(k));
    }
    Value::Object(all)
}
