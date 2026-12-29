//! MediaWiki 的写法，维基百科用的那种。
//!
//! 模板（`{{…}}`）的内容不在文件里，照原文写出来。

use std::collections::HashMap;

use specular_textdoc::markdown::{TOC, anchor};

use super::{DEEPEST, Desk, blank, lines, refs, url_at};
use crate::office::xml::escape;

pub(super) fn write(text: &str, desk: &mut Desk) -> String {
    let mut w = Wiki {
        d: desk,
        kept: Vec::new(),
        notes: Vec::new(),
        named: HashMap::new(),
        shown: 0,
        links: 0,
        deep: 0,
    };
    let text = w.keep(text);
    let all = lines(&text, 4);
    let mut out = String::with_capacity(text.len() * 5 / 4);
    w.blocks(&refs(&all), &mut out);
    if w.shown < w.notes.len() {
        out.push_str("<hr/>\n");
        w.footnotes(&mut out);
    }
    out
}

/// 先收起来的一段，在正文里用这个字加号码代替。
const HOLD: char = '\u{e000}';

enum Kept {
    /// 写好了的。
    Done(String),
    /// 一段代码：语言、内容、是不是单独成段。
    Code(String, String, bool),
    Math(String, bool),
    Note(usize),
    Notes,
    /// 模板。
    Raw(String),
}

struct Wiki<'d, 'a> {
    d: &'d mut Desk<'a>,
    kept: Vec<Kept>,
    notes: Vec<String>,
    named: HashMap<String, usize>,
    /// 写过几条脚注了。
    shown: usize,
    /// 没有名字的网址按号码写。
    links: usize,
    deep: usize,
}

/// 开头的 `<名字 …>`：名字、里面写的、有多长、是不是空的。
fn tag(s: &str) -> Option<(String, &str, usize, bool)> {
    let own = s.strip_prefix('<')?;
    let n = own.find(|c: char| !c.is_ascii_alphanumeric())?;
    let end = own.find('>')?;
    let empty = own[..end].ends_with('/');
    (n > 0 && n <= end).then(|| {
        let attrs = own[n..end].trim_end_matches('/').trim();
        (own[..n].to_lowercase(), attrs, end + 2, empty)
    })
}

fn attr(s: &str, name: &str) -> Option<String> {
    let low = s.to_lowercase();
    let i = low.find(&format!("{name}="))? + name.len() + 1;
    let rest = s.get(i..)?;
    let own = match rest.chars().next()? {
        q @ ('"' | '\'') => rest[1..].split(q).next()?,
        _ => rest.split_whitespace().next()?,
    };
    Some(own.to_owned())
}

/// 从 `s` 开头的 `open` 起，配对的 `close` 在哪儿收尾。
fn pair(s: &str, open: &str, close: &str) -> Option<usize> {
    let mut deep = 0usize;
    let mut i = 0;
    while i < s.len() {
        if s[i..].starts_with(open) {
            deep += 1;
            i += open.len();
        } else if s[i..].starts_with(close) {
            deep = deep.checked_sub(1)?;
            i += close.len();
            if deep == 0 {
                return Some(i);
            }
        } else {
            i += s[i..].chars().next()?.len_utf8();
        }
    }
    None
}

impl Wiki<'_, '_> {
    fn hold(&mut self, what: Kept, out: &mut String) {
        out.push_str(&format!("{HOLD}{}{HOLD}", self.kept.len()));
        self.kept.push(what);
    }

    /// 代码、公式、脚注、模板先收起来，免得里面的记号被当真。
    fn keep(&mut self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        // 没有收尾的只找一回。
        let mut lost: Vec<String> = Vec::new();
        while i < s.len() {
            let rest = &s[i..];
            let Some(c) = rest.chars().next() else { break };
            if let Some(inside) = rest.strip_prefix("<!--") {
                i += inside.find("-->").map_or(rest.len(), |n| n + 7);
                continue;
            }
            if rest.starts_with("{{") && !rest.starts_with("{{{") {
                let long = pair(&rest[..rest.floor_char_boundary(40_000)], "{{", "}}");
                if let Some(n) = long {
                    let own = &rest[..n];
                    let own = self.template(own);
                    self.hold(own, &mut out);
                    i += n;
                    continue;
                }
            }
            if c == '<'
                && let Some((name, attrs, used, empty)) = tag(rest)
                && matches!(
                    name.as_str(),
                    "nowiki"
                        | "pre"
                        | "source"
                        | "syntaxhighlight"
                        | "math"
                        | "ref"
                        | "references"
                        | "gallery"
                        | "code"
                        | "chem"
                        | "poem"
                )
                && !lost.contains(&name)
            {
                let end = format!("</{name}>");
                let inside = &rest[used..];
                let long = if empty { Some(0) } else { find(inside, &end) };
                if let Some(n) = long {
                    let own = &inside[..n];
                    let what = self.held(&name, attrs, own, empty);
                    if let Some(what) = what {
                        self.hold(what, &mut out);
                    }
                    i += used + if empty { 0 } else { n + end.len() };
                    continue;
                }
                lost.push(name);
            }
            if c != HOLD {
                out.push(c);
            }
            i += c.len_utf8();
        }
        out
    }

