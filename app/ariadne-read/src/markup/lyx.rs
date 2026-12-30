//! LyX 的文档：一行一个记号，段落、插入的东西一层套一层。

use std::fmt::Write;

use specular_textdoc::markdown::anchor;

use super::{DEEPEST, Desk};
use crate::office::xml::{escape, parse};

/// 图表的说明文字在这两个字之间。
const OPEN: char = '\u{e000}';
const CLOSE: char = '\u{e001}';

pub fn write(text: &str, desk: &mut Desk) -> String {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    let find = |mark: &str| lines.iter().position(|l| l.trim() == mark);
    let from = find("\\begin_body").map_or(0, |i| i + 1);
    let head = &lines[..from];
    let mut l = Lyx {
        desk,
        lines: &lines,
        at: from,
        deep: 0,
        notes: Vec::new(),
        books: Vec::new(),
        counts: [0; 7],
        back: false,
        figures: [0; 3],
        numbered: number(head, "\\secnumdepth").unwrap_or(3),
        class: value(head, "\\textclass").unwrap_or("").to_owned(),
    };
    let mut out = String::new();
    // 文档自己定义的公式写法，后面的公式要用；只登记，不显示。
    l.preamble(head);
    l.blocks(&mut out);
    l.footnotes(&mut out);
    out.replace([OPEN, CLOSE], "")
}

fn value<'t>(lines: &[&'t str], key: &str) -> Option<&'t str> {
    let own = |l: &&'t str| l.strip_prefix(key)?.strip_prefix(' ').map(str::trim);
    lines.iter().find_map(own)
}

fn number(lines: &[&str], key: &str) -> Option<i32> {
    value(lines, key)?.parse().ok()
}

struct Lyx<'a, 't, 'd> {
    desk: &'a mut Desk<'d>,
    lines: &'a [&'t str],
    at: usize,
    deep: usize,
    /// 排好的脚注。
    notes: Vec<String>,
    /// 文献的记号，照出现的次序编号。
    books: Vec<String>,
    counts: [u32; 7],
    /// 附录：章节改用字母。
    back: bool,
    /// 图、表、算法各编到几号。
    figures: [u32; 3],
    numbered: i32,
    class: String,
}

/// 一段里此刻的字样；写的时候照次序开、倒着关。
#[derive(Clone, Default, PartialEq)]
pub(super) struct Look {
    pub bold: bool,
    pub slant: bool,
    pub mono: bool,
    pub small: bool,
    pub under: bool,
    pub strike: bool,
    /// 颜色的名字，或者 `#rrggbb`。
    pub color: String,
}

impl Look {
    fn set(&mut self, line: &str) -> bool {
        let (key, v) = line.split_once(' ').unwrap_or((line, ""));
        let v = v.trim();
        match key {
            "\\series" => self.bold = matches!(v, "bold" | "medium_bold"),
            "\\shape" => {
                self.slant = matches!(v, "italic" | "slanted");
                self.small = v == "smallcaps";
            }
            "\\emph" => self.slant = v == "on",
            "\\noun" => self.small = v == "on",
            "\\family" => self.mono = v == "typewriter",
            "\\bar" => self.under = v == "under",
            "\\uuline" | "\\uwave" => self.under = v == "on",
            "\\strikeout" | "\\xout" => self.strike = v == "on",
            "\\color" => v.clone_into(&mut self.color),
            // 语言、大小不影响读。
            "\\lang" | "\\size" => {}
            _ => return false,
        }
        true
    }

    pub fn write(&self, words: &str, out: &mut String) {
        if words.is_empty() {
            return;
        }
        let color = Some(&*self.color).filter(|c| {
            !matches!(*c, "" | "none" | "inherit" | "default")
                && c.trim_start_matches('#')
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric())
        });
        let mut ends = Vec::new();
        let mut open = |on: bool, tag: &str, attrs: &str| {
            if on {
                let _ = write!(out, "<{tag}{attrs}>");
                ends.push(format!("</{tag}>"));
            }
        };
        open(self.bold, "strong", "");
        open(self.slant, "em", "");
        open(self.mono, "code", "");
        open(self.under, "u", "");
        open(self.strike, "del", "");
        open(self.small, "span", " style=\"font-variant:small-caps\"");
        let ink = color.map(|c| format!(" style=\"color:{c}\""));
        open(ink.is_some(), "span", ink.as_deref().unwrap_or(""));
        out.push_str(words);
        for e in ends.iter().rev() {
            out.push_str(e);
        }
    }
}

