//! Emacs 的 Org。

use std::collections::HashMap;

use specular_textdoc::markdown::{TOC, anchor};

use super::{DEEPEST, Desk, blank, flush, indent, item, lines, refs, url_at};
use crate::office::xml::escape;

pub(super) fn write(text: &str, desk: &mut Desk) -> String {
    let all = lines(text, 8);
    let mut o = Org {
        d: desk,
        notes: HashMap::new(),
        order: Vec::new(),
        short: HashMap::new(),
        words: vec!["TODO".into(), "DONE".into()],
        macros: HashMap::new(),
        table: false,
        marks: String::new(),
        deep: 0,
        toc: false,
    };
    let l = refs(&all);
    let l = o.gather(&l);
    let mut out = String::with_capacity(text.len() * 5 / 4);
    o.head(&l, &mut out);
    o.blocks(&l, &mut out);
    o.footnotes(&mut out);
    out
}

struct Org<'d, 'a> {
    d: &'d mut Desk<'a>,
    notes: HashMap<String, String>,
    /// 脚注按文中先后的次序。
    order: Vec<String>,
    /// `#+LINK:` 定下的缩写。
    short: HashMap<String, String>,
    /// 标题前面的待办。
    words: Vec<String>,
    macros: HashMap<String, String>,
    table: bool,
    marks: String,
    deep: usize,
    toc: bool,
}

/// `#+名字: 内容`。
fn keyword(l: &str) -> Option<(String, &str)> {
    let rest = l.trim_start().strip_prefix("#+")?;
    let (name, value) = rest.split_once(':')?;
    // 名字后面可以有方括号：`#+CAPTION[短的]:`。
    let name = name.split('[').next().unwrap_or(name);
    let fits = !name.is_empty() && !name.contains(char::is_whitespace);
    fits.then(|| (name.to_lowercase(), value.trim()))
}

fn heading(l: &str) -> Option<(usize, &str)> {
    let text = l.trim_start_matches('*');
    let level = l.len() - text.len();
    (level > 0 && text.starts_with(' ')).then(|| (level, text.trim()))
}

/// `#+BEGIN_名字 其余`。
fn begins(l: &str) -> Option<(String, &str)> {
    let rest = l.trim_start();
    let head = rest.get(..8)?;
    if !head.eq_ignore_ascii_case("#+begin_") {
        return None;
    }
    let rest = &rest[8..];
    let (name, args) = rest.split_once(' ').unwrap_or((rest, ""));
    (!name.is_empty()).then(|| (name.to_lowercase(), args.trim()))
}

fn ends(l: &str, name: &str) -> bool {
    let l = l.trim();
    (l.get(..6)).is_some_and(|h| h.eq_ignore_ascii_case("#+end_"))
        && l[6..].eq_ignore_ascii_case(name)
}

/// 列表的记号：哪一种、第几、内容从第几格起。
fn bullet(l: &str) -> Option<(char, u32, usize)> {
    let lead = indent(l);
    let own = &l[lead..];
    let c = own.chars().next()?;
    let wide = if matches!(c, '-' | '+') || c == '*' && lead > 0 {
        1
    } else {
        let digits = own.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
        let letter = own.starts_with(|c: char| c.is_ascii_alphabetic());
        let n = if digits > 0 {
            digits
        } else {
            usize::from(letter)
        };
        if n == 0 || !own[n..].starts_with(['.', ')']) || letter {
            return None;
        }
        n + 1
    };
    let after = &own[wide..];
    if !(after.is_empty() || after.starts_with(' ')) {
        return None;
    }
    let number = own[..wide - 1].parse().unwrap_or(1);
    let kind = if wide > 1 { '1' } else { '-' };
    Some((kind, number, lead + wide + indent(after).max(1)))
}

const NOTICES: [(&str, &str); 6] = [
    ("note", "note"),
    ("info", "note"),
    ("tip", "tip"),
    ("important", "important"),
    ("warning", "warning"),
    ("caution", "caution"),
];

/// 说给别的程序听的几种，纸上看不到。
fn silent(name: &str) -> bool {
    matches!(
        name,
        "title"
            | "author"
            | "date"
            | "email"
            | "subtitle"
            | "language"
            | "options"
            | "startup"
            | "tags"
            | "filetags"
            | "link"
            | "todo"
            | "seq_todo"
            | "typ_todo"
            | "macro"
            | "description"
            | "keywords"
            | "property"
            | "setupfile"
            | "bibliography"
            | "print_bibliography"
            | "category"
            | "archive"
            | "columns"
            | "constants"
            | "priorities"
            | "select_tags"
            | "exclude_tags"
            | "creator"
            | "index"
            | "bind"
            | "tblfm"
            | "plot"
            | "results"
            | "header"
            | "headers"
            | "attr_html"
            | "attr_latex"
            | "attr_org"
            | "attr_odt"
            | "attr_ascii"
            | "attr_beamer"
            | "latex_header"
            | "latex_class"
            | "latex_class_options"
            | "latex_header_extra"
            | "latex_compiler"
            | "html_head"
            | "html_head_extra"
            | "html_link_home"
            | "html_link_up"
            | "latex"
            | "beamer"
            | "beamer_theme"
            | "texinfo"
            | "ascii"
            | "odt"
            | "export_file_name"
            | "infojs_opt"
            | "call"
            | "cindex"
            | "kindex"
            | "findex"
            | "vindex"
    ) || name.starts_with("reveal_")
        || name.starts_with("hugo_")
        || name.starts_with("beamer_")
}