    fn held(&mut self, name: &str, attrs: &str, own: &str, empty: bool) -> Option<Kept> {
        Some(match name {
            "nowiki" => Kept::Done(escape(&specular_epub::unescape(own))),
            "code" if own.contains("<nowiki>") || !own.contains(['[', '{', '\'']) => {
                let own = own.replace("<nowiki>", "").replace("</nowiki>", "");
                Kept::Done(format!(
                    "<code>{}</code>",
                    escape(&specular_epub::unescape(&own))
                ))
            }
            "code" => Kept::Done(format!("<code>{}</code>", escape(own))),
            "pre" => {
                let own = own.replace("<nowiki>", "").replace("</nowiki>", "");
                Kept::Code(String::new(), specular_epub::unescape(&own), true)
            }
            "source" | "syntaxhighlight" => {
                let inline = attrs.split_whitespace().any(|a| a.starts_with("inline"));
                let lang = attr(attrs, "lang").unwrap_or_default();
                Kept::Code(lang, own.to_owned(), !inline)
            }
            "math" => Kept::Math(
                own.to_owned(),
                attr(attrs, "display").as_deref() == Some("block"),
            ),
            "chem" => Kept::Math(format!("\\ce{{{own}}}"), false),
            "poem" => {
                let own = own.trim().replace('\n', "<br/>");
                Kept::Done(format!("{HOLD}{own}"))
            }
            "ref" => {
                let id = attr(attrs, "name");
                let known = id.as_ref().and_then(|id| self.named.get(id)).copied();
                let n = known.unwrap_or_else(|| {
                    self.notes.push(String::new());
                    let n = self.notes.len();
                    if let Some(id) = id {
                        self.named.insert(id, n);
                    }
                    n
                });
                if !empty {
                    let own = self.keep(own);
                    self.notes[n - 1] = own;
                }
                Kept::Note(n)
            }
            "references" => {
                // 脚注也可以集中写在这里面。
                if !empty {
                    self.keep(own);
                }
                Kept::Notes
            }
            "gallery" => {
                let mut all = String::new();
                for l in own.lines().filter(|l| !blank(l)) {
                    let (file, told) = l.split_once('|').unwrap_or((l, ""));
                    let file = file.trim();
                    let file = file.split_once(':').map_or(file, |f| f.1);
                    all.push_str("<p>");
                    self.d.w.image(file, "", "", &mut all);
                    all.push_str(&format!(" {}</p>\n", escape(told)));
                }
                Kept::Done(all)
            }
            _ => return None,
        })
    }

    /// 少数几个模板只是换个写法，内容都在；别的照原文。
    fn template(&mut self, s: &str) -> Kept {
        let own = &s[2..s.len() - 2];
        let parts: Vec<&str> = own.split('|').collect();
        let name = parts[0].trim().to_lowercase();
        let first = parts.get(1).map_or("", |p| p.trim());
        let simple = !first.contains(['[', '{', '<']);
        match name.as_str() {
            "lang" if parts.len() == 3 => Kept::Done(escape(parts[2].trim())),
            "nbsp" | "nbs" => Kept::Done("&#160;".into()),
            "!" => Kept::Done("|".into()),
            "=" => Kept::Done("=".into()),
            "reflist" | "references" => Kept::Notes,
            "code" | "mono" | "tt" | "tl" if simple && parts.len() == 2 => {
                Kept::Done(format!("<code>{}</code>", escape(first)))
            }
            "small" if simple => Kept::Done(format!("<small>{}</small>", escape(first))),
            "nowrap" | "nobr" if simple && parts.len() == 2 => Kept::Done(escape(first)),
            "sub" if simple => Kept::Done(format!("<sub>{}</sub>", escape(first))),
            "sup" if simple => Kept::Done(format!("<sup>{}</sup>", escape(first))),
            "clear" | "-" | "notoc" | "toc limit" => Kept::Done(String::new()),
            _ => {
                // 开头几个字说明了是一整段的，另起一段。
                self.d.raw += 1;
                Kept::Raw(s.to_owned())
            }
        }
    }