/// 标题是第几级。
fn level(name: &str) -> Option<(usize, bool)> {
    let bare = name.strip_suffix('*').unwrap_or(name);
    let n = match bare {
        "Part" => 1,
        "Chapter" | "Addchap" => 2,
        "Section" | "Addsec" => 3,
        "Subsection" => 4,
        "Subsubsection" => 5,
        "Paragraph" => 6,
        "Subparagraph" => 6,
        _ => return None,
    };
    Some((n, bare == name && !bare.starts_with("Add")))
}

impl<'t> Lyx<'_, 't, '_> {
    fn line(&self) -> Option<&'t str> {
        self.lines.get(self.at).copied()
    }

    /// 文档开头给 LaTeX 的说明里，公式用的命令。
    fn preamble(&mut self, head: &[&str]) {
        let from = head.iter().position(|l| *l == "\\begin_preamble");
        let to = head.iter().position(|l| *l == "\\end_preamble");
        let (Some(from), Some(to)) = (from, to) else {
            return;
        };
        for l in head.get(from + 1..to).unwrap_or(&[]) {
            let l = l.trim();
            let known = [
                "\\newcommand",
                "\\renewcommand",
                "\\def",
                "\\DeclareMathOperator",
            ];
            // 写在一行里、括号成对的才认。
            let paired = l.matches('{').count() == l.matches('}').count();
            if paired && known.iter().any(|k| l.starts_with(k)) {
                self.desk.w.formula(l, false, &mut String::new());
            }
        }
    }

    /// 到收尾的地方为止的一段段。列表里相邻的几项合成一个。
    fn blocks(&mut self, out: &mut String) {
        // 开着的列表：记号、收尾。
        let mut list: Option<(&str, &str)> = None;
        let mut code: Option<String> = None;
        while let Some(line) = self.line() {
            let line = line.trim_end();
            if matches!(line, "\\end_inset" | "\\end_deeper" | "\\end_body") {
                break;
            }
            self.at += 1;
            if line == "\\begin_deeper" {
                // 归前一项管的：放进那一项里面。
                let mut inner = String::new();
                self.deeper(&mut inner);
                match (list.is_some(), out.rfind("</")) {
                    (true, Some(i)) => out.insert_str(i, &inner),
                    _ => out.push_str(&format!("<blockquote>{inner}</blockquote>\n")),
                }
                continue;
            }
            if line == "\\start_of_appendix" {
                self.back = true;
                self.counts = [0; 7];
                continue;
            }
            let Some(name) = line.strip_prefix("\\begin_layout") else {
                continue;
            };
            let name = name.trim().to_owned();
            let kind = match &*name {
                "Itemize" => Some(("ul", "li")),
                "Enumerate" => Some(("ol", "li")),
                "Description" | "Labeling" | "List" | "Bibliography" => Some(("dl", "dd")),
                _ => None,
            };
            if list.map(|l| l.0) != kind.map(|k| k.0) {
                if let Some(l) = list {
                    let _ = writeln!(out, "</{}>", l.0);
                }
                if let Some(k) = kind {
                    let _ = writeln!(out, "<{}>", k.0);
                }
                list = kind;
            }
            let mut p = self.para(&name);
            if name == "LyX-Code" || name == "Verbatim" {
                // 相邻的几行是同一段代码。
                let all = code.get_or_insert_default();
                all.push_str(&specular_epub::unescape(
                    &crate::office::records::access::untagged(&p.words),
                ));
                all.push('\n');
                continue;
            }
            if let Some(c) = code.take() {
                self.desk.w.code("", c.trim_end(), out);
            }
            if let Some((_, tag)) = kind {
                match &*name {
                    "Bibliography" => {
                        let _ = writeln!(out, "<dd>{}</dd>", p.words);
                    }
                    _ if tag == "dd" => {
                        let (word, rest) = split(&p.words);
                        let _ = writeln!(out, "<dt>{word}</dt><dd>{rest}</dd>");
                    }
                    _ => {
                        let _ = writeln!(out, "<li>{}</li>", p.words);
                    }
                }
                continue;
            }
            if let Some((n, counted)) = level(&name) {
                let lead = self.count(n, counted);
                let n = match (self.class.contains("book") || self.class.contains("rep"), n) {
                    (true, n) => n.min(6),
                    // 文章没有“章”。
                    (false, 1) => 1,
                    (false, n) => n - 1,
                };
                let _ = writeln!(out, "<h{n}>{lead}{}</h{n}>", p.words);
                continue;
            }
            if p.words.trim().is_empty() {
                continue;
            }
            match &*name {
                "Title" => {
                    let _ = writeln!(out, "<h1 align=\"center\">{}</h1>", p.words);
                }
                "Subtitle" | "Author" | "Date" | "Publishers" | "Address" | "Affiliation" => {
                    let _ = writeln!(out, "<p align=\"center\">{}</p>", p.words);
                }
                "Abstract" => {
                    let _ = writeln!(
                        out,
                        "<blockquote><p>{}</p></blockquote>",
                        std::mem::take(&mut p.words)
                    );
                }
                "Quote" | "Quotation" | "Verse" => {
                    let _ = writeln!(out, "<blockquote><p>{}</p></blockquote>", p.words);
                }
                // 定理这一类：写明是什么。
                "Theorem" | "Lemma" | "Proposition" | "Corollary" | "Definition" | "Example"
                | "Remark" | "Proof" | "Claim" | "Fact" | "Conjecture" | "Exercise" | "Problem"
                | "Solution" | "Case" | "Assumption" | "Criterion" | "Axiom" | "Theorem*"
                | "Lemma*" | "Definition*" | "Example*" | "Remark*" | "Proposition*"
                | "Corollary*" => {
                    let _ = writeln!(
                        out,
                        "<p><strong>{}.</strong> {}</p>",
                        name.trim_end_matches('*'),
                        p.words
                    );
                }
                _ => {
                    // 公式、图、表自己占一行的，不能写在段落里。
                    if p.block {
                        let _ = writeln!(out, "<div{}>{}</div>", p.align, p.words);
                    } else {
                        let _ = writeln!(out, "<p{}>{}</p>", p.align, p.words);
                    }
                }
            }
        }
        if let Some(c) = code {
            self.desk.w.code("", c.trim_end(), out);
        }
        if let Some(l) = list {
            let _ = writeln!(out, "</{}>", l.0);
        }
    }

    fn deeper(&mut self, out: &mut String) {
        self.deep += 1;
        if self.deep <= DEEPEST {
            self.blocks(out);
        } else {
            self.skip("\\begin_deeper", "\\end_deeper");
        }
        self.deep -= 1;
        // 停在 `\end_deeper` 上。
        if self.line().is_some_and(|l| l.trim_end() == "\\end_deeper") {
            self.at += 1;
        }
    }

    /// 走到和前面开的那个成对的收尾，停在它上面。
    fn skip(&mut self, open: &str, close: &str) {
        let mut n = 1;
        while let Some(l) = self.line() {
            n += i32::from(l.starts_with(open)) - i32::from(l.starts_with(close));
            if n == 0 {
                return;
            }
            self.at += 1;
        }
    }

    fn count(&mut self, n: usize, counted: bool) -> String {
        // 文章从节数起，节是第 1 级。
        if !counted || n as i32 - 2 > self.numbered {
            return String::new();
        }
        self.counts[n] += 1;
        self.counts[n + 1..].fill(0);
        if n == 1 {
            return format!("{} ", self.counts[1]);
        }
        let own = self.counts[2..=n].iter().skip_while(|c| **c == 0);
        let mut out = String::new();
        for (i, c) in own.enumerate() {
            if i > 0 {
                out.push('.');
            }
            match (i, self.back) {
                (0, true) => out.push(char::from(b'A' + ((*c).clamp(1, 26) - 1) as u8)),
                _ => out.push_str(&c.to_string()),
            }
        }
        out + " "
    }

    /// 一段，走过它的收尾。
    fn para(&mut self, name: &str) -> Para {
        let mut p = Para::default();
        let mut look = Look::default();
        let mut run = String::new();
        while let Some(line) = self.line() {
            // 收尾丢了的，下一段照样认。
            if line.starts_with("\\begin_layout")
                || line.starts_with("\\end_inset")
                || matches!(line, "\\end_body" | "\\end_deeper" | "\\begin_deeper")
            {
                break;
            }
            self.at += 1;
            if line == "\\end_layout" {
                break;
            }
            if let Some(what) = line.strip_prefix("\\begin_inset") {
                look.write(&std::mem::take(&mut run), &mut p.words);
                let what = what.trim().to_owned();
                self.inset(&what, name, &mut p);
                continue;
            }
            let Some(rest) = line.strip_prefix('\\') else {
                run.push_str(&escape(line));
                continue;
            };
            let old = look.clone();
            if look.set(line) {
                if look != old {
                    old.write(&std::mem::take(&mut run), &mut p.words);
                }
                continue;
            }
            match rest.split_once(' ').unwrap_or((rest, "")) {
                ("backslash", _) => run.push('\\'),
                ("align", v) => {
                    p.align = match v.trim() {
                        "center" => " align=\"center\"",
                        "right" => " align=\"right\"",
                        _ => "",
                    }
                }
                // 旧的写法：`\SpecialChar \ldots{}`，新的是一个名字。
                ("SpecialChar" | "SpecialCharNoPassThru", v) => run.push_str(match v.trim() {
                    "\\ldots{}" | "ldots" => "…",
                    "\\@." | "endofsentence" => ".",
                    "\\menuseparator" | "menuseparator" => " ▸ ",
                    "\\slash{}" | "breakableslash" => "/",
                    "\\nobreakdash-" | "nobreakdash" => "\u{2011}",
                    "\\textcompwordmark{}" | "ligaturebreak" => "\u{200c}",
                    "allowbreak" => "\u{200b}",
                    "\\-" | "softhyphen" => "\u{ad}",
                    "LyX" | "TeX" | "LaTeX" | "LaTeX2e" => v.trim(),
                    _ => "",
                }),
                ("InsetSpace", v) => run.push_str(space(v)),
                ("twohyphens", _) => run.push('–'),
                ("threehyphens", _) => run.push('—'),
                ("newline", _) => run.push_str("<br/>"),
                // 改动的记号、段距这些：不影响读。
                _ => {}
            }
        }
        look.write(&run, &mut p.words);
        p
    }

    /// 插入的东西；`self.at` 在它的下一行，走过收尾。
    fn inset(&mut self, what: &str, layout: &str, p: &mut Para) {
        let from = self.at;
        let (kind, rest) = what.split_once(' ').unwrap_or((what, ""));
        let rest = rest.trim();
        self.deep += 1;
        if self.deep > DEEPEST {
            self.desk.raw += 1;
            self.skip("\\begin_inset", "\\end_inset");
        } else {
            match kind {
                "Formula" => {
                    self.skip("\\begin_inset", "\\end_inset");
                    let mut tex = rest.to_owned();
                    for l in &self.lines[from.min(self.at)..self.at] {
                        tex.push('\n');
                        tex.push_str(l);
                    }
                    self.formula(tex.trim(), p);
                }
                "Text" => {
                    let mut o = String::new();
                    self.blocks(&mut o);
                    p.words.push_str(&o);
                }
                "Foot" => {
                    let o = self.inside();
                    self.notes.push(o);
                    let n = self.notes.len();
                    self.desk.link(
                        &format!("#note-{n}"),
                        &format!("<sup>{n}</sup>"),
                        &mut p.words,
                    );
                }
                "Marginal" => {
                    let o = self.inside();
                    let _ = write!(p.words, "<blockquote>{o}</blockquote>");
                    p.block = true;
                }
                "Note" => match rest {
                    // 淡色的会印出来，另外两种是写给自己看的。
                    "Greyedout" => {
                        let o = self.inside();
                        let _ = write!(p.words, "{o}");
                        p.block = true;
                    }
                    _ => self.skip("\\begin_inset", "\\end_inset"),
                },
                "Float" | "Wrap" => {
                    let o = self.float(rest);
                    p.words.push_str(&o);
                    p.block = true;
                }
                "Caption" => {
                    let o = self.inside();
                    let _ = write!(p.words, "{OPEN}{o}{CLOSE}");
                    p.block = true;
                }
                "Box" | "Branch" | "Preview" | "Argument" | "OptArg" | "Phantom" | "script" => {
                    let o = self.inside();
                    let one = plain(&o);
                    match (kind, rest) {
                        ("script", "superscript") => {
                            let _ = write!(p.words, "<sup>{one}</sup>");
                        }
                        ("script", _) => {
                            let _ = write!(p.words, "<sub>{one}</sub>");
                        }
                        // 短标题、给环境的参数。
                        ("Argument" | "OptArg", _) => {}
                        ("Phantom", _) => {}
                        ("Box", b) if b != "Frameless" => {
                            let _ = write!(p.words, "<blockquote>{o}</blockquote>");
                            p.block = true;
                        }
                        _ => {
                            p.words.push_str(&o);
                            p.block = true;
                        }
                    }
                }
                "ERT" => {
                    let o = self.inside();
                    self.latex(&plain_text(&o), p);
                }
                "Flex" => {
                    let o = self.inside();
                    let one = plain(&o);
                    match rest
                        .trim_start_matches("CharStyle:")
                        .trim_start_matches("Element:")
                    {
                        "Code" | "Chunk" | "Verbatim" => {
                            let _ = write!(p.words, "<code>{one}</code>");
                        }
                        "Emph" => {
                            let _ = write!(p.words, "<em>{one}</em>");
                        }
                        "Strong" => {
                            let _ = write!(p.words, "<strong>{one}</strong>");
                        }
                        "URL" => {
                            let url = plain_text(&o);
                            self.desk
                                .link(url.trim(), &escape(url.trim()), &mut p.words);
                        }
                        _ => p.words.push_str(one),
                    }
                }
                "listings" => {
                    let lang = self.listing();
                    let o = self.inside();
                    let text = plain_text(&o);
                    self.desk.w.code(&lang, text.trim_end(), &mut p.words);
                    p.block = true;
                }
                "Quotes" => p.words.push_str(quote(rest)),
                "space" => p.words.push_str(space(rest)),
                "Newline" | "newline" => p.words.push_str("<br/>"),
                "Newpage" | "VSpace" | "Separator" => {}
                "Graphics" => self.picture(p),
                "Tabular" => self.table(p),
                "CommandInset" | "LatexCommand" => self.command(kind, rest, layout, p),
                "Index" | "Nomenclature" | "IndexMacro" => {}
                "FloatList" | "TOC" => {}
                "Info" => {
                    let arg = self.param("arg");
                    p.words.push_str(&escape(&arg));
                }
                "Include" | "External" => {
                    self.desk.lost += 1;
                }
                _ => {
                    let o = self.inside();
                    match o.trim().is_empty() {
                        true => self.desk.raw += 1,
                        false => p.words.push_str(plain(&o)),
                    }
                }
            }
            self.skip("\\begin_inset", "\\end_inset");
        }
        self.deep -= 1;
        self.at += 1;
    }

    /// 里面的一段段，停在收尾上。
    fn inside(&mut self) -> String {
        let mut o = String::new();
        self.blocks(&mut o);
        o
    }

    /// 从这一行起、到收尾为止，`名字 "值"` 或 `名字 值`。
    fn param(&self, name: &str) -> String {
        let mut deep = 0;
        for l in &self.lines[self.at.min(self.lines.len())..] {
            if l.starts_with("\\begin_inset") {
                deep += 1;
            }
            if l.starts_with("\\end_inset") {
                if deep == 0 {
                    break;
                }
                deep -= 1;
            }
            let own = l.trim().strip_prefix(name).filter(|r| r.starts_with(' '));
            if let Some(v) = own.filter(|_| deep == 0) {
                return v.trim().trim_matches('"').replace("\\\"", "\"");
            }
        }
        String::new()
    }

    /// 代码是什么语言写的。
    fn listing(&self) -> String {
        let all = self.param("lstparams").to_lowercase();
        let lang = all.split_once("language=").map_or("", |l| l.1);
        let name = lang.trim_start_matches(['{', '[']);
        let end = name.find([',', '}', ']']).unwrap_or(name.len());
        name[..end].to_owned()
    }

    fn formula(&mut self, tex: &str, p: &mut Para) {
        if let Some(own) = tex.strip_prefix('$').and_then(|t| t.strip_suffix('$')) {
            self.desk.w.formula(own, false, &mut p.words);
            return;
        }
        let mut own = tex.trim();
        for (open, close) in [
            ("\\[", "\\]"),
            ("\\begin{equation}", "\\end{equation}"),
            ("\\begin{equation*}", "\\end{equation*}"),
            ("\\begin{displaymath}", "\\end{displaymath}"),
        ] {
            let inner = own.strip_prefix(open).and_then(|t| t.strip_suffix(close));
            own = inner.unwrap_or(own).trim();
        }
        // 公式里做的记号，别处会引用。
        let mut plain = String::new();
        let mut rest = own;
        while let Some(i) = rest.find("\\label{") {
            plain.push_str(&rest[..i]);
            let after = &rest[i + 7..];
            let end = after.find('}').unwrap_or(after.len());
            p.words.push_str(&anchor(&after[..end]));
            rest = after.get(end + 1..).unwrap_or("");
        }
        plain.push_str(rest);
        self.desk.w.formula(plain.trim(), true, &mut p.words);
        p.block = true;
    }

    /// 直接写的 LaTeX：几样常见的照意思排，别的照原文。
    fn latex(&mut self, text: &str, p: &mut Para) {
        let t = text.trim();
        let quiet = [
            "\\noindent",
            "\\newpage",
            "\\clearpage",
            "\\pagebreak",
            "\\linebreak",
            "\\vfill",
            "\\hfill",
            "\\centering",
            "\\appendix",
            "\\par",
            "\\,",
            "\\-",
            "{",
            "}",
            "~",
            "\\bigskip",
            "\\medskip",
            "\\smallskip",
            "\\maketitle",
            "\\frontmatter",
            "\\mainmatter",
            "\\backmatter",
            "\\vspace",
            "\\hspace",
            "\\label",
            "\\setcounter",
            "\\protect",
            "\\begin{",
            "\\end{",
            "%",
        ];
        if t.is_empty()
            || quiet
                .iter()
                .any(|q| t == *q || q.len() > 2 && t.starts_with(q))
        {
            return;
        }
        if let Some(m) = t.strip_prefix('$').and_then(|t| t.strip_suffix('$')) {
            self.desk.w.formula(m, false, &mut p.words);
            return;
        }
        match t.contains('\\') {
            true => {
                self.desk.raw += 1;
                let _ = write!(p.words, "<code>{}</code>", escape(t));
            }
            false => p.words.push_str(&escape(t)),
        }
    }

    fn float(&mut self, kind: &str) -> String {
        let o = self.inside();
        let (n, name) = match kind.split_whitespace().next().unwrap_or("") {
            "table" => (1, t!("表")),
            "algorithm" => (2, t!("算法")),
            _ => (0, t!("图")),
        };
        // 说明文字前面写上是第几幅。
        let mut out = String::from("<figure>");
        let mut rest = &*o;
        while let Some((before, after)) = rest.split_once(OPEN) {
            let (inner, after) = after.split_once(CLOSE).unwrap_or((after, ""));
            self.figures[n] += 1;
            let _ = write!(
                out,
                "{before}<p align=\"center\"><strong>{name} {}</strong> {}</p>",
                self.figures[n],
                plain(inner)
            );
            rest = after;
        }
        out.push_str(rest);
        out + "</figure>"
    }

    fn picture(&mut self, p: &mut Para) {
        let name = self.param("filename");
        let mut attrs = String::new();
        let scale = self.param("width");
        // `80col%`、`50text%`：占版心的几成。
        if let Some(i) = scale.find(|c: char| !c.is_ascii_digit() && c != '.')
            && scale.ends_with('%')
            && let Ok(v) = scale[..i].parse::<f64>()
        {
            attrs = format!(" width=\"{}%\"", v.clamp(1.0, 100.0));
        }
        let leaf = name.rsplit(['/', '\\']).next().unwrap_or(&name).to_owned();
        self.desk.w.image(&name, &leaf, &attrs, &mut p.words);
    }

    fn command(&mut self, kind: &str, rest: &str, layout: &str, p: &mut Para) {
        // 老的写法把命令写在同一行：`LatexCommand \ref{eq:a}`。
        let (what, name) = if kind == "LatexCommand" && rest.contains('{') {
            let inner = rest
                .split_once('{')
                .map_or("", |r| r.1)
                .trim_end_matches('}');
            let head = rest.split(['{', '[']).next().unwrap_or("");
            (head.trim_start_matches('\\').to_owned(), inner.to_owned())
        } else {
            let own = |n| Some(self.param(n)).filter(|v| !v.is_empty());
            let all = ["name", "reference", "key", "target", "bibfiles", "filename"];
            let what = match kind {
                "LatexCommand" => rest,
                _ => rest.split_whitespace().next().unwrap_or(""),
            };
            (
                what.to_owned(),
                all.iter().find_map(|n| own(n)).unwrap_or_default(),
            )
        };
        match &*what {
            "label" => p.words.push_str(&anchor(&name)),
            "ref" | "pageref" | "eqref" | "prettyref" | "vref" | "vpageref" | "nameref"
            | "formatted" => {
                let shown = format!("[{}]", escape(&name));
                self.desk.link(&format!("#{name}"), &shown, &mut p.words);
            }
            "citation" | "cite" | "citet" | "citep" | "nocite" => {
                p.words.push('[');
                for (i, k) in name.split(',').map(str::trim).enumerate() {
                    if i > 0 {
                        p.words.push_str(", ");
                    }
                    let shown = match self.books.iter().position(|b| b == k) {
                        Some(n) => (n + 1).to_string(),
                        None => {
                            self.books.push(k.to_owned());
                            self.books.len().to_string()
                        }
                    };
                    self.desk.link(&format!("#cite-{k}"), &shown, &mut p.words);
                }
                p.words.push(']');
            }
            "bibitem" => {
                let n = match self.books.iter().position(|b| *b == name) {
                    Some(n) => n + 1,
                    None => {
                        self.books.push(name.clone());
                        self.books.len()
                    }
                };
                let label = self.param("label");
                let shown = if label.is_empty() {
                    n.to_string()
                } else {
                    label
                };
                let _ = write!(
                    p.words,
                    "{}[{}] ",
                    anchor(&format!("cite-{name}")),
                    escape(&shown)
                );
            }
            "href" | "url" | "htmlurl" => {
                let words = self.param("name");
                let url = match self.param("target") {
                    t if t.is_empty() => name,
                    t => t,
                };
                let words = if words.is_empty() { &url } else { &words };
                self.desk.link(&url, &escape(words), &mut p.words);
            }
            "line" => {
                p.words.push_str("<hr/>");
                p.block = true;
            }
            "include" | "input" | "verbatiminput" | "lstinputlisting" => {
                match self.desk.piece(&name) {
                    Some(text) if what == "include" || what == "input" => {
                        // 引进来的是另一份 LyX 文档。
                        if self.deep < 8 && text.contains("\\begin_body") {
                            let o = write(&text, self.desk);
                            p.words.push_str(&o);
                        } else {
                            self.desk.w.code("latex", &text, &mut p.words);
                        }
                    }
                    Some(text) => self.desk.w.code("", &text, &mut p.words),
                    None => {}
                }
                p.block = true;
            }
            // 目录看得到标题就够；参考文献的数据库另外存着。
            "tableofcontents" | "index_print" | "printindex" | "nomencl_print"
            | "printnomenclature" => {}
            "bibtex" => {
                if layout != "Bibliography" && !name.is_empty() {
                    self.desk.lost += 1;
                }
            }
            _ => self.desk.raw += 1,
        }
    }

    /// 表格写成一段 XML，格子里又是一段段的 LyX。
    fn table(&mut self, p: &mut Para) {
        let from = self.at;
        self.skip("\\begin_inset", "\\end_inset");
        let end = self.at;
        // 格子里的内容另外排，这里只取表格自己的记号。
        let mut frame = String::new();
        let mut cells = Vec::new();
        let mut i = from;
        while i < end {
            let l = self.lines[i];
            if l.starts_with("\\begin_inset Text") {
                self.at = i + 1;
                self.deep += 1;
                cells.push(match self.deep <= DEEPEST {
                    true => self.inside(),
                    false => String::new(),
                });
                self.skip("\\begin_inset", "\\end_inset");
                self.deep -= 1;
                i = self.at + 1;
                continue;
            }
            // `<column alignment="center">` 这些没有收尾的，也有写了的。
            let open = l.starts_with("<column ") || l.starts_with("<features");
            if l.starts_with('<') && !l.starts_with("</column>") && !l.starts_with("</features") {
                frame.push_str(l.trim_end());
                if open && !l.trim_end().ends_with("/>") {
                    frame.truncate(frame.len() - 1);
                    frame.push_str("/>");
                }
            }
            i += 1;
        }
        self.at = end;
        let Some(root) = parse(&frame) else {
            self.desk.raw += 1;
            return;
        };
        let columns: Vec<&str> = root
            .all("column")
            .map(|c| c.at("alignment").unwrap_or(""))
            .collect();
        let mut cells = cells.into_iter();
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        for r in root.all("row") {
            let mut row: Vec<Cell> = Vec::new();
            for (i, c) in r.all("cell").enumerate() {
                let words = cells.next().unwrap_or_default();
                // 合并的格子：1 起头，2 是被并进去的。
                if c.at("multicolumn") == Some("2") {
                    if let Some(c) = row.last_mut() {
                        c.wide += 1;
                    }
                    continue;
                }
                if c.at("multirow") == Some("4") {
                    let up = rows.iter_mut().rev().flat_map(|r| r.iter_mut());
                    if let Some(c) = up
                        .into_iter()
                        .find(|c| c.column == i && !c.words.is_empty())
                    {
                        c.tall += 1;
                    }
                    continue;
                }
                row.push(Cell {
                    column: i,
                    words,
                    wide: 1,
                    tall: 1,
                    align: c.at("alignment").or(columns.get(i).copied()).unwrap_or(""),
                });
            }
            rows.push(row);
        }
        p.words.push_str("<table>");
        for r in &rows {
            p.words.push_str("<tr>");
            for c in r {
                p.words.push_str("<td");
                if matches!(c.align, "center" | "right") {
                    let _ = write!(p.words, " align=\"{}\"", c.align);
                }
                if c.wide > 1 {
                    let _ = write!(p.words, " colspan=\"{}\"", c.wide);
                }
                if c.tall > 1 {
                    let _ = write!(p.words, " rowspan=\"{}\"", c.tall);
                }
                let _ = write!(p.words, ">{}</td>", plain(&c.words));
            }
            p.words.push_str("</tr>");
        }
        p.words.push_str("</table>\n");
        p.block = true;
    }

    fn footnotes(&mut self, out: &mut String) {
        if self.notes.is_empty() {
            return;
        }
        out.push_str("<hr/>\n<div class=\"fn\"><ol>\n");
        for (i, n) in std::mem::take(&mut self.notes).iter().enumerate() {
            let mark = anchor(&format!("note-{}", i + 1));
            let _ = writeln!(out, "<li>{mark}{}</li>", plain(n));
        }
        out.push_str("</ol></div>\n");
    }
}