impl Org<'_, '_> {
    /// 先读一遍：缩写、待办的词、脚注；脚注从正文里拿走。
    fn gather<'t>(&mut self, l: &[&'t str]) -> Vec<&'t str> {
        let mut out = Vec::with_capacity(l.len());
        let mut i = 0;
        let mut inside: Option<String> = None;
        while i < l.len() {
            let own = l[i];
            match &inside {
                Some(name) => {
                    if ends(own, name) {
                        inside = None;
                    }
                }
                None => {
                    if let Some((name, _)) = begins(own) {
                        inside = Some(name);
                    }
                    match keyword(own) {
                        Some((k, v)) if k == "link" => {
                            if let Some((name, url)) = v.split_once(char::is_whitespace) {
                                self.short.insert(name.to_owned(), url.trim().to_owned());
                            }
                        }
                        Some((k, v)) if matches!(k.as_str(), "todo" | "seq_todo" | "typ_todo") => {
                            let words = v.split_whitespace().filter(|w| *w != "|");
                            let words = words.map(|w| w.split('(').next().unwrap_or(w).to_owned());
                            self.words.extend(words);
                        }
                        Some((k, v)) if k == "macro" => {
                            if let Some((name, text)) = v.split_once(char::is_whitespace) {
                                self.macros.insert(name.to_owned(), text.trim().to_owned());
                            }
                        }
                        Some((k, v)) if matches!(k.as_str(), "title" | "author" | "date") => {
                            self.macros.entry(k).or_insert_with(|| v.to_owned());
                        }
                        Some((k, v)) if k == "options" => {
                            self.toc |= v.contains("toc:t") || v.contains("toc:2");
                        }
                        _ => {}
                    }
                    if let Some((name, first)) = (own.strip_prefix("[fn:"))
                        .and_then(|r| r.split_once(']'))
                        .filter(|(n, _)| !n.contains(':'))
                    {
                        let mut text = vec![first.trim()];
                        i += 1;
                        while i < l.len() && heading(l[i]).is_none() && !l[i].starts_with("[fn:") {
                            if blank(l[i]) && l.get(i + 1).is_none_or(|l| blank(l)) {
                                break;
                            }
                            text.push(l[i]);
                            i += 1;
                        }
                        self.notes.insert(name.to_owned(), text.join("\n"));
                        continue;
                    }
                }
            }
            out.push(own);
            i += 1;
        }
        out
    }

    /// 题目、作者、日期。
    fn head(&mut self, l: &[&str], out: &mut String) {
        let all: Vec<(String, &str)> = (l.iter())
            .take_while(|l| heading(l).is_none())
            .filter_map(|l| keyword(l))
            .collect();
        let own = |name: &str| {
            let own = all.iter().filter(|k| k.0 == name && !k.1.is_empty());
            own.map(|k| k.1).collect::<Vec<_>>().join(" ")
        };
        let title = own("title");
        if !title.is_empty() {
            out.push_str("<h1>");
            self.text(&title, out);
            out.push_str("</h1>\n");
        }
        for (n, text) in [own("subtitle"), own("author"), own("date")]
            .iter()
            .enumerate()
        {
            if !text.is_empty() {
                out.push_str(if n == 0 { "<p><b>" } else { "<p>" });
                self.text(text, out);
                out.push_str(if n == 0 { "</b></p>\n" } else { "</p>\n" });
            }
        }
        if self.toc {
            out.push_str(TOC);
        }
    }

    fn footnotes(&mut self, out: &mut String) {
        let mut body = String::new();
        let mut i = 0;
        while i < self.order.len() {
            let name = self.order[i].clone();
            let text = self.notes.get(&name).cloned().unwrap_or_default();
            let mark = anchor(&format!("note-{}", i + 1));
            let all: Vec<&str> = text.lines().collect();
            let mut own = String::new();
            self.blocks(&all, &mut own);
            body.push_str(&format!("<li>{mark}"));
            item(&own, &mut body);
            body.push_str("</li>\n");
            i += 1;
        }
        if !body.is_empty() {
            out.push_str(&format!(
                "<hr/>\n<div class=\"fn\"><ol>\n{body}</ol></div>\n"
            ));
        }
    }

    fn blocks(&mut self, l: &[&str], out: &mut String) {
        if self.deep > DEEPEST {
            return self.d.as_is(&l.join("\n"), out);
        }
        self.deep += 1;
        let mut i = 0;
        let mut caption = String::new();
        // 标成不要的一节，跳到哪一级为止。
        let mut skip: Option<usize> = None;
        while i < l.len() {
            let own = l[i];
            if let Some((level, text)) = heading(own) {
                skip = skip.filter(|s| level > *s);
                if text.starts_with("COMMENT ") || text.ends_with(":noexport:") {
                    skip = skip.or(Some(level));
                }
                if skip.is_none() {
                    self.heading(level, text, out);
                }
                i += 1;
                continue;
            }
            if skip.is_some() || blank(own) {
                i += 1;
                continue;
            }
            i = self.block(l, i, &mut caption, out).max(i + 1);
        }
        self.deep -= 1;
    }

    fn heading(&mut self, level: usize, text: &str, out: &mut String) {
        let mut text = text;
        let mut lead = String::new();
        if let Some((word, rest)) = text.split_once(' ')
            && self.words.iter().any(|w| w == word)
        {
            let done = matches!(word, "DONE" | "CANCELLED" | "CANCELED" | "CLOSED");
            let color = if done { "#1a7f37" } else { "#cf222e" };
            lead = format!("<span style=\"color:{color}\">{}</span> ", escape(word));
            text = rest.trim_start();
        }
        if let Some((mark, rest)) = text.strip_prefix("[#").and_then(|t| t.split_once(']')) {
            lead.push_str(&format!("[{}] ", escape(mark)));
            text = rest.trim_start();
        }
        // 末尾两个冒号之间的是标签。
        let mut tags = "";
        if let Some(i) = text.rfind(' ').map(|i| i + 1)
            && text.len() > i + 2
            && text[i..].starts_with(':')
            && text.ends_with(':')
        {
            tags = &text[i..];
            text = text[..i].trim_end();
        }
        let level = level.min(6);
        out.push_str(&format!("<h{level}>{lead}"));
        out.push_str(&std::mem::take(&mut self.marks));
        self.text(text, out);
        if !tags.is_empty() {
            let tags = tags.trim_matches(':').replace(':', " · ");
            out.push_str(&format!(" <small>{}</small>", escape(&tags)));
        }
        out.push_str(&format!("</h{level}>\n"));
    }

    fn caption(&mut self, caption: &mut String, out: &mut String) {
        let own = std::mem::take(caption);
        if !own.is_empty() {
            out.push_str("<p><b>");
            self.text(&own, out);
            out.push_str("</b></p>\n");
        }
    }

    fn block(&mut self, l: &[&str], i: usize, caption: &mut String, out: &mut String) -> usize {
        let own = l[i];
        let bare = own.trim();
        if let Some((name, args)) = begins(own) {
            let end = (i + 1..l.len()).find(|&j| ends(l[j], &name));
            let end = end.unwrap_or(l.len());
            self.fenced(&name, args, &l[i + 1..end], caption, out);
            return end + 1;
        }
        if bare == "#" || bare.starts_with("# ") {
            return i + 1;
        }
        // `:名字:` 到 `:END:` 之间是记给程序的。
        if bare.len() > 2 && bare.starts_with(':') && bare.ends_with(':') && !bare.contains(' ') {
            let end = (i + 1..l.len()).find(|&j| l[j].trim().eq_ignore_ascii_case(":end:"));
            if let Some(end) = end {
                for l in &l[i + 1..end] {
                    let id = l.trim().strip_prefix(":CUSTOM_ID:");
                    let id = id.or_else(|| l.trim().strip_prefix(":ID:"));
                    if let Some(id) = id {
                        out.push_str(&anchor(id.trim()));
                    }
                }
                return end + 1;
            }
        }
        if let Some((name, value)) = keyword(own) {
            match name.as_str() {
                "caption" => {
                    if !caption.is_empty() {
                        caption.push(' ');
                    }
                    caption.push_str(value);
                }
                "name" | "label" => self.marks.push_str(&anchor(value)),
                "html" => {
                    self.d.w.html(value, out);
                    out.push('\n');
                }
                "toc" => out.push_str(TOC),
                "include" => {
                    let mut parts = value.splitn(2, "\" ");
                    let path = parts.next().unwrap_or("").trim_matches('"');
                    let path = path.split("::").next().unwrap_or(path);
                    let how = parts.next().unwrap_or("").trim().to_lowercase();
                    match self.d.piece(path) {
                        Some(text) if how.is_empty() || how.starts_with(':') => {
                            let all = lines(&text, 8);
                            let all = refs(&all);
                            let all = self.gather(&all);
                            self.blocks(&all, out);
                        }
                        Some(text) => {
                            let lang = how.strip_prefix("src ").unwrap_or("").trim();
                            let lang = lang.split(' ').next().unwrap_or("").to_owned();
                            self.d.w.code(&lang, &text, out);
                        }
                        None => self.d.as_is(own, out),
                    }
                }
                n if silent(n) => {}
                _ => self.d.as_is(own, out),
            }
            return i + 1;
        }
        if bare.len() >= 5 && bare.chars().all(|c| c == '-') {
            out.push_str("<hr/>\n");
            return i + 1;
        }
        if bare == ":" || bare.starts_with(": ") {
            let mark = |l: &&&str| matches!(l.trim(), ":") || l.trim().starts_with(": ");
            let n = l[i..].iter().take_while(mark).count();
            let code = l[i..i + n].iter().map(|l| {
                let own = l.trim_start();
                own.get(2..).unwrap_or("")
            });
            let code: Vec<&str> = code.collect();
            self.caption(caption, out);
            self.d.w.code("", &code.join("\n"), out);
            return i + n;
        }
        if bare.starts_with('|') {
            let n = l[i..].iter().take_while(|l| l.trim().starts_with('|'));
            let n = n.count();
            self.table(&l[i..i + n], caption, out);
            return i + n;
        }
        if bullet(own).is_some() {
            return self.list(l, i, out);
        }
        if let Some(name) = (bare.strip_prefix("\\begin{")).and_then(|r| r.split_once('}')) {
            let end = format!("\\end{{{}}}", name.0);
            if let Some(j) = (i..l.len()).find(|&j| l[j].contains(&end)) {
                self.d.w.formula(&l[i..=j].join("\n"), true, out);
                return j + 1;
            }
        }
        for (a, b) in [("\\[", "\\]"), ("$$", "$$")] {
            if let Some(rest) = bare.strip_prefix(a) {
                let whole = (i..l.len()).take_while(|&j| !blank(l[j]));
                let end = whole.into_iter().find(|&j| match j == i {
                    true => rest.ends_with(b) && !rest.is_empty(),
                    false => l[j].trim_end().ends_with(b),
                });
                if let Some(j) = end {
                    let tex = l[i..=j].join("\n");
                    let tex = tex.trim();
                    self.d
                        .w
                        .formula(&tex[a.len()..tex.len() - b.len()], true, out);
                    return j + 1;
                }
            }
        }
        for name in ["SCHEDULED:", "DEADLINE:", "CLOSED:"] {
            if bare.starts_with(name) {
                out.push_str("<p><small>");
                self.text(bare, out);
                out.push_str("</small></p>\n");
                return i + 1;
            }
        }
        let n = (l[i + 1..].iter())
            .take_while(|l| {
                let b = l.trim();
                !b.is_empty()
                    && heading(l).is_none()
                    && begins(l).is_none()
                    && keyword(l).is_none()
                    && bullet(l).is_none()
                    && !b.starts_with('|')
                    && !b.starts_with(": ")
                    && !b.starts_with("# ")
            })
            .count();
        let own: Vec<&str> = l[i..=i + n].iter().map(|l| l.trim()).collect();
        self.para(&own.join("\n"), caption, out);
        i + n + 1
    }

    fn para(&mut self, text: &str, caption: &mut String, out: &mut String) {
        let own = std::mem::take(caption);
        out.push_str("<p>");
        out.push_str(&std::mem::take(&mut self.marks));
        self.text(text, out);
        out.push_str("</p>\n");
        if !own.is_empty() {
            out.push_str("<p><i>");
            self.text(&own, out);
            out.push_str("</i></p>\n");
        }
    }

    fn fenced(
        &mut self,
        name: &str,
        args: &str,
        l: &[&str],
        caption: &mut String,
        out: &mut String,
    ) {
        // 前面加逗号的，是为了不和标题混在一起。
        let kept = || {
            let own = l.iter().map(|l| {
                let lead = indent(l);
                match l[lead..].strip_prefix(',') {
                    Some(r) if r.starts_with(['*', '#', ',']) => format!("{}{r}", &l[..lead]),
                    _ => (*l).to_owned(),
                }
            });
            let own: Vec<String> = own.collect();
            flush(&refs(&own)).join("\n")
        };
        match name {
            "src" => {
                self.caption(caption, out);
                let lang = args.split_whitespace().next().unwrap_or("");
                let lang = match lang {
                    "emacs-lisp" | "elisp" => "lisp",
                    "sh" | "shell" => "bash",
                    "C" => "c",
                    l => l,
                };
                self.d.w.code(lang, &kept(), out);
            }
            "example" => {
                self.caption(caption, out);
                self.d.w.code("", &kept(), out);
            }
            "export" => {
                if args.eq_ignore_ascii_case("html") {
                    self.d.w.html(&l.join("\n"), out);
                    out.push('\n');
                }
            }
            "html" => {
                self.d.w.html(&l.join("\n"), out);
                out.push('\n');
            }
            "comment" | "latex" => {}
            "verse" => {
                out.push_str("<p>");
                out.push_str(&std::mem::take(&mut self.marks));
                for (n, l) in l.iter().enumerate() {
                    out.push_str(if n > 0 { "<br/>" } else { "" });
                    out.push_str(&"&#160;".repeat(indent(l)));
                    self.text(l.trim(), out);
                }
                out.push_str("</p>\n");
            }
            "quote" => {
                out.push_str("<blockquote>");
                self.blocks(l, out);
                out.push_str("</blockquote>\n");
            }
            "center" => {
                out.push_str("<div style=\"text-align:center\">");
                self.blocks(l, out);
                out.push_str("</div>\n");
            }
            _ => {
                let own = NOTICES.iter().find(|n| n.0 == name);
                let Some((_, style)) = own else {
                    out.push_str("<div>");
                    self.blocks(l, out);
                    out.push_str("</div>\n");
                    return;
                };
                let title = format!("{}{}", name[..1].to_uppercase(), &name[1..]);
                let mut body = String::new();
                self.blocks(l, &mut body);
                super::alert(style, &title, &body, out);
            }
        }
    }

    fn table(&mut self, l: &[&str], caption: &mut String, out: &mut String) {
        self.table = true;
        let line = |l: &&str| l.trim().starts_with("|-");
        // 头一段下面有横线的，是表头。
        let first = l.iter().position(|l| !line(l)).unwrap_or(0);
        let head = l[first..].iter().position(line).map(|n| first + n);
        let head = head
            .filter(|h| l[*h..].iter().any(|l| !line(l)))
            .unwrap_or(0);
        out.push_str("<table>");
        let own = std::mem::take(caption);
        if !own.is_empty() {
            out.push_str("<caption>");
            out.push_str(&std::mem::take(&mut self.marks));
            self.text(&own, out);
            out.push_str("</caption>");
        }
        let mut align: Vec<char> = Vec::new();
        for (n, l) in l.iter().enumerate().filter(|(_, l)| !line(l)) {
            let own = l.trim();
            let own = own.strip_prefix('|').unwrap_or(own);
            let own = own.strip_suffix('|').unwrap_or(own);
            let cells: Vec<&str> = own.split('|').map(str::trim).collect();
            // `<l>`、`<r10>` 说的是怎么排。
            let spec = |c: &str| {
                let own = c.strip_prefix('<')?.strip_suffix('>')?;
                let kind = own
                    .chars()
                    .next()
                    .filter(|c| "lrc0123456789".contains(*c))?;
                (own[1..].chars().all(|c| c.is_ascii_digit())).then_some(kind)
            };
            if cells.iter().all(|c| c.is_empty() || spec(c).is_some())
                && cells.iter().any(|c| !c.is_empty())
            {
                align = cells.iter().map(|c| spec(c).unwrap_or(' ')).collect();
                continue;
            }
            let tag = if n < head { "th" } else { "td" };
            out.push_str("<tr>");
            for (k, c) in cells.iter().enumerate() {
                let side = match align.get(k) {
                    Some('r') => " align=\"right\"",
                    Some('c') => " align=\"center\"",
                    None | Some(' ')
                        if tag == "td" && c.replace(',', "").parse::<f64>().is_ok() =>
                    {
                        " align=\"right\""
                    }
                    _ => "",
                };
                out.push_str(&format!("<{tag}{side}>"));
                self.text(c, out);
                out.push_str(&format!("</{tag}>"));
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</table>\n");
        self.table = false;
    }

    fn list(&mut self, l: &[&str], mut i: usize, out: &mut String) -> usize {
        let lead = indent(l[i]);
        let (kind, start, _) = bullet(l[i]).unwrap_or(('-', 1, 2));
        let words = |l: &str| {
            let from = bullet(l).map_or(0, |b| b.2);
            let own = l.get(from..).unwrap_or("");
            own.split_once(" :: ")
                .map(|(a, b)| (a.to_owned(), b.to_owned()))
                .or_else(|| {
                    own.strip_suffix(" ::")
                        .map(|a| (a.to_owned(), String::new()))
                })
        };
        let terms = kind == '-' && words(l[i]).is_some();
        let (open, close) = match kind {
            _ if terms => ("<dl>".to_owned(), "</dl>\n"),
            '1' => (super::ordered('1', start), "</ol>\n"),
            _ => ("<ul>".to_owned(), "</ul>\n"),
        };
        out.push_str(&open);
        while i < l.len() {
            if blank(l[i]) {
                // 空两行，列表就完了。
                if l.get(i + 1).is_none_or(|l| blank(l)) {
                    break;
                }
                i += 1;
                continue;
            }
            let Some((_, _, wide)) = bullet(l[i]).filter(|_| indent(l[i]) == lead) else {
                break;
            };
            let mut end = i + 1;
            let mut gap = 0;
            while end < l.len() {
                gap = if blank(l[end]) { gap + 1 } else { 0 };
                let own = !blank(l[end]) && (indent(l[end]) <= lead || heading(l[end]).is_some());
                if own || gap > 1 {
                    break;
                }
                end += 1;
            }
            let first = l[i].get(wide..).unwrap_or("");
            let mut term = None;
            let mut text = first.to_owned();
            if terms && let Some((a, b)) = words(l[i]) {
                (term, text) = (Some(a), b);
            }
            let checks = [
                ("[ ] ", "☐ "),
                ("[X] ", "☑ "),
                ("[x] ", "☑ "),
                ("[-] ", "◪ "),
            ];
            let mut sign = "";
            if let Some((a, b)) = checks.iter().find(|c| text.starts_with(c.0)) {
                sign = b;
                text = text[a.len()..].to_owned();
            }
            if let Some(n) = text.strip_prefix("[@").and_then(|t| t.find(']')) {
                text = text[n + 3..].trim_start().to_owned();
            }
            let least = (l[i + 1..end].iter())
                .filter(|l| !blank(l))
                .map(|l| indent(l))
                .min();
            let least = least.unwrap_or(0);
            let mut own = vec![text.as_str()];
            own.extend(l[i + 1..end].iter().map(|l| l.get(least..).unwrap_or("")));
            if let Some(t) = &term {
                out.push_str("<dt>");
                self.text(t, out);
                out.push_str("</dt>");
            }
            out.push_str(if terms { "<dd>" } else { "<li>" });
            out.push_str(sign);
            let mut body = String::new();
            self.blocks(&own, &mut body);
            item(&body, out);
            out.push_str(if terms { "</dd>\n" } else { "</li>\n" });
            i = end;
        }
        out.push_str(close);
        i
    }

    fn text(&mut self, s: &str, out: &mut String) {
        if self.deep > DEEPEST {
            out.push_str(&escape(s));
            return;
        }
        self.deep += 1;
        let mut prev: Option<char> = None;
        let (mut i, mut from) = (0, 0);
        while i < s.len() {
            let rest = &s[i..];
            let Some(c) = rest.chars().next() else { break };
            let mut own = String::new();
            if let Some(n) = self.markup(rest, c, prev, &mut own) {
                out.push_str(&smart(&s[from..i]));
                out.push_str(&own);
                prev = rest[..n].chars().next_back();
                i += n;
                from = i;
                continue;
            }
            prev = Some(c);
            i += c.len_utf8();
        }
        out.push_str(&smart(&s[from..]));
        self.deep -= 1;
    }

    fn markup(&mut self, s: &str, c: char, prev: Option<char>, out: &mut String) -> Option<usize> {
        match c {
            '*' | '/' | '_' | '+' | '=' | '~' => {
                let before = |p: char| p.is_whitespace() || "-({'\"".contains(p) || p > '\u{2fff}';
                if prev.is_none_or(before)
                    && let Some(n) = close(&s[1..], c)
                {
                    let own = &s[1..=n];
                    let tag = match c {
                        '*' => "b",
                        '/' => "em",
                        '_' => "u",
                        '+' => "s",
                        _ => "code",
                    };
                    out.push_str(&format!("<{tag}>"));
                    if tag == "code" {
                        out.push_str(&escape(own));
                    } else {
                        self.text(own, out);
                    }
                    out.push_str(&format!("</{tag}>"));
                    return Some(n + 2);
                }
                self.raised(s, c, prev, out)
            }
            '^' => self.raised(s, c, prev, out),
            '[' => {
                if let Some(rest) = s.strip_prefix("[[") {
                    let n = rest.find("]]")?;
                    let own = &rest[..n];
                    let (to, words) = own.split_once("][").unwrap_or((own, ""));
                    self.link(to, words, out);
                    return Some(n + 4);
                }
                if let Some(rest) = s.strip_prefix("[fn:") {
                    let n = pair(s)?;
                    let own = &rest[..n - 4];
                    let name = match own.split_once(':') {
                        // 直接写在文中的。
                        Some((name, text)) => {
                            let name = match name {
                                "" => format!("inline {}", self.order.len()),
                                n => n.to_owned(),
                            };
                            self.notes.insert(name.clone(), text.to_owned());
                            name
                        }
                        None => own.to_owned(),
                    };
                    self.notes.get(&name)?;
                    let at = self.order.iter().position(|o| *o == name);
                    let n1 = at.unwrap_or_else(|| {
                        self.order.push(name);
                        self.order.len() - 1
                    }) + 1;
                    out.push_str("<sup class=\"fn\">");
                    self.d.link(&format!("#note-{n1}"), &n1.to_string(), out);
                    out.push_str("</sup>");
                    return Some(n + 1);
                }
                // 不算进日程的日期。
                let n = s.find(']')?;
                date(&s[1..n]).then(|| {
                    out.push_str(&format!("<i>{}</i>", escape(&s[..=n])));
                    n + 1
                })
            }
            '<' => {
                if let Some(rest) = s.strip_prefix("<<") {
                    let end = if rest.starts_with('<') { ">>>" } else { ">>" };
                    let n = rest.find(end)?;
                    let own = rest[..n].trim_start_matches('<');
                    if own.contains(['\n', '<']) || own.is_empty() {
                        return None;
                    }
                    out.push_str(&anchor(own));
                    if end == ">>>" {
                        out.push_str(&escape(own));
                    }
                    return Some(2 + n + end.len());
                }
                let n = s.find('>')?;
                let own = &s[1..n];
                if url_at(own) == Some(own.len()) {
                    self.d.link(own, &escape(own), out);
                    return Some(n + 1);
                }
                date(own).then(|| {
                    out.push_str(&format!("<i>{}</i>", escape(&s[..=n])));
                    n + 1
                })
            }
            '\\' => {
                if s == "\\\\" || s.starts_with("\\\\\n") {
                    out.push_str("<br/>");
                    return Some(s.len().min(3));
                }
                for (a, b, display) in [("\\(", "\\)", false), ("\\[", "\\]", true)] {
                    if let Some(rest) = s.strip_prefix(a) {
                        let n = rest.find(b)?;
                        self.d.w.formula(&rest[..n], display, out);
                        return Some(n + 4);
                    }
                }
                let long = s[1..].find(|c: char| !c.is_ascii_alphabetic());
                let long = long.unwrap_or(s.len() - 1);
                let own = entity(&s[1..=long])?;
                out.push_str(&escape(own));
                let more = if s[long + 1..].starts_with("{}") {
                    2
                } else {
                    0
                };
                Some(1 + long + more)
            }
            '$' => {
                if let Some(rest) = s.strip_prefix("$$") {
                    let n = rest.find("$$").filter(|n| *n > 0)?;
                    self.d.w.formula(&rest[..n], true, out);
                    return Some(n + 4);
                }
                let rest = &s[1..];
                let n = rest.find('$').filter(|n| *n > 0)?;
                let own = &rest[..n];
                let after = rest[n + 1..].chars().next();
                let fits = !own.starts_with([' ', ',', ';', '.'])
                    && !own.ends_with([' ', ',', '.'])
                    && own.matches('\n').count() <= 2
                    && !after.is_some_and(char::is_alphanumeric)
                    && prev != Some('$');
                fits.then(|| {
                    self.d.w.formula(own, false, out);
                    n + 2
                })
            }
            '@' => {
                let rest = s.strip_prefix("@@")?;
                let (kind, text) = rest.split_once(':')?;
                let n = text.find("@@")?;
                if !kind.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return None;
                }
                if kind == "html" {
                    self.d.w.html(&text[..n], out);
                }
                Some(2 + kind.len() + 1 + n + 2)
            }
            '{' => {
                let rest = s.strip_prefix("{{{")?;
                let n = rest.find("}}}")?;
                let (name, args) = rest[..n].split_once('(').unwrap_or((&rest[..n], ""));
                let mut own = self.macros.get(name.trim()).cloned()?;
                for (i, a) in args.trim_end_matches(')').split(',').enumerate() {
                    own = own.replace(&format!("${}", i + 1), a.trim());
                }
                self.text(&own, out);
                Some(n + 6)
            }
            _ if c.is_ascii_alphabetic() && !prev.is_some_and(char::is_alphanumeric) => {
                let n = url_at(s)?;
                self.d.link(&s[..n], &escape(&s[..n]), out);
                Some(n)
            }
            _ => None,
        }
    }

    /// 上标、下标：`a_{b}`、`a^2`。
    fn raised(&mut self, s: &str, c: char, prev: Option<char>, out: &mut String) -> Option<usize> {
        if !matches!(c, '^' | '_') || prev.is_none_or(char::is_whitespace) {
            return None;
        }
        let rest = &s[1..];
        let (own, used) = match rest.strip_prefix('{') {
            Some(own) => {
                let n = own.find('}')?;
                (&own[..n], n + 3)
            }
            // 不带花括号的只认数字，不然文件名里的下划线全错了。
            None => {
                let sign = usize::from(rest.starts_with(['-', '+']));
                let long = rest[sign..].find(|c: char| !c.is_ascii_digit());
                let long = sign + long.unwrap_or(rest.len() - sign);
                let after = rest[long..].chars().next();
                if long == sign || after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    return None;
                }
                (&rest[..long], long + 1)
            }
        };
        let tag = if c == '^' { "sup" } else { "sub" };
        out.push_str(&format!("<{tag}>"));
        self.text(own, out);
        out.push_str(&format!("</{tag}>"));
        Some(used)
    }

    fn link(&mut self, to: &str, words: &str, out: &mut String) {
        let mut url = to.trim().to_owned();
        if let Some((name, rest)) = url.split_once(':')
            && let Some(base) = self.short.get(name)
        {
            url = match base.contains("%s") {
                true => base.replace("%s", rest),
                false => format!("{base}{rest}"),
            };
        }
        let file = url.strip_prefix("file:").map(str::to_owned);
        let near = file.is_some() || url.starts_with(['.', '/']) || url.starts_with('~');
        if let Some(f) = file {
            url = f;
        }
        // 文件里面的哪一处，不管它。
        let whole = url.split("::").next().unwrap_or("").to_owned();
        let picture = |u: &str| {
            let ext = u.rsplit('.').next().unwrap_or("").to_lowercase();
            matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "tif" | "tiff" | "avif"
            )
        };
        if picture(&whole) && words.is_empty() {
            return self.d.w.image(&whole, "", "", out);
        }
        let own = words.trim().strip_prefix("file:").unwrap_or(words.trim());
        let mut shown = String::new();
        if picture(own) && !own.contains(' ') {
            self.d.w.image(own, "", "", &mut shown);
        } else if own.is_empty() {
            shown = escape(to.trim_start_matches(['*', '#']));
        } else {
            self.text(own, &mut shown);
        }
        let known = url.contains("://") || url.starts_with("mailto:");
        let url = if known || near {
            whole
        } else if let Some(id) = url.strip_prefix("id:") {
            format!("#{id}")
        } else if url.contains(':') && !url.contains(' ') {
            // info:、doi: 这些别的程序才认得。
            match url.strip_prefix("doi:") {
                Some(d) => format!("https://doi.org/{d}"),
                None => String::new(),
            }
        } else {
            format!("#{}", url.trim_start_matches(['*', '#']))
        };
        self.d.link(&url, &shown, out);
    }
}