    fn footnotes(&mut self, out: &mut String) {
        let from = self.shown;
        self.shown = self.notes.len();
        if from == self.shown {
            return;
        }
        out.push_str("<div class=\"fn\">");
        for n in from..self.shown {
            let own = self.notes[n].clone();
            let mark = anchor(&format!("note-{}", n + 1));
            out.push_str(&format!("<p>{mark}[{}] ", n + 1));
            self.text(own.trim(), out);
            out.push_str("</p>\n");
        }
        out.push_str("</div>\n");
    }

    /// 收起来的一段，单独占着整行的写成一段。
    fn single(&mut self, l: &str, out: &mut String) -> bool {
        let own = l.trim();
        let n = own
            .strip_prefix(HOLD)
            .and_then(|r| r.strip_suffix(HOLD))
            .and_then(|r| r.parse::<usize>().ok());
        let Some(n) = n else { return false };
        match self.kept.get(n) {
            Some(Kept::Code(lang, own, true)) => {
                let (lang, own) = (lang.clone(), own.clone());
                self.d.w.code(&lang, own.trim_matches('\n'), out);
            }
            Some(Kept::Math(own, _)) => {
                let own = own.clone();
                self.d.w.formula(&own, true, out);
            }
            Some(Kept::Raw(own)) => {
                let own = own.clone();
                self.d.w.code("", &own, out);
            }
            Some(Kept::Notes) => self.footnotes(out),
            _ => return false,
        }
        true
    }

    fn blocks(&mut self, l: &[&str], out: &mut String) {
        if self.deep > DEEPEST {
            return self.d.as_is(&l.join("\n"), out);
        }
        self.deep += 1;
        let mut i = 0;
        while i < l.len() {
            let own = l[i].trim_end();
            if blank(own) || self.single(own, out) {
                i += 1;
                continue;
            }
            if let Some((level, text)) = heading(own) {
                out.push_str(&format!("<h{level}>"));
                self.text(text, out);
                out.push_str(&format!("</h{level}>\n"));
                i += 1;
                continue;
            }
            if own.starts_with("----") {
                out.push_str("<hr/>\n");
                i += 1;
                continue;
            }
            if own.starts_with("__") && own.ends_with("__") && !own[2..own.len() - 2].contains(' ')
            {
                if own == "__TOC__" {
                    out.push_str(TOC);
                }
                i += 1;
                continue;
            }
            if own.trim_start_matches(':').trim_start().starts_with("{|") {
                let mut deep = 0;
                let mut end = i;
                while end < l.len() {
                    let t = l[end].trim_start_matches([':', ' ']);
                    deep += usize::from(t.starts_with("{|"));
                    if t.starts_with("|}") {
                        deep -= 1;
                        if deep == 0 {
                            break;
                        }
                    }
                    end += 1;
                }
                self.table(&l[i..end.min(l.len())], out);
                i = end + 1;
                continue;
            }
            if own.starts_with(['*', '#', ':', ';']) {
                let n = l[i..]
                    .iter()
                    .take_while(|l| l.starts_with(['*', '#', ':', ';']));
                let n = n.count();
                self.list(&l[i..i + n], out);
                i += n;
                continue;
            }
            if own.starts_with(' ') {
                let n = l[i..]
                    .iter()
                    .take_while(|l| l.starts_with(' ') && !blank(l));
                let n = n.count();
                out.push_str("<pre>");
                let text: Vec<&str> = l[i..i + n].iter().map(|l| &l[1..]).collect();
                self.text(&text.join("\n"), out);
                out.push_str("</pre>\n");
                i += n;
                continue;
            }
            let n = (l[i + 1..].iter())
                .take_while(|l| {
                    !blank(l)
                        && heading(l).is_none()
                        && !l.starts_with(['*', '#', ':', ';', ' '])
                        && !l.starts_with("----")
                        && !l.trim_start().starts_with("{|")
                        && !self.alone(l)
                })
                .count();
            let text = l[i..=i + n].join("\n");
            // 从块级的网页记号写起的，不套在段落里。
            let block = tag(text.trim_start()).is_some_and(|t| {
                matches!(
                    t.0.as_str(),
                    "div"
                        | "table"
                        | "center"
                        | "blockquote"
                        | "ul"
                        | "ol"
                        | "p"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "dl"
                        | "section"
                )
            });
            let block = block || text.trim_start().starts_with("</");
            out.push_str(if block { "" } else { "<p>" });
            self.text(&text, out);
            out.push_str(if block { "\n" } else { "</p>\n" });
            i += n + 1;
        }
        self.deep -= 1;
    }