struct Cell<'a> {
    column: usize,
    words: String,
    wide: usize,
    tall: usize,
    align: &'a str,
}

#[derive(Default)]
struct Para {
    words: String,
    align: &'static str,
    /// 里面有自己占一行的东西。
    block: bool,
}

/// 只有一段的，去掉段落的记号。
fn plain(html: &str) -> &str {
    let t = html.trim();
    match t.strip_prefix("<p>").and_then(|r| r.strip_suffix("</p>")) {
        Some(inner) if !inner.contains("<p") => inner,
        _ => t,
    }
}

/// 只要字，一段一行。
fn plain_text(html: &str) -> String {
    crate::office::records::access::untagged(html)
}

/// 描述列表的名目是第一个词，到空格为止。
fn split(words: &str) -> (&str, &str) {
    let mut inside = false;
    for (i, c) in words.char_indices() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            ' ' if !inside => {
                let (a, b) = words.split_at(i);
                // 记号没有在名目里关上的，整个算名目。
                return match a.matches("</").count() * 2 == a.matches('<').count() {
                    true => (a, &b[1..]),
                    false => (words, ""),
                };
            }
            _ => {}
        }
    }
    (words, "")
}

fn space(what: &str) -> &'static str {
    match what.trim() {
        "~" | "\\space{}" | "\\thinspace{}" | "\\negthinspace{}" => "\u{a0}",
        w if w.starts_with("\\quad") || w.starts_with("\\enskip") || w.starts_with("\\enspace") => {
            "\u{2002}"
        }
        w if w.starts_with("\\qquad") || w.starts_with("\\hspace") || w.starts_with("\\hfill") => {
            "\u{2003}"
        }
        _ => " ",
    }
}