/// 强调的记号在哪儿收尾。
fn close(s: &str, c: char) -> Option<usize> {
    if s.starts_with(char::is_whitespace) {
        return None;
    }
    let mut from = s.chars().next()?.len_utf8();
    while from <= s.len() {
        let i = from + s[from..].find(c)?;
        let before = s[..i].chars().next_back();
        let after = s[i + 1..].chars().next();
        let ends = |c: char| c.is_whitespace() || "-.,:!?;'\")}[\\".contains(c) || c > '\u{2fff}';
        if s[..i].matches('\n').count() > 2 {
            return None;
        }
        if before.is_some_and(|c| !c.is_whitespace()) && after.is_none_or(ends) {
            return Some(i);
        }
        from = i + 1;
    }
    None
}

fn pair(s: &str) -> Option<usize> {
    let mut deep = 0;
    for (i, c) in s.char_indices() {
        match c {
            '[' => deep += 1,
            ']' if deep == 1 => return Some(i),
            ']' => deep -= 1,
            _ => {}
        }
    }
    None
}

/// `2024-01-31 周三 10:00`。
fn date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10
        && b[..10].iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        })
}

fn smart(s: &str) -> String {
    let s = escape(s);
    if !s.contains("--") && !s.contains("...") {
        return s;
    }
    s.replace("---", "—").replace("--", "–").replace("...", "…")
}