    fn alone(&self, l: &str) -> bool {
        let own = l.trim();
        let n = own.strip_prefix(HOLD).and_then(|r| r.strip_suffix(HOLD));
        let n = n.and_then(|r| r.parse::<usize>().ok());
        n.is_some_and(|n| {
            matches!(
                self.kept.get(n),
                Some(Kept::Code(_, _, true) | Kept::Raw(_) | Kept::Notes)
            )
        })
    }

    fn list(&mut self, l: &[&str], out: &mut String) {
        let mut open: Vec<char> = Vec::new();
        let kind = |c: char| match c {
            '*' => ("<ul>", "</ul>", "<li>", "</li>"),
            '#' => ("<ol>", "</ol>", "<li>", "</li>"),
            _ => ("<dl>", "</dl>", "<dd>", "</dd>"),
        };
        for l in l {
            let n = l.find(|c| !"*#:;".contains(c)).unwrap_or(l.len());
            let marks: Vec<char> = l[..n].chars().take(12).collect();
            // `;` 和 `:` 在同一张表里。
            let same = |a: char, b: char| kind(a).0 == kind(b).0;
            let keep = open.iter().zip(&marks).take_while(|(a, b)| same(**a, **b));
            let keep = keep.count();
            while open.len() > keep {
                if let Some(c) = open.pop() {
                    out.push_str(kind(c).3);
                    out.push_str(kind(c).1);
                }
            }
            if keep == marks.len() && keep > 0 {
                out.push_str(kind(open[keep - 1]).3);
                out.push('\n');
            }
            while open.len() < marks.len() {
                let c = marks[open.len()];
                out.push_str(kind(c).0);
                open.push(c);
                if open.len() < marks.len() {
                    out.push_str(kind(c).2);
                }
            }
            let last = marks.last().copied().unwrap_or('*');
            let mut text = l[n..].trim();
            if last == ';' {
                // 同一行里可以接着写解释。
                let (word, told) = split_term(text);
                out.push_str("<dt>");
                self.text(word.trim(), out);
                out.push_str("</dt>");
                text = told.trim();
            }
            out.push_str(kind(last).2);
            self.text(text, out);
        }
        while let Some(c) = open.pop() {
            out.push_str(kind(c).3);
            out.push_str(kind(c).1);
        }
        out.push('\n');
    }

    fn table(&mut self, l: &[&str], out: &mut String) {
        self.d.w.html("<table>", out);
        let mut row = false;
        // 正在写的一格：标签、内容的几行。
        let mut cell: Option<(&str, String, Vec<&str>)> = None;
        let mut i = 1;
        let mut deep = 0;
        while i <= l.len() {
            let own = l.get(i).map_or("|-", |l| l.trim_start());
            let nested = deep > 0 || own.starts_with("{|");
            if nested && i < l.len() {
                deep += usize::from(own.starts_with("{|"));
                deep -= usize::from(own.starts_with("|}") && deep > 0);
                if let Some(c) = &mut cell {
                    c.2.push(own);
                }
                i += 1;
                continue;
            }
            let head = own.starts_with('!');
            if !(own.starts_with('|') || head) {
                if let Some(c) = &mut cell {
                    c.2.push(l[i]);
                }
                i += 1;
                continue;
            }
            if let Some((tag, attrs, text)) = cell.take() {
                self.cell(tag, &attrs, &text, out);
            }
            if let Some(name) = own.strip_prefix("|+") {
                out.push_str("<caption>");
                let text = split_attrs(name).1;
                self.text(text.trim(), out);
                out.push_str("</caption>");
            } else if own.starts_with("|-") {
                if row {
                    out.push_str("</tr>\n");
                }
                row = false;
            } else {
                if !row {
                    out.push_str("<tr>");
                    row = true;
                }
                let mut cells = split_cells(&own[1..], head);
                let last = cells.pop().unwrap_or("");
                let tag = if head { "th" } else { "td" };
                for c in cells {
                    let (attrs, text) = split_attrs(c);
                    self.cell(tag, attrs, &[text], out);
                }
                let (attrs, text) = split_attrs(last);
                cell = Some((tag, attrs.to_owned(), vec![text]));
            }
            i += 1;
        }
        out.push_str("</table>\n");
    }