/// `eld`：英文、左边、双引号。
fn quote(what: &str) -> &'static str {
    let mut c = what.chars();
    let (style, side, kind) = (c.next(), c.next(), c.next());
    let left = side == Some('l');
    let double = kind == Some('d');
    match (style.unwrap_or('e'), left, double) {
        ('g', true, true) => "\u{201e}",
        ('g', false, true) => "\u{201c}",
        ('g', true, false) => "\u{201a}",
        ('g', false, false) => "\u{2018}",
        ('p', true, true) => "\u{201e}",
        ('s', _, true) => "\u{201d}",
        ('s', _, false) => "\u{2019}",
        ('f' | 'i' | 'r', true, true) => "«",
        ('f' | 'i' | 'r', false, true) => "»",
        ('d', true, true) => "»",
        ('d', false, true) => "«",
        ('j' | 'k', true, true) => "\u{300c}",
        ('j' | 'k', false, true) => "\u{300d}",
        ('j' | 'k', true, false) => "\u{300e}",
        ('j' | 'k', false, false) => "\u{300f}",
        ('q', _, true) => "&quot;",
        ('q', _, false) => "'",
        (_, true, true) => "\u{201c}",
        (_, false, true) => "\u{201d}",
        (_, true, false) => "\u{2018}",
        (_, false, false) => "\u{2019}",
    }
}