/// `\alpha` 这些写成一个字。
fn entity(name: &str) -> Option<&'static str> {
    const ALL: &[(&str, &str)] = &[
        ("alpha", "α"),
        ("beta", "β"),
        ("gamma", "γ"),
        ("delta", "δ"),
        ("epsilon", "ε"),
        ("zeta", "ζ"),
        ("eta", "η"),
        ("theta", "θ"),
        ("iota", "ι"),
        ("kappa", "κ"),
        ("lambda", "λ"),
        ("mu", "μ"),
        ("nu", "ν"),
        ("xi", "ξ"),
        ("pi", "π"),
        ("rho", "ρ"),
        ("sigma", "σ"),
        ("tau", "τ"),
        ("upsilon", "υ"),
        ("phi", "φ"),
        ("chi", "χ"),
        ("psi", "ψ"),
        ("omega", "ω"),
        ("Gamma", "Γ"),
        ("Delta", "Δ"),
        ("Theta", "Θ"),
        ("Lambda", "Λ"),
        ("Xi", "Ξ"),
        ("Pi", "Π"),
        ("Sigma", "Σ"),
        ("Phi", "Φ"),
        ("Psi", "Ψ"),
        ("Omega", "Ω"),
        ("to", "→"),
        ("rarr", "→"),
        ("rightarrow", "→"),
        ("larr", "←"),
        ("leftarrow", "←"),
        ("harr", "↔"),
        ("uarr", "↑"),
        ("darr", "↓"),
        ("rArr", "⇒"),
        ("Rightarrow", "⇒"),
        ("lArr", "⇐"),
        ("infin", "∞"),
        ("infty", "∞"),
        ("times", "×"),
        ("div", "÷"),
        ("pm", "±"),
        ("plusmn", "±"),
        ("deg", "°"),
        ("le", "≤"),
        ("leq", "≤"),
        ("ge", "≥"),
        ("geq", "≥"),
        ("ne", "≠"),
        ("neq", "≠"),
        ("approx", "≈"),
        ("asymp", "≈"),
        ("equiv", "≡"),
        ("sum", "∑"),
        ("prod", "∏"),
        ("int", "∫"),
        ("radic", "√"),
        ("part", "∂"),
        ("partial", "∂"),
        ("nabla", "∇"),
        ("in", "∈"),
        ("isin", "∈"),
        ("notin", "∉"),
        ("sub", "⊂"),
        ("sup", "⊃"),
        ("cap", "∩"),
        ("cup", "∪"),
        ("forall", "∀"),
        ("exist", "∃"),
        ("exists", "∃"),
        ("empty", "∅"),
        ("emptyset", "∅"),
        ("and", "∧"),
        ("or", "∨"),
        ("neg", "¬"),
        ("hellip", "…"),
        ("dots", "…"),
        ("ldots", "…"),
        ("ndash", "–"),
        ("mdash", "—"),
        ("nbsp", "\u{a0}"),
        ("copy", "©"),
        ("reg", "®"),
        ("trade", "™"),
        ("sect", "§"),
        ("para", "¶"),
        ("middot", "·"),
        ("bull", "•"),
        ("bullet", "•"),
        ("star", "⋆"),
        ("euro", "€"),
        ("EUR", "€"),
        ("pound", "£"),
        ("yen", "¥"),
        ("cent", "¢"),
        ("laquo", "«"),
        ("raquo", "»"),
        ("ldquo", "\u{201c}"),
        ("rdquo", "\u{201d}"),
        ("lsquo", "‘"),
        ("rsquo", "’"),
        ("amp", "&"),
        ("lt", "<"),
        ("gt", ">"),
        ("vert", "|"),
        ("checkmark", "✓"),
        ("check", "✓"),
        ("dagger", "†"),
        ("Dagger", "‡"),
        ("ell", "ℓ"),
        ("hbar", "ℏ"),
        ("Alpha", "Α"),
        ("Beta", "Β"),
        ("aacute", "á"),
        ("eacute", "é"),
        ("iacute", "í"),
        ("oacute", "ó"),
        ("uacute", "ú"),
        ("ntilde", "ñ"),
        ("auml", "ä"),
        ("ouml", "ö"),
        ("uuml", "ü"),
        ("szlig", "ß"),
        ("ccedil", "ç"),
        ("under", "_"),
        ("slash", "/"),
        ("plus", "+"),
        ("equal", "="),
        ("tilde", "~"),
        ("ast", "*"),
        ("dollar", "$"),
        ("shy", "\u{ad}"),
        ("zwnj", "\u{200c}"),
        ("smile", "☺"),
    ];
    ALL.iter().find(|e| e.0 == name).map(|e| e.1)
}