    fn cell(&mut self, tag: &str, attrs: &str, l: &[&str], out: &mut String) {
        self.d.open(tag, attrs, out);
        let one = l.len() == 1 || l[1..].iter().all(|l| blank(l));
        if one {
            self.text(l[0].trim(), out);
        } else {
            let mut own = l.to_vec();
            own[0] = own[0].trim_start();
            let mut body = String::new();
            self.blocks(&own, &mut body);
            out.push_str(super::tight(&body));
        }
        out.push_str(&format!("</{tag}>"));
    }

    fn text(&mut self, s: &str, out: &mut String) {
        if self.deep > DEEPEST {
            out.push_str(&escape(s));
            return;
        }
        self.deep += 1;
        let (mut bold, mut italic) = (false, false);
        let mut prev: Option<char> = None;
        let (mut i, mut from) = (0, 0);
        let plain = |s: &str, out: &mut String| {
            out.push_str(&escape(&specular_epub::unescape(s)));
        };
        while i < s.len() {
            let rest = &s[i..];
            let Some(c) = rest.chars().next() else { break };
            if rest.starts_with("''") {
                let n = rest.len() - rest.trim_start_matches('\'').len();
                // 四个的头一个、多于五个的多出来的，是撇号本身。
                let (extra, n) = match n {
                    4 => (1, 3),
                    n if n > 5 => (n - 5, 5),
                    n => (0, n),
                };
                plain(&s[from..i + extra], out);
                if n != 2 {
                    // 斜体里面收粗体，次序要对。
                    if bold {
                        out.push_str(if italic { "</i></b><i>" } else { "</b>" });
                    } else {
                        out.push_str(if italic { "</i><b><i>" } else { "<b>" });
                    }
                    bold = !bold;
                }
                if n != 3 {
                    out.push_str(if italic { "</i>" } else { "<i>" });
                    italic = !italic;
                }
                i += extra + n;
                from = i;
                continue;
            }
            // 一行里没有收尾的，到行尾为止。
            if c == '\n' && (bold || italic) {
                plain(&s[from..i], out);
                out.push_str(if italic { "</i>" } else { "" });
                out.push_str(if bold { "</b>" } else { "" });
                (bold, italic) = (false, false);
                from = i;
            }
            let mut own = String::new();
            if let Some(n) = self.markup(rest, c, prev, &mut own) {
                plain(&s[from..i], out);
                out.push_str(&own);
                prev = rest[..n].chars().next_back();
                i += n;
                from = i;
                continue;
            }
            prev = Some(c);
            i += c.len_utf8();
        }
        plain(&s[from..], out);
        out.push_str(if italic { "</i>" } else { "" });
        out.push_str(if bold { "</b>" } else { "" });
        self.deep -= 1;
    }

    fn markup(&mut self, s: &str, c: char, prev: Option<char>, out: &mut String) -> Option<usize> {
        match c {
            HOLD => {
                let own = &s[HOLD.len_utf8()..];
                let n = own.find(HOLD)?;
                let which: usize = own[..n].parse().ok()?;
                let used = n + 2 * HOLD.len_utf8();
                match self.kept.get(which)? {
                    Kept::Done(own) => {
                        let own = own.clone();
                        // 诗，里面还有记号。
                        match own.strip_prefix(HOLD) {
                            Some(poem) => self.text(poem, out),
                            None => out.push_str(&own),
                        }
                    }
                    Kept::Code(_, own, _) => {
                        out.push_str(&format!("<code>{}</code>", escape(own)));
                    }
                    Kept::Math(own, display) => {
                        let (own, display) = (own.clone(), *display);
                        self.d.w.formula(&own, display, out);
                    }
                    Kept::Note(n) => {
                        let n = *n;
                        out.push_str("<sup class=\"fn\">");
                        self.d.link(&format!("#note-{n}"), &format!("[{n}]"), out);
                        out.push_str("</sup>");
                    }
                    Kept::Notes => {}
                    Kept::Raw(own) => {
                        out.push_str(&format!("<code>{}</code>", escape(own)));
                    }
                }
                Some(used)
            }
            '[' => {
                if s.starts_with("[[") {
                    let n = pair(&s[..s.floor_char_boundary(8000)], "[[", "]]")?;
                    let own = &s[2..n - 2];
                    // 紧跟着的字母也算在里面。
                    let tail = s[n..].find(|c: char| !c.is_ascii_lowercase());
                    let tail = tail.unwrap_or(s.len() - n);
                    let used = self.link(own, &s[n..n + tail], out);
                    return Some(n + if used { tail } else { 0 });
                }
                let n = s.find(']')?;
                let own = &s[1..n];
                let url = own.split_whitespace().next()?;
                let web = url.starts_with("//") || url_at(url).is_some();
                if !web || own.contains('\n') {
                    return None;
                }
                let words = own[url.len()..].trim();
                let mut shown = String::new();
                if words.is_empty() {
                    self.links += 1;
                    shown = format!("[{}]", self.links);
                } else {
                    self.text(words, &mut shown);
                }
                let url = match url.strip_prefix("//") {
                    Some(r) => format!("https://{r}"),
                    None => url.to_owned(),
                };
                self.d.link(&url, &shown, out);
                Some(n + 1)
            }
            '<' => {
                let (name, _, used, _) = match s.strip_prefix("</") {
                    Some(r) => {
                        let n = r.find('>')?;
                        (r[..n].trim().to_lowercase(), "", n + 3, false)
                    }
                    None => tag(s)?,
                };
                let known = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric());
                if !known {
                    return None;
                }
                self.d.w.html(&s[..used], out);
                Some(used)
            }
            '~' => s
                .starts_with("~~~")
                .then(|| s.len() - s.trim_start_matches('~').len()),
            _ if c.is_ascii_alphabetic() && !prev.is_some_and(char::is_alphanumeric) => {
                let n = url_at(s)?;
                self.d.link(&s[..n], &escape(&s[..n]), out);
                Some(n)
            }
            _ => None,
        }
    }

    /// 双方括号里的；返回后面的字母用没用上。
    fn link(&mut self, own: &str, tail: &str, out: &mut String) -> bool {
        let (to, rest) = own.split_once('|').unwrap_or((own, ""));
        let kind = to.trim_start_matches(':').split_once(':');
        if let Some((space, file)) = kind.filter(|_| !to.starts_with(':')) {
            let space = space.trim().to_lowercase();
            let picture = [
                "file",
                "image",
                "\u{6587}\u{4ef6}",
                "\u{6a94}\u{6848}",
                "\u{56fe}\u{50cf}",
                "\u{5716}\u{50cf}",
                "\u{30d5}\u{30a1}\u{30a4}\u{30eb}",
                "\u{753b}\u{50cf}",
                "파일",
                "datei",
                "fichier",
            ];
            if picture.contains(&space.as_str()) {
                self.picture(file.trim(), rest, out);
                return false;
            }
            let class = [
                "category",
                "\u{5206}\u{7c7b}",
                "\u{5206}\u{985e}",
                "\u{30ab}\u{30c6}\u{30b4}\u{30ea}",
                "분류",
                "kategorie",
                "catégorie",
            ];
            if class.contains(&space.as_str()) {
                return false;
            }
        }
        let to = to.trim().trim_start_matches(':');
        let words = match own.split_once('|') {
            Some((_, "")) => {
                // `[[某（人）|]]` 只写括号外面的。
                let own = to.split_once(':').map_or(to, |t| t.1);
                own.split([',', '(', '（'])
                    .next()
                    .unwrap_or(own)
                    .trim()
                    .to_owned()
            }
            Some((_, w)) => w.to_owned(),
            None => to.trim_start_matches('#').to_owned(),
        };
        let mut shown = String::new();
        self.text(&words, &mut shown);
        shown.push_str(&escape(tail));
        if let Some(place) = to.strip_prefix('#') {
            self.d
                .link(&format!("#{}", place.replace('_', " ")), &shown, out);
        } else {
            // 别的条目不在这份文件里，去不了，就不画成链接。
            out.push_str(&shown);
        }
        true
    }

    fn picture(&mut self, file: &str, rest: &str, out: &mut String) {
        let mut attrs = String::new();
        let mut told = "";
        let mut frame = false;
        let mut alt = "";
        // 说明里可以有链接，里面的竖线不算。
        for part in split_deep(rest) {
            let p = part.trim();
            let pixels = p.strip_suffix("px").and_then(|p| {
                let (w, h) = p.split_once('x').unwrap_or((p, ""));
                (w.is_empty() || w.parse::<u32>().is_ok()).then_some((w, h))
            });
            if let Some((w, h)) = pixels {
                if !w.is_empty() {
                    attrs.push_str(&format!(" width=\"{w}\""));
                } else if h.parse::<u32>().is_ok() {
                    attrs.push_str(&format!(" height=\"{h}\""));
                }
            } else if matches!(
                p,
                "thumb"
                    | "thumbnail"
                    | "frame"
                    | "\u{7f29}\u{7565}\u{56fe}"
                    | "\u{7e2e}\u{5716}"
                    | "\u{30b5}\u{30e0}\u{30cd}\u{30a4}\u{30eb}"
            ) {
                frame = true;
            } else if let Some(a) = p.strip_prefix("alt=") {
                alt = a;
            } else if matches!(
                p,
                "left"
                    | "right"
                    | "center"
                    | "none"
                    | "frameless"
                    | "border"
                    | "baseline"
                    | "middle"
                    | "upright"
                    | "\u{53f3}"
                    | "\u{5de6}"
                    | "\u{5c45}\u{4e2d}"
                    | "\u{65e0}"
            ) || p.starts_with("upright=")
                || p.starts_with("link=")
                || p.starts_with("lang=")
            {
            } else if !p.is_empty() {
                told = p;
            }
        }
        let alt = if alt.is_empty() { file } else { alt };
        self.d.w.image(&file.replace(' ', "_"), alt, &attrs, out);
        if frame && !told.is_empty() {
            out.push_str("<br/><small>");
            self.text(told, out);
            out.push_str("</small><br/>");
        }
    }
}

/// 不分大小写地找。
fn find(s: &str, what: &str) -> Option<usize> {
    let (s, what) = (s.as_bytes(), what.as_bytes());
    memchr::memchr_iter(b'<', s).find(|&i| {
        s.get(i..i + what.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(what))
    })
}

fn heading(l: &str) -> Option<(usize, &str)> {
    let l = l.trim_end();
    let a = l.len() - l.trim_start_matches('=').len();
    let b = l.len() - l.trim_end_matches('=').len();
    let n = a.min(b).min(6);
    (n > 0 && l.len() > 2 * n).then(|| (n, l[n..l.len() - n].trim()))
}

/// `词 : 解释`；网址、链接里的冒号不算。
fn split_term(s: &str) -> (&str, &str) {
    let mut deep = 0;
    for (i, c) in s.char_indices() {
        match c {
            '[' | '{' => deep += 1,
            ']' | '}' => deep -= 1,
            ':' if deep == 0 && !s[i..].starts_with("://") => return (&s[..i], &s[i + 1..]),
            _ => {}
        }
    }
    (s, "")
}

/// 竖线分开的几项，方括号、花括号里面的不算。
fn split_deep(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut deep, mut from) = (0, 0);
    for (i, c) in s.char_indices() {
        match c {
            '[' | '{' => deep += 1,
            ']' | '}' => deep -= 1,
            '|' if deep <= 0 => {
                out.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

/// 一行里的几格：`甲 || 乙`，表头还可以 `甲 !! 乙`。
fn split_cells(s: &str, head: bool) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut i = 0;
    while i + 1 < s.len() {
        let two = &s.as_bytes()[i..i + 2];
        if two == b"||" || head && two == b"!!" {
            out.push(&s[from..i]);
            from = i + 2;
            i = from;
        } else {
            i += 1;
        }
    }
    out.push(&s[from..]);
    out
}

/// 格子前面写的样子：`colspan=2 | 内容`。
fn split_attrs(s: &str) -> (&str, &str) {
    match s.split_once('|') {
        Some((a, b)) if a.contains('=') && !a.contains("[[") && !a.contains(HOLD) => (a.trim(), b),
        Some((a, b)) if blank(a) => ("", b),
        _ => ("", s),
    }
}
